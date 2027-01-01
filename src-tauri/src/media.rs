//! The sound inside a video or sound file, as 16 kHz mono, a piece at a time: an hour never has to fit into memory.
//! The system's own decoders do the work, so Kontho carries none.
#[cfg(windows)] use crate::audio::Resampler;
use crate::store::Res;
use std::path::Path;

pub const KINDS: &[&str] = &["mp4", "m4a", "mp3", "wav", "mov", "mkv", "webm", "wma", "wmv", "aac", "flac", "avi", "m4v", "3gp"];
const UNKNOWN: &str = "This file can’t be opened. Kontho reads MP4, M4A, MP3, WAV and most other recordings.";
const SILENT: &str = "There is no sound in this file.";
const RATE: u32 = 16_000;

fn mono(x: &[f32], ch: usize) -> Vec<f32> { x.chunks_exact(ch.max(1)).map(|f| f.iter().sum::<f32>() / ch.max(1) as f32).collect() }

#[cfg(windows)]
mod os {
    use super::*;
    use windows::core::{s, w, Interface, GUID, HRESULT, HSTRING, PCSTR, PCWSTR};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::{Com::*, LibraryLoader::*};

    /// Looked up when needed: the "N" editions of Windows lack these files, and Kontho must start there all the same.
    unsafe fn find(dll: PCWSTR, name: PCSTR) -> Res<unsafe extern "system" fn() -> isize> {
        LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok().and_then(|m| GetProcAddress(m, name)).ok_or_else(|| "This edition of Windows can’t play media. Add the “Media Feature Pack” under Windows Settings, Optional features.".to_string())
    }
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    pub struct Sound { r: IMFSourceReader, rs: Resampler, rate: u32, ch: usize, given: u64, over: bool, pub seconds: f32 }
    impl Sound {
        pub fn open(p: &Path) -> Res<Sound> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let start: unsafe extern "system" fn(u32, u32) -> HRESULT = std::mem::transmute(find(w!("mfplat.dll"), s!("MFStartup"))?);
                let kind: unsafe extern "system" fn(*mut *mut core::ffi::c_void) -> HRESULT = std::mem::transmute(find(w!("mfplat.dll"), s!("MFCreateMediaType"))?);
                let open: unsafe extern "system" fn(PCWSTR, *mut core::ffi::c_void, *mut *mut core::ffi::c_void) -> HRESULT = std::mem::transmute(find(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromURL"))?);
                start(MF_VERSION, MFSTARTUP_LITE).ok().map_err(|_| UNKNOWN)?;
                let (mut r, mut t) = (std::ptr::null_mut(), std::ptr::null_mut());
                open(PCWSTR(HSTRING::from(p).as_ptr()), std::ptr::null_mut(), &mut r).ok().map_err(|_| UNKNOWN)?;
                let r = IMFSourceReader::from_raw(r);
                let _ = r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
                r.SetStreamSelection(AUDIO, true).map_err(|_| SILENT)?;
                kind(&mut t).ok().map_err(|_| UNKNOWN)?;
                let t = IMFMediaType::from_raw(t);
                let set = |k: &GUID, v: &GUID| t.SetGUID(k, v).map_err(|_| UNKNOWN);
                set(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                set(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                r.SetCurrentMediaType(AUDIO, None, &t).map_err(|_| "Windows has no decoder for the sound in this file. Save it as MP4 or MP3 and try again.")?;
                let long = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok().and_then(|v| u64::try_from(&v).ok()).unwrap_or(0);
                let mut s = Sound { r, rs: Resampler::new(RATE, RATE), rate: 0, ch: 1, given: 0, over: false, seconds: long as f32 / 1e7 };
                s.shape()?;
                Ok(s)
            }
        }
        /// The sound may change its form on the way.
        fn shape(&mut self) -> Res<()> {
            let (rate, ch) = unsafe { let t = self.r.GetCurrentMediaType(AUDIO).map_err(|_| UNKNOWN)?; (t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).map_err(|_| UNKNOWN)?, t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).map_err(|_| UNKNOWN)?) };
            if rate != self.rate { self.rs = Resampler::new(rate, RATE); self.rate = rate; }
            self.ch = ch as usize;
            Ok(())
        }
        /// The next second or so. None: that was all.
        pub fn next(&mut self) -> Res<Option<Vec<f32>>> {
            let mut out = vec![];
            while out.len() < RATE as usize && !self.over {
                let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
                let r = unsafe { self.r.ReadSample(AUDIO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample)) };
                // A recording that was cut off in the middle is still worth what it holds.
                if r.is_err() || flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 { self.over = true; }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 { self.shape()?; }
                let Some(sample) = sample else { continue };
                // Where the file holds nothing for a while, the times of all that follows must still be right.
                let gap = (at.max(0) as u64 * RATE as u64 / 10_000_000).saturating_sub(self.given + out.len() as u64);
                if gap > RATE as u64 / 5 && gap < RATE as u64 * 36_000 { out.resize(out.len() + gap as usize, 0.0); }
                unsafe {
                    let b = sample.ConvertToContiguousBuffer().map_err(|_| UNKNOWN)?;
                    let (mut p, mut n) = (std::ptr::null_mut(), 0);
                    b.Lock(&mut p, None, Some(&mut n)).map_err(|_| UNKNOWN)?;
                    let x = mono(&std::slice::from_raw_parts(p, n as usize).chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>(), self.ch);
                    let _ = b.Unlock();
                    out.extend(self.rs.run(&x));
                }
            }
            self.given += out.len() as u64;
            Ok(if out.is_empty() { None } else { Some(out) })
        }
    }
}
#[cfg(target_os = "macos")]
mod os {
    use super::*;
    /// The Mac's own converter writes a small WAV file, which is then read piece by piece.
    pub struct Sound { r: hound::WavReader<std::io::BufReader<std::fs::File>>, tmp: std::path::PathBuf, pub seconds: f32 }
    impl Sound {
        pub fn open(p: &Path) -> Res<Sound> {
            let tmp = std::env::temp_dir().join(format!("kontho-{}.wav", crate::store::new_id()));
            let ok = std::process::Command::new("/usr/bin/afconvert").args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"]).arg(p).arg(&tmp).status().is_ok_and(|s| s.success());
            let r = if ok { hound::WavReader::open(&tmp).ok() } else { None };
            let Some(r) = r else { let _ = std::fs::remove_file(&tmp); return Err(UNKNOWN.into()) };
            if r.duration() == 0 { let _ = std::fs::remove_file(&tmp); return Err(SILENT.into()) }
            let seconds = r.duration() as f32 / RATE as f32;
            Ok(Sound { r, tmp, seconds })
        }
        pub fn next(&mut self) -> Res<Option<Vec<f32>>> {
            let x: Vec<f32> = self.r.samples::<i16>().take(RATE as usize).map_while(|s| s.ok()).map(|s| s as f32 / 32768.0).collect();
            Ok(if x.is_empty() { None } else { Some(mono(&x, 1)) })
        }
    }
    impl Drop for Sound { fn drop(&mut self) { let _ = std::fs::remove_file(&self.tmp); } }
}
pub use os::Sound;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    /// KONTHO_FILES="a.mp4;b.mkv" KONTHO_SECONDS=12 cargo test every_kind_of_file -- --ignored --nocapture
    #[test] #[ignore] fn every_kind_of_file() {
        let want: f32 = std::env::var("KONTHO_SECONDS").unwrap().parse().unwrap();
        for f in std::env::var("KONTHO_FILES").unwrap().split(';') {
            let mut s = match Sound::open(f.as_ref()) { Ok(s) => s, Err(x) => { println!("{f}: {x}"); continue } };
            let (mut n, mut loud) = (0, 0f32);
            while let Some(x) = s.next().unwrap() { n += x.len(); loud = x.iter().fold(loud, |a, b| a.max(b.abs())); }
            let got = n as f32 / RATE as f32;
            println!("{f}: says {:.2} s, holds {got:.2} s, peak {loud:.2}", s.seconds);
            assert!((got - want).abs() < 0.3 && loud > 0.05);
        }
    }
    #[test] fn what_is_no_recording_is_refused() { assert!(Sound::open("Cargo.toml".as_ref()).is_err()); assert!(Sound::open("nothing.mp4".as_ref()).is_err()); }
}
