//! Microphone and system-sound capture as 16 kHz mono, plus the start/stop sounds and muting other audio.
use crate::store::{e, Res};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, LazyLock};
use std::time::Duration;

pub use crate::win::set_mute;

/// Windowed-sinc sample-rate conversion that keeps its state between chunks.
pub struct Resampler { step: f64, pos: f64, half: usize, table: Vec<f32>, buf: Vec<f32> }
const SUB: usize = 256;
impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        let cut = (1.0 / step).min(1.0) * 0.95;
        let half = (16.0 / cut).ceil() as usize;
        let table = (0..=half * SUB).map(|i| {
            let x = i as f64 / SUB as f64;
            let w = 0.5 + 0.5 * (std::f64::consts::PI * x / half as f64).cos();
            let a = std::f64::consts::PI * x * cut;
            ((if x == 0.0 { 1.0 } else { a.sin() / a }) * cut * w) as f32
        }).collect();
        Resampler { step, pos: half as f64, half, table, buf: vec![0.0; half] }
    }
    pub fn run(&mut self, x: &[f32]) -> Vec<f32> {
        if self.step == 1.0 { return x.to_vec(); }
        self.buf.extend_from_slice(x);
        let mut out = Vec::with_capacity((x.len() as f64 / self.step) as usize + 1);
        while self.pos + self.half as f64 + 1.0 < self.buf.len() as f64 {
            let c = self.pos as usize;
            let mut s = 0.0;
            for i in c + 1 - self.half..=c + self.half {
                let d = ((i as f64 - self.pos).abs() * SUB as f64).round() as usize;
                if let Some(k) = self.table.get(d) { s += self.buf[i] * k }
            }
            out.push(s);
            self.pos += self.step;
        }
        let drop = (self.pos as usize).saturating_sub(self.half);
        self.buf.drain(..drop);
        self.pos -= drop as f64;
        out
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use super::*;
    pub fn name(d: &cpal::Device) -> Option<String> { d.name().ok() }
    pub fn rate(c: &cpal::SupportedStreamConfig) -> u32 { c.sample_rate().0 }
    /// What the speakers play can be recorded from the speakers themselves.
    pub fn system(sink: impl FnMut(Vec<f32>) + Send + 'static) -> Res<(Box<dyn Any>, String)> {
        let d = cpal::default_host().default_output_device().ok_or("No speakers or headphones found.")?;
        let c = d.default_output_config().map_err(e)?;
        listen(d, c, sink)
    }
}
#[cfg(target_os = "macos")]
mod os {
    use super::*;
    pub fn name(d: &cpal::Device) -> Option<String> { Some(d.description().ok()?.name().to_string()) }
    pub fn rate(c: &cpal::SupportedStreamConfig) -> u32 { c.sample_rate() }
    pub fn system(mut sink: impl FnMut(Vec<f32>) + Send + 'static) -> Res<(Box<dyn Any>, String)> {
        let t = crate::mac_sound::Tap::open(move |rate| {
            let mut rs = Resampler::new(rate, 16_000);
            Box::new(move |x, ch| { let y = rs.run(&x.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect::<Vec<f32>>()); if !y.is_empty() { sink(y) } })
        })?;
        Ok((Box::new(t), "system sound".into()))
    }
}
use os::{name, rate};

pub fn microphones() -> Vec<String> {
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| name(&d)).collect()).unwrap_or_default()
}

#[derive(Clone)]
pub enum Source { Mic(Option<String>), System }

pub struct Capture { stop: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>> }
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() { t.thread().unpark(); let _ = t.join(); }
    }
}

/// Start capturing; `sink` gets 16 kHz mono chunks. Returns once audio is really flowing or with a readable reason why not.
pub fn capture(src: Source, sink: impl FnMut(Vec<f32>) + Send + 'static) -> Res<Capture> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Res<String>>();
    let s2 = stop.clone();
    let thread = std::thread::spawn(move || {
        // Test hook: play a WAV file as if it were the microphone or the speakers.
        let var = if matches!(src, Source::System) { "KONTHO_FAKE_SYSTEM" } else { "KONTHO_FAKE_MIC" };
        if let Ok(p) = std::env::var(var) { return fake(&p, sink, &s2, tx); }
        match open(&src, sink) {
            Ok((stream, name)) => {
                let _ = tx.send(Ok(name));
                while !s2.load(Ordering::Relaxed) { std::thread::park_timeout(Duration::from_millis(200)); }
                drop(stream);
            }
            Err(x) => { let _ = tx.send(Err(x)); }
        }
    });
    rx.recv_timeout(Duration::from_secs(6)).map_err(|_| "The microphone did not respond.".to_string())??;
    Ok(Capture { stop, thread: Some(thread) })
}

fn fake(p: &str, mut sink: impl FnMut(Vec<f32>), stop: &AtomicBool, tx: mpsc::Sender<Res<String>>) {
    let a = match crate::asr::read_wav(p.as_ref()) { Ok(a) => a, Err(x) => { let _ = tx.send(Err(x)); return } };
    let _ = tx.send(Ok("test file".into()));
    let t0 = std::time::Instant::now();
    for (i, c) in a.chunks(480).chain(std::iter::repeat(&[0.0f32; 480][..])).enumerate() {
        if stop.load(Ordering::Relaxed) { break }
        sink(c.to_vec());
        std::thread::sleep((t0 + Duration::from_millis(30 * (i as u64 + 1))).saturating_duration_since(std::time::Instant::now()));
    }
}

/// The sound flows for as long as the first thing that is returned lives.
fn open(src: &Source, sink: impl FnMut(Vec<f32>) + Send + 'static) -> Res<(Box<dyn Any>, String)> {
    let Source::Mic(want) = src else { return os::system(sink) };
    let host = cpal::default_host();
    // A chosen microphone that is unplugged falls back to the default instead of failing.
    let named = want.as_ref().and_then(|w| host.input_devices().ok()?.find(|d| name(d).is_some_and(|n| &n == w)));
    let d = named.or_else(|| host.default_input_device()).ok_or(crate::win::NO_MIC)?;
    let c = d.default_input_config().map_err(|x| format!("The microphone cannot be used: {x}"))?;
    listen(d, c, sink)
}
fn listen(dev: cpal::Device, cfg: cpal::SupportedStreamConfig, sink: impl FnMut(Vec<f32>) + Send + 'static) -> Res<(Box<dyn Any>, String)> {
    let name = name(&dev).unwrap_or_default();
    let (ch, fmt) = (cfg.channels() as usize, cfg.sample_format());
    let mut rs = Resampler::new(rate(&cfg), 16_000);
    let mut sink = sink;
    let mut feed = move |x: &mut dyn Iterator<Item = f32>| {
        let v: Vec<f32> = x.collect();
        let mono: Vec<f32> = v.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
        let y = rs.run(&mono);
        if !y.is_empty() { sink(y) }
    };
    let err = |x| eprintln!("audio stream: {x}");
    let c = cfg.config();
    let stream = match fmt {
        cpal::SampleFormat::F32 => dev.build_input_stream(&c, move |d: &[f32], _: &_| feed(&mut d.iter().copied()), err, None),
        cpal::SampleFormat::I16 => dev.build_input_stream(&c, move |d: &[i16], _: &_| feed(&mut d.iter().map(|s| *s as f32 / 32768.0)), err, None),
        cpal::SampleFormat::I32 => dev.build_input_stream(&c, move |d: &[i32], _: &_| feed(&mut d.iter().map(|s| *s as f32 / 2147483648.0)), err, None),
        f => return Err(format!("This audio device uses a format Kontho does not support ({f}).")),
    }.map_err(|x| format!("{} ({x})", crate::win::MIC_BLOCKED))?;
    stream.play().map_err(e)?;
    Ok((Box::new(stream), name))
}

// ---- sounds: short soft blips, synthesised once
fn tone(notes: &[(f32, f32)]) -> Vec<u8> {
    let (sr, mut pcm) = (44_100f32, vec![]);
    for &(f, len) in notes {
        let n = (sr * len) as usize;
        for i in 0..n {
            let t = i as f32 / sr;
            let env = (t / 0.006).min(1.0) * (-(t / len) * 4.0).exp();
            let w = std::f32::consts::TAU * f * t;
            pcm.push(((w.sin() + 0.25 * (2.0 * w).sin()) * env * 0.16 * 32767.0) as i16);
        }
    }
    let n = pcm.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + n as usize);
    o.extend(b"RIFF"); o.extend((36 + n).to_le_bytes()); o.extend(b"WAVEfmt "); o.extend(16u32.to_le_bytes());
    o.extend(1u16.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(44_100u32.to_le_bytes()); o.extend(88_200u32.to_le_bytes());
    o.extend(2u16.to_le_bytes()); o.extend(16u16.to_le_bytes()); o.extend(b"data"); o.extend(n.to_le_bytes());
    pcm.iter().for_each(|s| o.extend(s.to_le_bytes()));
    o
}
static START: LazyLock<Vec<u8>> = LazyLock::new(|| tone(&[(523.25, 0.07), (783.99, 0.13)]));
static STOP: LazyLock<Vec<u8>> = LazyLock::new(|| tone(&[(783.99, 0.07), (523.25, 0.13)]));
static FAIL: LazyLock<Vec<u8>> = LazyLock::new(|| tone(&[(311.13, 0.10), (233.08, 0.18)]));
pub fn blip(which: &str) {
    let w: &'static Vec<u8> = match which { "start" => &START, "stop" => &STOP, _ => &FAIL };
    crate::win::play(w);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn power(x: &[f32]) -> f32 { x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32 }
    fn sine(f: f32, sr: u32) -> Vec<f32> { (0..sr).map(|i| (std::f32::consts::TAU * f * i as f32 / sr as f32).sin()).collect() }
    #[test] fn resampling_keeps_speech_and_removes_what_would_alias() {
        for sr in [44_100u32, 48_000, 96_000] {
            let run = |f| { let mut r = Resampler::new(sr, 16_000); let mut o = vec![]; for c in sine(f, sr).chunks(441) { o.extend(r.run(c)) } o };
            let (keep, drop) = (run(1000.0), run(11_000.0));
            assert!((keep.len() as i32 - 16_000).abs() < 60, "{sr}: {}", keep.len());
            assert!((power(&keep[200..]) - 0.5).abs() < 0.02, "{sr}: {}", power(&keep[200..]));
            assert!(power(&drop[200..]) < 1e-4, "{sr}: {}", power(&drop[200..]));
        }
    }
    /// Needs real audio devices. Checks only that they open; the audio itself is discarded.
    #[test] #[ignore] fn devices_open() {
        for (n, s) in [("microphone", Source::Mic(None)), ("system sound", Source::System)] {
            let t = std::time::Instant::now();
            let (tx, rx) = mpsc::channel();
            let r = capture(s, move |x| { let _ = tx.send(x.len()); });
            println!("{n}: {:?} after {:?}, first audio {:?} at {:?}", r.as_ref().map(|_| ()).map_err(|e| e.clone()), t.elapsed(), rx.recv_timeout(Duration::from_millis(700)).ok(), t.elapsed());
            assert!(r.is_ok());
        }
    }
}
