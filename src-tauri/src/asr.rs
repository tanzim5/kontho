//! TinyASR: which pack recognises which language, loading packs, and turning live audio into text.
use crate::store::{e, Res};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tinyasr::{Event, Models, Session, Transcription, Word};

pub const RATE: usize = 16_000;
/// How strongly recognition leans towards dictionary words. Measured: below 3 an unknown name is still misheard.
const BIAS: f32 = 3.0;

#[derive(Serialize, Deserialize)]
pub struct FileInfo { pub id: String, pub file: String, pub size: u64, pub sha256: String, #[serde(default)] pub langs: Vec<String> }
#[derive(Serialize, Deserialize)]
pub struct Lang { pub code: String, pub name: String, pub packs: Vec<String> }
#[derive(Serialize, Deserialize)]
pub struct Catalog { pub base: String, pub support: Vec<FileInfo>, pub packs: Vec<FileInfo>, pub langs: Vec<Lang> }

pub static CATALOG: LazyLock<Catalog> = LazyLock::new(|| serde_json::from_str(include_str!("catalog.json")).expect("catalog.json is generated and valid"));

pub enum Msg { Audio(Vec<f32>), Stop, Cancel }

#[derive(Default, Debug, Clone)]
pub struct Outcome { pub text: String, pub lang: String, pub audio: Vec<f32>, pub cancelled: bool }

/// `dir` holds downloaded models, `included` the ones that came with the installer (English and Bengali).
pub struct Engine { dir: PathBuf, included: PathBuf, loaded: Mutex<Vec<(String, Arc<Models>)>>, lid: Mutex<Option<Arc<tinyasr::lid::Model>>> }

fn threads() -> usize { std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4)) }

impl Engine {
    pub fn new(dir: PathBuf, included: PathBuf) -> Engine { let _ = std::fs::create_dir_all(&dir); Engine { dir, included, loaded: Mutex::default(), lid: Mutex::default() } }
    fn path(&self, f: &FileInfo) -> PathBuf { if self.is_included(f) { &self.included } else { &self.dir }.join(f.file.trim_end_matches(".gz")) }
    fn is_included(&self, f: &FileInfo) -> bool { self.included.join(f.file.trim_end_matches(".gz")).is_file() }
    pub fn included(&self) -> Vec<&'static str> { CATALOG.packs.iter().filter(|f| self.is_included(f)).map(|f| f.id.as_str()).collect() }
    pub fn installed(&self) -> Vec<String> {
        CATALOG.support.iter().chain(&CATALOG.packs).filter(|f| self.path(f).is_file()).map(|f| f.id.clone()).collect()
    }
    /// The pack to use for a language: one already on disk if there is one, else the preferred download.
    pub fn pack_for(&self, lang: &str) -> Res<&'static FileInfo> {
        let l = CATALOG.langs.iter().find(|l| l.code == lang).ok_or_else(|| format!("Unknown language “{lang}”."))?;
        let find = |id: &String| CATALOG.packs.iter().find(|p| &p.id == id);
        l.packs.iter().filter_map(find).find(|p| self.path(p).is_file()).or_else(|| l.packs.iter().find_map(find)).ok_or_else(|| "No model for this language.".into())
    }
    /// What still has to be downloaded before these languages work.
    pub fn missing(&self, langs: &[String]) -> Vec<&'static FileInfo> {
        let mut v: Vec<&'static FileInfo> = CATALOG.support.iter().collect();
        for l in langs { if let Ok(p) = self.pack_for(l) { if !v.iter().any(|x| x.id == p.id) { v.push(p) } } }
        v.retain(|f| !self.path(f).is_file());
        v
    }
    /// Download one file, check it against the published SHA-256, and only then unpack it into place.
    pub fn download(&self, f: &FileInfo, mut progress: impl FnMut(u64)) -> Res<()> {
        let r = crate::fetch::agent().get(&format!("{}{}", CATALOG.base, f.file)).call().map_err(|x| format!("Could not download the {} model: {x}", f.id))?;
        let (mut src, mut data, mut buf) = (r.into_reader().take(f.size + 1), Vec::with_capacity(f.size as usize), vec![0u8; 1 << 16]);
        loop {
            let n = src.read(&mut buf).map_err(|x| format!("The download stopped: {x}"))?;
            if n == 0 { break }
            data.extend_from_slice(&buf[..n]);
            progress(data.len() as u64);
        }
        let hash: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if hash != f.sha256 { return Err(format!("The {} model arrived damaged (checksum mismatch). Please try again.", f.id)); }
        let part = self.dir.join(format!("{}.part", f.id));
        let mut out = std::fs::File::create(&part).map_err(e)?;
        std::io::copy(&mut flate2::read::GzDecoder::new(&data[..]), &mut out).map_err(e)?;
        out.flush().map_err(e)?;
        drop(out);
        std::fs::rename(&part, self.path(f)).map_err(e)
    }
    pub fn remove(&self, id: &str) -> Res<()> {
        let f = CATALOG.packs.iter().find(|p| p.id == id).ok_or("Unknown model.")?;
        if self.is_included(f) { return Err("This model is part of Kontho and can’t be removed.".into()); }
        self.loaded.lock().retain(|(k, _)| k != id);
        std::fs::remove_file(self.path(f)).map_err(e)
    }

    fn support(&self, id: &str) -> Res<PathBuf> {
        let f = CATALOG.support.iter().find(|f| f.id == id).unwrap();
        let p = self.path(f);
        if p.is_file() { Ok(p) } else { Err("Speech models are not downloaded yet. Open Kontho to finish setup.".into()) }
    }
    pub fn models(&self, lang: &str) -> Res<Arc<Models>> {
        let f = self.pack_for(lang)?;
        let mut l = self.loaded.lock();
        if let Some(i) = l.iter().position(|(k, _)| k == &f.id) {
            let x = l.remove(i);
            l.push(x);
            return Ok(l.last().unwrap().1.clone());
        }
        let p = self.path(f);
        if !p.is_file() { return Err(format!("The model for {} is not downloaded yet.", lang_name(lang))); }
        let mut m = Models::load_file(&p, self.support("silero_vad.onnx.gz")?)?;
        if let Ok(par) = self.support("tinypar.tpar.gz") { let _ = m.set_para_file(Some(&par)); }
        m.set_threads(threads());
        let m = Arc::new(m);
        if l.len() >= 3 { l.remove(0); } // ~100 MB each: keep the few in use
        l.push((f.id.clone(), m.clone()));
        Ok(m)
    }
    fn lid(&self) -> Res<Arc<tinyasr::lid::Model>> {
        let mut g = self.lid.lock();
        if let Some(m) = &*g { return Ok(m.clone()); }
        let mut m = tinyasr::lid::Model::from_file(self.support("tinylid.bin.gz")?)?;
        m.set_vad(&std::fs::read(self.support("silero_vad.onnx.gz")?).map_err(e)?)?;
        m.set_threads(threads());
        let m = Arc::new(m);
        *g = Some(m.clone());
        Ok(m)
    }
    /// Which of the user's languages is being spoken. None: no speech in there yet.
    fn detect(&self, audio: &[f32], langs: &[String]) -> Res<Option<(String, f32)>> {
        let c: Vec<&str> = langs.iter().map(String::as_str).collect();
        Ok(self.lid()?.detect(audio, &c))
    }

    /// A finished recording, in one go.
    pub fn transcribe(&self, audio: &[f32], langs: &[String], phrases: &[String]) -> Res<(String, String)> {
        let lang = match langs { [] => "en".into(), [l] => l.clone(), _ => self.detect(audio, langs)?.map_or(langs[0].clone(), |x| x.0) };
        let m = self.models(&lang)?;
        let mut t = Transcription::new(&m, &lang, tinyasr::DEFAULT_BEAM)?;
        t.set_context_phrases(&phrases.iter().map(String::as_str).collect::<Vec<_>>(), BIAS);
        t.push(audio);
        t.finish();
        Ok((join(&t.flatten().collect::<Vec<_>>()), lang))
    }

    /// Recognise while the user speaks, so that almost nothing is left to compute when they stop.
    pub fn live(&self, langs: &[String], phrases: &[String], rx: &Receiver<Msg>, mut partial: impl FnMut(&str)) -> Res<Outcome> {
        let mut audio: Vec<f32> = vec![];
        let mut lang = if let [l] = langs { Some(l.clone()) } else { None };
        let mut tried = 0;
        while lang.is_none() {
            match rx.recv() {
                Ok(Msg::Audio(x)) => audio.extend(x),
                Ok(Msg::Cancel) => return Ok(Outcome { cancelled: true, audio, ..Default::default() }),
                Ok(Msg::Stop) | Err(_) => { // short utterance: decide on all of it
                    let (text, lang) = self.transcribe(&audio, langs, phrases)?;
                    return Ok(Outcome { text, lang, audio, cancelled: false });
                }
            }
            if audio.len() >= tried + RATE * 3 / 2 {
                tried = audio.len();
                if let Some((l, p)) = self.detect(&audio, langs)? { if p > 0.8 || audio.len() > RATE * 5 { lang = Some(l) } }
            }
        }
        let lang = lang.unwrap();
        let m = self.models(&lang)?;
        // low_cpu spaces out the preview's re-decodes: a third less work, and Bengali no longer lags on long sentences.
        let mut s = Session::new(&m, &lang, tinyasr::Options { low_cpu: true, ..Default::default() })?;
        s.set_context_phrases(&phrases.iter().map(String::as_str).collect::<Vec<_>>(), BIAS);
        let mut done: Vec<Word> = vec![];
        let mut fed = 0; // how much of `audio` the live pass has heard
        loop {
            // Small bites, so that "stop" is noticed at once even with a backlog.
            let to = audio.len().min(fed + RATE / 2);
            if to > fed {
                if let Some(t) = apply(s.push(&audio[fed..to]), &mut done) { partial(&t) }
                fed = to;
            }
            let mut stop = false;
            let mut next = if fed == audio.len() { rx.recv().map_or(Some(Msg::Stop), Some) } else { None };
            loop { // take everything that queued up meanwhile
                match next.take() {
                    Some(Msg::Audio(x)) => audio.extend(x),
                    Some(Msg::Cancel) => return Ok(Outcome { cancelled: true, audio, lang, ..Default::default() }),
                    Some(Msg::Stop) => { stop = true; break }
                    None => {}
                }
                match rx.try_recv() { Ok(x) => next = Some(x), Err(std::sync::mpsc::TryRecvError::Empty) => break, Err(_) => { stop = true; break } }
            }
            if stop {
                // Decoding a whole short clip at once is faster than finishing the live pass, and hears it in full context.
                // It is also the way out when the live pass has fallen behind.
                let (len, behind) = (audio.len(), audio.len() - fed);
                if len < RATE * 30 || (behind > RATE && len < RATE * 180) {
                    let (text, lang) = self.transcribe(&audio, &[lang], phrases)?;
                    return Ok(Outcome { text, lang, audio, cancelled: false });
                }
                apply(s.push(&audio[fed..]), &mut done);
                apply(s.finish(), &mut done);
                return Ok(Outcome { text: join(&done), lang, audio, cancelled: false });
            }
        }
    }
    /// Load what these languages need, so that the first dictation is as quick as the rest.
    pub fn warm(&self, langs: &[String]) {
        if langs.len() > 1 { let _ = self.lid(); }
        for l in langs.iter().take(3) { let _ = self.models(l); }
    }

    /// Meetings: hand out finished sentences with their times. `clock` keeps time while a source delivers nothing (Windows
    /// sends no loopback audio at all when nothing is playing), by filling the gap with silence.
    pub fn stream(&self, lang: &str, phrases: &[String], rx: &Receiver<Msg>, mut sentence: impl FnMut(f32, f32, String, &[f32])) -> Res<()> {
        let m = self.models(lang)?;
        let mut s = Session::new(&m, lang, tinyasr::Options { low_cpu: true, ..Default::default() })?;
        s.set_context_phrases(&phrases.iter().map(String::as_str).collect::<Vec<_>>(), BIAS);
        let (t0, mut fed) = (std::time::Instant::now(), 0usize);
        // The sound of the last minutes, so that a sentence can be handed over together with the voice that said it.
        let (mut heard, mut base): (Vec<f32>, usize) = (vec![], 0);
        let mut out = |ev: Vec<Event>, new: &[f32]| {
            heard.extend_from_slice(new);
            for x in ev {
                if let Event::Commit(w) = x { if let (Some(a), Some(b)) = (w.first(), w.last()) {
                    let at = |t: f32| ((t.max(0.0) * RATE as f32) as usize).saturating_sub(base).min(heard.len());
                    let (i, j) = (at(a.start), at(b.end));
                    sentence(a.start, b.end, join(&w), &heard[i..j.max(i)]);
                } }
            }
            if heard.len() > RATE * 180 { let cut = heard.len() - RATE * 120; heard.drain(..cut); base += cut; }
        };
        loop {
            let x = match rx.recv_timeout(Duration::from_millis(400)) {
                Ok(Msg::Audio(x)) => x,
                Err(RecvTimeoutError::Timeout) => vec![],
                _ => break,
            };
            let due = (t0.elapsed().as_secs_f64() * RATE as f64) as usize;
            let gap = due.saturating_sub(fed + x.len());
            if gap > RATE * 3 / 10 { let z = vec![0.0; gap]; out(s.push(&z), &z); fed += gap; }
            fed += x.len();
            if !x.is_empty() { out(s.push(&x), &x) }
        }
        out(s.finish(), &[]);
        Ok(())
    }
}

pub fn lang_name(code: &str) -> &str { CATALOG.langs.iter().find(|l| l.code == code).map_or(code, |l| &l.name) }

/// Fold events into the committed words; returns the text to preview when it changed.
fn apply(ev: Vec<Event>, done: &mut Vec<Word>) -> Option<String> {
    let mut show = None;
    for x in ev {
        match x {
            Event::Commit(w) => { done.extend(w); show = Some(join(done)) }
            Event::Replace(w) => { *done = w; show = Some(join(done)) }
            Event::Partial { open, tail } => { let mut v = done.clone(); v.extend(open); v.extend(tail); show = Some(join(&v)) }
            Event::Eou { .. } => {}
        }
    }
    show
}

pub fn join(w: &[Word]) -> String {
    let mut s = String::new();
    for x in w {
        if !s.is_empty() && !x.join && !s.ends_with('\n') { s.push(' ') }
        s.push_str(&x.text);
    }
    s
}

pub fn read_wav(p: &Path) -> Res<Vec<f32>> {
    let mut r = hound::WavReader::open(p).map_err(|_| "The recording for this entry is no longer there.")?;
    let v: Vec<f32> = r.samples::<i16>().map(|s| s.map(|s| s as f32 / 32768.0)).collect::<Result<_, _>>().map_err(e)?;
    Ok(v)
}
pub fn write_wav(p: &Path, x: &[f32]) -> Res<()> {
    let mut w = hound::WavWriter::create(p, hound::WavSpec { channels: 1, sample_rate: RATE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int }).map_err(e)?;
    for s in x { w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(e)? }
    w.finalize().map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn english_and_bengali_need_no_download() {
        let dir = std::env::temp_dir().join(crate::store::new_id());
        let l = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let x = Engine::new(dir.join("models"), Path::new(env!("CARGO_MANIFEST_DIR")).join("speech"));
        assert_eq!(crate::store::Settings::default().languages, l(&["en", "bn"]));
        assert!(x.missing(&l(&["en", "bn"])).is_empty());
        assert_eq!(x.included(), ["bn", "en-es-it-pt"]);
        assert!(x.remove("bn").is_err() && x.pack_for("bn").is_ok());
        assert_eq!(x.missing(&l(&["en", "bn", "fr"])).iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["fr-de"]);
        // Without the included files everything is a download, as before.
        assert_eq!(Engine::new(dir.join("models"), dir.join("none")).missing(&l(&["en", "bn"])).len(), 5);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
