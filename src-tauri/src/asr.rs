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
pub struct Outcome { pub text: String, pub lang: String, pub audio: Vec<f32>, pub cancelled: bool, /** Which second try found the words, if one was needed. */ pub rescue: &'static str }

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
    pub fn transcribe(&self, audio: &[f32], langs: &[String], phrases: &[String]) -> Res<(String, String)> { self.whole(&louder(audio), langs, phrases, tinyasr::DEFAULT_BEAM) }
    fn whole(&self, audio: &[f32], langs: &[String], phrases: &[String], beam: usize) -> Res<(String, String)> {
        let lang = match langs { [] => "en".into(), [l] => l.clone(), _ => self.detect(audio, langs)?.map_or(langs[0].clone(), |x| x.0) };
        let m = self.models(&lang)?;
        let mut t = Transcription::new(&m, &lang, beam)?;
        t.set_context_phrases(&phrases.iter().map(String::as_str).collect::<Vec<_>>(), BIAS);
        t.push(audio);
        t.finish();
        Ok((join(&t.flatten().collect::<Vec<_>>()), lang))
    }

    /// The careful last pass sometimes writes nothing, or loses half a sentence, where the live pass had heard the words
    /// (a weak microphone, a noisy room, another language than expected). Words the user has seen never just vanish:
    /// a simpler search tries again, and if that fails too, what was shown is what counts.
    fn keep(&self, mut o: Outcome, shown: (String, String), phrases: &[String]) -> Outcome {
        let size = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).count();
        let want = size(&shown.0);
        if want == 0 || size(&o.text) * 2 >= want { return o }
        if o.audio.len() < RATE * 180 {
            let x = louder(&o.audio);
            let mut langs = vec![shown.1.clone()];
            if !o.lang.is_empty() && o.lang != shown.1 { langs.push(o.lang.clone()) }
            for l in langs {
                if let Ok((t, l)) = self.whole(&x, &[l], phrases, 1) { if size(&t) * 2 >= want { return Outcome { text: t, lang: l, rescue: "second try", ..o } } }
            }
        }
        (o.text, o.lang, o.rescue) = (shown.0, shown.1, "live words");
        o
    }

    /// Recognise while the user speaks: `partial` gets the words as they come, and almost nothing is left to compute at the end.
    pub fn live(&self, langs: &[String], phrases: &[String], rx: &Receiver<Msg>, mut partial: impl FnMut(&str)) -> Res<Outcome> {
        let bias: Vec<&str> = phrases.iter().map(String::as_str).collect();
        let (mut audio, t0): (Vec<f32>, _) = (vec![], std::time::Instant::now());
        let one = langs.len() < 2;
        let mut lang = if one { Some(langs.first().map_or("en".to_string(), Clone::clone)) } else { None };
        // When to listen for the language (again): a first guess at once, so that words show up right away, then a few more looks.
        let (mut look, mut doubt) = (RATE / 2, false);
        let mut shown = (String::new(), String::new()); // the words on screen, and their language
        'again: loop {
            let m = match &lang { Some(l) => Some(self.models(l)?), None => None };
            // low_cpu spaces out the preview's re-decodes; the clock lets a fast PC do them more often than a slow one.
            let mut s = match (&m, &lang) {
                (Some(m), Some(l)) => { let mut s = Session::new(m, l, tinyasr::Options { low_cpu: true, clock: Some(Box::new(move || t0.elapsed().as_secs_f64())), ..Default::default() })?; s.set_context_phrases(&bias, BIAS); Some(s) }
                _ => None,
            };
            let mut done: Vec<Word> = vec![];
            let mut fed = 0; // how much of `audio` the live pass has heard
            loop {
                // Small bites, so that "stop" is noticed at once even with a backlog.
                let to = audio.len().min(fed + RATE / 2);
                if let Some(s) = &mut s { if to > fed {
                    if let Some(t) = apply(s.push(&audio[fed..to]), &mut done) { if !t.is_empty() { partial(&t); shown = (t, lang.clone().unwrap_or_default()) } }
                    fed = to;
                } } else { fed = audio.len() }
                let mut stop = false;
                let mut next = if fed == audio.len() { rx.recv().map_or(Some(Msg::Stop), Some) } else { None };
                loop { // take everything that queued up meanwhile
                    match next.take() {
                        Some(Msg::Audio(x)) => audio.extend(x),
                        Some(Msg::Cancel) => return Ok(Outcome { cancelled: true, audio, lang: lang.unwrap_or_default(), ..Default::default() }),
                        Some(Msg::Stop) => { stop = true; break }
                        None => {}
                    }
                    match rx.try_recv() { Ok(x) => next = Some(x), Err(std::sync::mpsc::TryRecvError::Empty) => break, Err(_) => { stop = true; break } }
                }
                if stop {
                    // Decoding a whole short clip at once is faster than finishing the live pass, and hears it in full context.
                    // It is also the way out when the live pass has fallen behind.
                    let (len, behind) = (audio.len(), audio.len() - fed);
                    if let (Some(s), Some(l), false) = (&mut s, &lang, len < RATE * 30 || (behind > RATE && len < RATE * 180)) {
                        apply(s.push(&audio[fed..]), &mut done);
                        apply(s.finish(), &mut done);
                        return Ok(self.keep(Outcome { text: join(&done), lang: l.clone(), audio, ..Default::default() }, shown, phrases));
                    }
                    let settled = lang.filter(|_| one || len > RATE * 12);
                    let (text, lang) = match settled { Some(l) => self.transcribe(&audio, &[l], phrases)?, None => self.transcribe(&audio, langs, phrases)? };
                    return Ok(self.keep(Outcome { text, lang, audio, ..Default::default() }, shown, phrases));
                }
                if !one && audio.len() >= look && look <= RATE * 12 {
                    let found = self.detect(&audio, langs)?.map(|x| x.0);
                    look = audio.len() + if found.is_none() { RATE / 4 } else if audio.len() < RATE * 4 { RATE / 2 } else { RATE * 2 };
                    if let Some(l) = found {
                        let other = lang.as_ref() != Some(&l);
                        // Early on every new answer counts. Later it takes two in a row, or one odd word would turn the whole text around.
                        if other && (lang.is_none() || audio.len() < RATE * 5 / 2 || doubt) { lang = Some(l); doubt = false; continue 'again }
                        doubt = other;
                    }
                }
            }
        }
    }
    /// Give the memory back. The models are read again, within half a second, when someone starts to speak.
    pub fn rest(&self) { self.loaded.lock().clear(); *self.lid.lock() = None; }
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

/// A quiet microphone, brought up to the level of normal speech: the last pass overlooks speech that is very faint.
fn louder(x: &[f32]) -> std::borrow::Cow<'_, [f32]> {
    let mut v: Vec<f32> = x.chunks(RATE / 50).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
    v.sort_by(f32::total_cmp);
    let loud = v.get(v.len() * 95 / 100).copied().unwrap_or(0.0);
    let gain = 0.1 / loud.max(0.002);
    if loud < 2e-4 || gain < 1.5 { x.into() } else { x.iter().map(|x| (x * gain).clamp(-1.0, 1.0)).collect::<Vec<_>>().into() }
}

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
    /// How long after a word is spoken it can be read, with sound that arrives as from a real microphone.
    /// KONTHO_CLIPS="a.wav;b.wav" cargo test live_delay --profile quick -- --ignored --nocapture
    #[test] #[ignore] fn live_delay() {
        let t = std::time::Instant::now();
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech"));
        let l: Vec<String> = vec!["en".into(), "bn".into()];
        en.warm(&l); println!("models loaded in {:?}", t.elapsed());
        let clips = std::env::var("KONTHO_CLIPS").unwrap();
        std::thread::scope(|sc| for f in clips.split(';') { let (en, l) = (&en, &l); sc.spawn(move || {
            let a = read_wav(f.as_ref()).unwrap();
            let words = |gain: f32| en.transcribe(&a.iter().map(|x| x * gain).collect::<Vec<_>>(), l, &[]).unwrap();
            let (full, lang) = words(1.0);
            println!("{f} {lang}: {full}"); for g in [0.1f32, 0.03] { println!("   {:.0} dB: {}", 20.0 * g.log10(), words(g).0); }
            let m = en.models(&lang).unwrap(); let mut t = Transcription::new(&m, &lang, tinyasr::DEFAULT_BEAM).unwrap(); t.push(&a); t.finish();
            let ends: Vec<f32> = t.flatten().map(|w| w.end).collect();
            let (tx, rx) = std::sync::mpsc::channel(); let t0 = std::time::Instant::now();
            let a2 = a.clone(); let h = std::thread::spawn(move || { for (i, c) in a2.chunks(160).enumerate() { std::thread::sleep(std::time::Duration::from_millis(10 * (i as u64 + 1)).saturating_sub(t0.elapsed())); let _ = tx.send(Msg::Audio(c.to_vec())); } let _ = tx.send(Msg::Stop); std::time::Instant::now() });
            let mut seen: Vec<(f32, usize)> = vec![];
            let o = en.live(l, &[], &rx, |t| seen.push((t0.elapsed().as_secs_f32(), t.split_whitespace().count()))).unwrap();
            let after = h.join().unwrap().elapsed();
            let mut lag: Vec<f32> = ends.iter().enumerate().filter_map(|(i, e)| seen.iter().find(|x| x.1 > i).map(|x| x.0 - e)).collect(); let n = lag.len(); lag.sort_by(f32::total_cmp);
            println!("   {} live: first words at {:.2}s (the first one ended at {:.2}s), {} updates, word lag median {:.2}s, worst tenth {:.2}s; finished {:?} after the end\n   {}", f, seen[0].0, ends[0], seen.len(), lag[n / 2], lag[n * 9 / 10], after, o.text);
        }); });
    }
    #[test] fn words_that_were_shown_are_never_lost() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), Path::new(env!("CARGO_MANIFEST_DIR")).join("speech"));
        let o = |t: &str| Outcome { text: t.into(), lang: "en".into(), audio: vec![0.0; RATE], ..Default::default() };
        let shown = || ("We meet at ten tomorrow.".to_string(), "bn".to_string());
        for t in ["", "We"] { let r = en.keep(o(t), shown(), &[]); assert_eq!((r.text.as_str(), r.lang.as_str(), r.rescue), ("We meet at ten tomorrow.", "bn", "live words")); }
        let r = en.keep(o("We met at ten."), shown(), &[]); assert_eq!((r.text.as_str(), r.rescue), ("We met at ten.", "")); // the last pass knows better
        assert_eq!(en.keep(o(""), Default::default(), &[]).text, "");
        assert_eq!(en.transcribe(&vec![0.0; RATE], &["en".into(), "bn".into()], &[]).unwrap().0, "");
    }
    #[test] fn weak_microphones_are_lifted() {
        let tone = |g: f32| (0..RATE).map(|i| (i as f32 * 0.2).sin() * g).collect::<Vec<_>>();
        let top = |x: &[f32]| louder(x).iter().fold(0f32, |a, b| a.max(b.abs()));
        assert!((0.12..0.16).contains(&top(&tone(0.01))));
        assert_eq!((top(&tone(0.5)), top(&tone(0.0001)), louder(&[]).len()), (top(&tone(0.5)), top(&tone(0.0001)), 0));
        assert!(matches!(louder(&tone(0.5)), std::borrow::Cow::Borrowed(_)) && matches!(louder(&tone(0.0001)), std::borrow::Cow::Borrowed(_)));
    }
    /// Words were shown while speaking, and then nothing came out.
    #[test] #[ignore] fn shown_then_lost() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech"));
        let sets: [&[&str]; 3] = [&["en"], &["en", "bn"], &["bn"]];
        en.warm(&["en".into(), "bn".into()]);
        let mut jobs = vec![];
        for f in std::env::var("KONTHO_CLIPS").unwrap().split(';') {
            let a = read_wav(f.as_ref()).unwrap();
            for l in sets { for (gain, noise) in [(1.0f32, 0.0f32), (0.1, 0.0), (0.03, 0.0), (0.01, 0.0), (0.1, 0.01), (0.03, 0.004), (0.3, 0.05), (1.0, 0.1), (0.0, 0.003), (0.0, 0.03)] { for cut in [0usize, RATE * 3 / 2] {
                let mut seed = 7u32; let n = if cut == 0 { a.len() } else { a.len().min(cut) };
                let b: Vec<f32> = a[..n].iter().map(|x| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); x * gain + (seed as f32 / u32::MAX as f32 - 0.5) * 2.0 * noise }).collect();
                jobs.push((format!("{} {l:?} x{gain} noise {noise} {:.1} s", f.rsplit('/').next().unwrap(), n as f32 / RATE as f32), l.iter().map(|x| x.to_string()).collect::<Vec<_>>(), b));
            } } }
        }
        let (n, next, lost, saved) = (jobs.len(), std::sync::atomic::AtomicUsize::new(0), Mutex::new(0), Mutex::new(0));
        std::thread::scope(|sc| for _ in 0..std::env::var("W").map_or(4, |x| x.parse().unwrap()) { sc.spawn(|| loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); let Some((name, l, a)) = jobs.get(i) else { break };
            let (tx, rx) = std::sync::mpsc::channel(); let a2 = a.clone();
            std::thread::spawn(move || { for c in a2.chunks(960) { std::thread::sleep(Duration::from_millis(20)); let _ = tx.send(Msg::Audio(c.to_vec())); } let _ = tx.send(Msg::Stop); });
            let mut shown = String::new();
            let o = en.live(l, &[], &rx, |t| shown = t.into()).unwrap();
            let nw = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).count();
            if !o.rescue.is_empty() { *saved.lock() += 1; println!("SAVED {name} by {}: “{}”\n      shown “{shown}”", o.rescue, o.text); }
            if nw(&o.text) * 2 < nw(&shown) { *lost.lock() += 1; println!("LOST {name}: shown “{shown}”"); }
            if name.contains("x0 noise") && !o.text.is_empty() { println!("NOISE {name}: “{}” shown “{shown}”", o.text); }
        }); });
        println!("{} of {n} lost, {} saved", lost.lock(), saved.lock());
        assert_eq!(*lost.lock(), 0);
    }
    /// Quiet recordings read like the clear one.
    #[test] #[ignore] fn quiet_as_clear() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech")); let l: Vec<String> = vec!["en".into(), "bn".into()];
        let words = |t: &str| t.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect::<Vec<_>>();
        for f in std::env::var("KONTHO_CLIPS").unwrap().split(';') {
            let a = read_wav(f.as_ref()).unwrap(); let clear = words(&en.whole(&a, &l, &[], 4).unwrap().0);
            for g in [1.0f32, 0.1, 0.03, 0.01] {
                let x: Vec<f32> = a.iter().map(|x| (x * g * 32767.0).round() / 32767.0).collect();
                let miss = |t: (String, String)| { let w = words(&t.0); clear.iter().filter(|c| !w.contains(c)).count() };
                println!("{} x{g}: of {} words missing {} before, {} now", f.rsplit('/').next().unwrap(), clear.len(), miss(en.whole(&x, &l, &[], 4).unwrap()), miss(en.transcribe(&x, &l, &[]).unwrap()));
            }
        }
    }
}
