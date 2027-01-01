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

pub enum Msg { Audio(Vec<f32>), /** The key was let go; the last syllable may still come, then Stop. */ Ending, Stop, Cancel }

#[derive(Default, Debug, Clone)]
pub struct Outcome { pub text: String, /** the language most of it is in */ pub lang: String, /** What was said in which language, when it was more than one. */ pub parts: Vec<(String, String)>, pub audio: Vec<f32>, pub cancelled: bool, /** Which second try found the words, if one was needed. */ pub rescue: &'static str }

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

    #[cfg(test)] pub fn transcribe(&self, audio: &[f32], langs: &[String], phrases: &[String]) -> Res<(String, String)> { let o = self.mixed(audio, langs, phrases, None, &[])?; Ok((o.text, o.lang)) }
    fn whole(&self, audio: &[f32], langs: &[String], phrases: &[String], beam: usize) -> Res<(String, String)> {
        let lang = match langs { [] => "en".into(), [l] => l.clone(), _ => self.detect(audio, langs)?.map_or(langs[0].clone(), |x| x.0) };
        let m = self.models(&lang)?;
        let mut t = Transcription::new(&m, &lang, beam)?;
        t.set_context_phrases(&phrases.iter().map(String::as_str).collect::<Vec<_>>(), BIAS);
        t.push(audio);
        t.finish();
        Ok((join(&t.flatten().collect::<Vec<_>>()), lang))
    }
    /// One stretch. The careful search now and then finds nothing in a short one; the simple one still hears the words.
    fn part(&self, audio: &[f32], lang: &str, phrases: &[String]) -> Res<String> {
        let (x, l) = (louder(audio), [lang.to_string()]);
        let t = self.whole(&x, &l, phrases, tinyasr::DEFAULT_BEAM)?.0;
        if t.trim().is_empty() && !self.silent(audio) { Ok(self.whole(&x, &l, phrases, 1)?.0) } else { Ok(t) }
    }
    /// A recording in which the speaker may change between their languages: every stretch goes to the model of its own language.
    /// `ear`: what the live pass has already found out about the languages. `known`: stretches that are written down already.
    pub fn mixed(&self, audio: &[f32], langs: &[String], phrases: &[String], ear: Option<Ear>, known: &[Piece]) -> Res<Outcome> {
        let one = |l: &[String]| self.whole(&louder(audio), l, phrases, tinyasr::DEFAULT_BEAM).map(|(text, lang)| Outcome { text, lang, ..Default::default() });
        if langs.len() < 2 { return one(langs) }
        let mut ear = match ear { Some(e) => e, None => Ear::new(&*self.lid()?, langs) };
        if !ear.able() { return one(langs) }
        ear.hear(&*self.lid()?, audio, true);
        let mut plan = ear.plan(audio);
        if plan.len() > 1 { plan = ear.look_closer(&*self.lid()?, audio, &plan) }
        // All of it in one language, as nearly always: a close call is decided on the whole recording.
        if let [x] = &plan[..] { return if ear.sure(x.lang) { one(&langs[x.lang..=x.lang]) } else { one(langs) } }
        let texts: Vec<Res<String>> = std::thread::scope(|sc| {
            let jobs: Vec<_> = plan.iter().map(|x| match known.iter().find(|k| k.from == x.from && k.to == x.to && k.lang == langs[x.lang]) {
                Some(k) => Err(k.text.clone()),
                None => Ok(sc.spawn(|| {
                    let mut v = audio[x.from..x.to].to_vec();
                    if x.to < audio.len() { v.resize(v.len() + RATE / 2, 0.0) } // the sentence is over here, not cut off
                    self.part(&v, &langs[x.lang], phrases)
                })),
            }).collect();
            jobs.into_iter().map(|j| match j { Err(t) => Ok(t), Ok(j) => j.join().unwrap_or_else(|_| Err("Recognition stopped unexpectedly.".into())) }).collect()
        });
        let mut pieces = vec![];
        for (x, t) in plan.iter().zip(texts) { pieces.push(Piece { from: x.from, to: x.to, lang: langs[x.lang].clone(), text: t? }) }
        Ok(together(&pieces))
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
            if shown.1.is_empty() { langs.clear() } // it was in more than one
            if !o.lang.is_empty() && !shown.1.is_empty() && o.lang != shown.1 { langs.push(o.lang.clone()) }
            for l in langs {
                if let Ok((t, l)) = self.whole(&x, &[l], phrases, 1) { if size(&t) * 2 >= want { return Outcome { text: t, lang: l, parts: vec![], rescue: "second try", ..o } } }
            }
        }
        if !shown.1.is_empty() { o.lang = shown.1 }
        (o.text, o.parts, o.rescue) = (shown.0, vec![], "live words");
        o
    }

    /// Recognise while the user speaks: `partial` gets the words as they come, and almost nothing is left to compute at the end.
    pub fn live(&self, langs: &[String], phrases: &[String], rx: &Receiver<Msg>, partial: impl FnMut(&str)) -> Res<Outcome> {
        std::thread::scope(|sc| self.live_in(sc, langs, phrases, rx, partial))
    }
    fn live_in<'s, 'e: 's>(&'e self, sc: &'s std::thread::Scope<'s, 'e>, langs: &'e [String], phrases: &'e [String], rx: &Receiver<Msg>, mut partial: impl FnMut(&str)) -> Res<Outcome> {
        let bias: Vec<&str> = phrases.iter().map(String::as_str).collect();
        let (mut audio, t0): (Vec<f32>, _) = (vec![], std::time::Instant::now());
        let one = langs.len() < 2;
        let mut lang = if one { Some(langs.first().map_or("en".to_string(), Clone::clone)) } else { None };
        // When to listen for the language (again): a first guess at once, so that words show up right away, then a few more looks.
        let (mut look, mut doubt) = (RATE / 2, false);
        let mut shown = (String::new(), String::new()); // the words on screen, and their language
        // People pause for a moment before they let go of the key. The last pass is made in that pause, and is ready when they do.
        let (mut hush, mut early, mut spent): (Hush, Option<Early>, f32) = (Hush::default(), None, 0.0);
        // Which language is spoken when. Stretches that are over are written down for good; `from`: where the one being spoken began.
        let mut ear = if one { None } else { Some(Ear::new(&*self.lid()?, langs)).filter(Ear::able) };
        let (mut over, mut from): (Vec<Piece>, usize) = (vec![], 0);
        'again: loop {
            let m = match &lang { Some(l) => Some(self.models(l)?), None => None };
            // low_cpu spaces out the preview's re-decodes; the clock lets a fast PC do them more often than a slow one.
            let mut s = match (&m, &lang) {
                (Some(m), Some(l)) => { let mut s = Session::new(m, l, tinyasr::Options { low_cpu: true, clock: Some(Box::new(move || t0.elapsed().as_secs_f64())), ..Default::default() })?; s.set_context_phrases(&bias, BIAS); Some(s) }
                _ => None,
            };
            let mut done: Vec<Word> = vec![];
            let mut fed = from; // how much of `audio` the live pass has heard
            let before = together(&over).text;
            loop {
                // Small bites, so that "stop" is noticed at once even with a backlog.
                let to = audio.len().min(fed + RATE / 2);
                if let Some(s) = &mut s { if to > fed {
                    if let Some(t) = apply(s.push(&audio[fed..to]), &mut done) { if !t.is_empty() { let t = if before.is_empty() { t } else { format!("{before} {t}") }; partial(&t); shown = (t, lang.clone().filter(|_| over.is_empty()).unwrap_or_default()) } }
                    fed = to;
                } } else { fed = audio.len() }
                let (mut stop, mut ending) = (false, false);
                let mut next = if fed == audio.len() { rx.recv().map_or(Some(Msg::Stop), Some) } else { None };
                loop { // take everything that queued up meanwhile
                    match next.take() {
                        Some(Msg::Audio(x)) => { hush.hear(&x); audio.extend(x) }
                        Some(Msg::Ending) => ending = true,
                        Some(Msg::Cancel) => return Ok(Outcome { cancelled: true, audio, lang: lang.unwrap_or_default(), ..Default::default() }),
                        Some(Msg::Stop) => { stop = true; break }
                        None => {}
                    }
                    match rx.try_recv() { Ok(x) => next = Some(x), Err(std::sync::mpsc::TryRecvError::Empty) => break, Err(_) => { stop = true; break } }
                }
                if stop {
                    // Decoding a whole short clip at once is faster than finishing the live pass, and hears it in full context.
                    // It is also the way out when the live pass has fallen behind.
                    let (len, behind) = (audio.len() - from, audio.len() - fed);
                    if let (Some(s), Some(l), false) = (&mut s, &lang, len < RATE * 30 || (behind > RATE && len < RATE * 180)) {
                        apply(s.push(&audio[fed..]), &mut done);
                        apply(s.finish(), &mut done);
                        over.push(Piece { from, to: audio.len(), lang: l.clone(), text: join(&done) });
                        return Ok(self.keep(Outcome { audio, ..together(&over) }, shown, phrases));
                    }
                    if let Some(x) = early.take().filter(|x| hush.voice <= x.len && self.silent(&audio[x.len..])) {
                        if let Ok((Ok(o), _)) = x.found.recv() { return Ok(self.keep(Outcome { audio, ..o }, shown, phrases)) }
                    }
                    let o = self.mixed(&hush.settle(&audio), langs, phrases, ear, &over)?;
                    return Ok(self.keep(Outcome { audio, ..o }, shown, phrases));
                }
                // Only while it is worth it: not for long texts, whose end the live pass finishes, and not when it would keep a slow PC busy.
                if ((ending && ahead()) || (audio.len() - fed < RATE / 5 && hush.ready(audio.len()))) && audio.len() - from < RATE * 30 && early.as_ref().is_none_or(|x| x.len < hush.voice) {
                    if let Some(x) = early.take() { match x.found.try_recv() { Ok((_, took)) => spent += took, Err(_) => spent += 0.3 } }
                    if ending || spent < t0.elapsed().as_secs_f32() * 0.05 {
                        let (tx, found) = std::sync::mpsc::channel();
                        let (x, ear, over) = (hush.settle(&audio), ear.clone(), over.clone());
                        early = Some(Early { len: audio.len(), found });
                        sc.spawn(move || { let t = std::time::Instant::now(); let r = self.mixed(&x, langs, phrases, ear, &over); let _ = tx.send((r, t.elapsed().as_secs_f32())); });
                    }
                }
                if let (Some(ear), Some(l)) = (&mut ear, &lang) {
                    if ear.hear(&*self.lid()?, &audio, false) {
                        let plan = ear.plan(&audio);
                        let now = plan.last().unwrap();
                        let new = &langs[now.lang];
                        if (now.from != from || new != l) && (plan.len() > 1 || ear.sure(now.lang)) {
                            // Another language than thought, or a new one from here on. What came before it is over: write it down.
                            let mut v = vec![];
                            for x in &ear.look_closer(&*self.lid()?, &audio, &plan[..plan.len() - 1]) {
                                let l = &langs[x.lang];
                                v.push(match over.iter().find(|k| k.from == x.from && k.to == x.to && &k.lang == l) {
                                    Some(k) => k.clone(),
                                    None => { let mut a = audio[x.from..x.to].to_vec(); a.resize(a.len() + RATE / 2, 0.0); Piece { from: x.from, to: x.to, lang: l.clone(), text: self.part(&a, l, phrases)? } }
                                });
                            }
                            (over, from, lang) = (v, now.from, Some(new.clone()));
                            continue 'again;
                        }
                    }
                }
                if !one && (ear.is_none() || lang.is_none()) && audio.len() >= look && look <= RATE * 12 {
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
    /// Nobody says anything in there, not even quietly.
    fn silent(&self, x: &[f32]) -> bool { x.len() < RATE / 10 || self.lid().is_ok_and(|m| m.detect(&louder(x), &["en"]).is_none()) }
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

/// Is this the last word of a sentence?
pub fn ends(t: &str) -> bool { t.trim_end_matches(['"', '”', '’', ')', '\n']).ends_with(['.', '?', '!', '।', '…', '。', '？', '！', '؟', '۔']) }
/// Evens out a recording as it goes by: brings faint stretches up to the level of normal speech, without a jump.
struct Leveller { loud: std::collections::VecDeque<f32>, gain: f32 }
impl Leveller {
    fn run(&mut self, x: &mut [f32]) {
        self.loud.extend(x.chunks(RATE / 50).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()));
        while self.loud.len() > 50 * 45 { self.loud.pop_front(); }
        let mut v: Vec<f32> = self.loud.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        let loud = v.get(v.len() * 95 / 100).copied().unwrap_or(0.0);
        let want = if loud < 2e-4 { 1.0 } else { (0.1 / loud.max(0.002)).max(1.0) };
        let (a, n) = (self.gain, (x.len() as f32).max(1.0));
        x.iter_mut().enumerate().for_each(|(i, s)| *s = (*s * (a + (want - a) * (i as f32 / n))).clamp(-1.0, 1.0));
        self.gain = want;
    }
}
impl Engine {
    /// A whole file, however long. `next` hands over its sound piece by piece; `said` gets the next words and how far we are
    /// (seconds), and ends the work by returning false.
    pub fn file(&self, lang: &str, phrases: &[String], mut next: impl FnMut() -> Res<Option<Vec<f32>>>, mut said: impl FnMut(Vec<Word>, f32) -> bool) -> Res<()> {
        let m = self.models(lang)?;
        let bias: Vec<&str> = phrases.iter().map(String::as_str).collect();
        let begin = || -> Res<Transcription> { let mut t = Transcription::new(&m, lang, tinyasr::DEFAULT_BEAM)?; t.set_context_phrases(&bias, BIAS); Ok(t) };
        let mut t = begin()?;
        // The sound since the last word, from sample `base` on. Where languages or voices change quickly, the model now and then
        // passes over a whole sentence. So a stretch with speech but no words is listened to once more, by itself.
        let (mut heard, mut base, mut over): (Vec<f32>, usize, bool) = (vec![], 0, false);
        let again = |x: &[f32], from: f32| -> Res<Vec<Word>> {
            let loud = x.chunks(RATE / 50).filter(|c| c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32 > 0.0004).count();
            if x.len() < RATE || loud < 35 { return Ok(vec![]) }
            let mut t = begin()?;
            t.push(x);
            t.push(&[0.0; RATE / 2]);
            t.finish();
            let end = from + x.len() as f32 / RATE as f32;
            Ok(t.flatten().map(|w| Word { start: (w.start + from).min(end), end: (w.end + from).min(end), ..w }).collect())
        };
        let mut level = Leveller { loud: Default::default(), gain: 1.0 };
        while !over {
            match next()? { Some(mut x) => { level.run(&mut x); heard.extend_from_slice(&x); t.push(&x) } None => { over = true; t.finish() } }
            while let Some(words) = t.next() {
                let mut all = vec![];
                for w in words {
                    let at = |t: f32| ((t.max(0.0) * RATE as f32) as usize).saturating_sub(base).min(heard.len());
                    let (gap, done) = (at(w.start), at(w.end));
                    all.extend(again(&heard[..gap], base as f32 / RATE as f32)?);
                    heard.drain(..done.max(gap));
                    base += done.max(gap);
                    all.push(w);
                }
                if !said(all, t.position()) { return Ok(()) }
            }
            // A long stretch without a word. What is still on its way lies within the last minutes.
            if over || heard.len() > RATE * 1200 {
                let n = if over { heard.len() } else { RATE * 600 };
                let w = again(&heard[..n], base as f32 / RATE as f32)?;
                heard.drain(..n);
                base += n;
                if !said(w, t.position()) { return Ok(()) }
            }
            if !said(vec![], t.position()) { return Ok(()) }
        }
        Ok(())
    }
}

pub fn lang_name(code: &str) -> &str { CATALOG.langs.iter().find(|l| l.code == code).map_or(code, |l| &l.name) }

/// Enough cores to begin the last pass before it is certain that the user has finished.
fn ahead() -> bool { std::thread::available_parallelism().is_ok_and(|n| n.get() >= 6) }
/// The last pass, made before it was asked for: on how much sound.
struct Early { len: usize, found: Receiver<(Res<Outcome>, f32)> }

/// A stretch in one language that is written down.
#[derive(Clone, Debug)]
pub struct Piece { from: usize, to: usize, lang: String, text: String }
/// The stretches as one text.
fn together(v: &[Piece]) -> Outcome {
    let mut o = Outcome::default();
    let mut long: Vec<(&str, usize)> = vec![];
    for (i, x) in v.iter().enumerate() {
        match long.iter_mut().find(|l| l.0 == x.lang) { Some(l) => l.1 += x.to - x.from, None => long.push((&x.lang, x.to - x.from)) }
        let mut t = x.text.trim();
        let open = t.trim_end_matches(['.', '…']);
        // "..." only says that the sound went on, in another language.
        let t2; if i + 1 < v.len() && (t.ends_with("...") || t.ends_with('…')) { t2 = format!("{open}{}", if x.lang == "bn" || x.lang == "hi" { "।" } else { "." }); t = &t2 }
        if t.chars().any(char::is_alphanumeric) { o.parts.push((x.lang.clone(), t.to_string())) }
    }
    o.text = o.parts.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(" ");
    o.lang = long.iter().rev().max_by_key(|l| l.1).map(|l| l.0.to_string()).unwrap_or_default();
    if o.parts.len() < 2 { o.parts.clear() }
    o
}

/// Listens for which of the user's languages is being spoken when: a look at a second and a half, four times a second.
#[derive(Clone)]
pub struct Ear { /** the languages' places in the model */ at: Vec<usize>, codes: Vec<String>, top: f32, seen: Vec<Vec<f32>>, /** phrases heard once more */ again: Vec<((usize, usize), (usize, f32))> }
#[derive(Clone, Copy)]
struct Stretch { from: usize, to: usize, lang: usize }
impl Ear {
    const STEP: usize = RATE / 4;
    const VIEW: usize = RATE * 3 / 2;
    /// What a change of language costs: three clear looks, so that a borrowed word or an odd sound changes nothing.
    const CHANGE: f32 = 9.0;
    fn new(m: &tinyasr::lid::Model, langs: &[String]) -> Ear {
        let base = |l: &str| l.split(['-', '_']).next().unwrap_or(l).to_lowercase();
        let mut at: Vec<usize> = langs.iter().filter_map(|l| m.languages().iter().position(|x| x.eq_ignore_ascii_case(l)).or_else(|| m.languages().iter().position(|x| base(x) == base(l)))).collect();
        // Two spellings of one language sound the same: nothing to tell apart.
        if at.len() != langs.len() || (1..at.len()).any(|i| at[..i].contains(&at[i])) { at.clear() }
        Ear { at, codes: langs.to_vec(), top: 0.0, seen: vec![], again: vec![] }
    }
    fn able(&self) -> bool { self.at.len() > 1 }
    /// Listen to what is new. `all`: nothing more will come. Says whether there was anything to hear.
    fn hear(&mut self, m: &tinyasr::lid::Model, audio: &[f32], all: bool) -> bool {
        let old = self.seen.len();
        let mut new: Vec<(&[f32], f32)> = vec![];
        loop {
            let i = old + new.len();
            let mid = i * Self::STEP + Self::STEP / 2;
            if if all { i * Self::STEP >= audio.len() } else { mid + Self::VIEW / 2 > audio.len() } { break }
            let x = &audio[mid.saturating_sub(Self::VIEW / 2)..(mid + Self::VIEW / 2).min(audio.len())];
            let loud: Vec<f32> = x.chunks(RATE / 50).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
            self.top = loud.iter().fold(self.top * 0.995, |a, b| a.max(*b));
            let voice = loud.iter().filter(|x| **x > self.top * 0.05).count() as f32 / loud.len() as f32;
            new.push((x, if voice < 0.2 || self.top < 2e-4 { 0.0 } else { (voice * 1.5).min(1.0) }));
        }
        let heard = self.listen(m, &new.iter().map(|x| if x.1 > 0.0 { x.0 } else { &[] }).collect::<Vec<_>>());
        for ((_, weight), p) in new.iter().zip(heard) {
            let best = p.iter().fold(f32::MIN, |a, b| a.max(*b));
            self.seen.push(p.iter().map(|x| (x - best).max(-4.0) * weight).collect());
        }
        self.seen.len() > old
    }
    /// How likely each language is in each of these sounds (logarithms). Many short ones go fastest side by side.
    fn listen(&self, m: &tinyasr::lid::Model, v: &[&[f32]]) -> Vec<Vec<f32>> {
        let codes: Vec<&str> = self.codes.iter().map(String::as_str).collect();
        let one = |x: &[f32], alone: bool| {
            if x.is_empty() { return vec![0.0; self.at.len()] }
            let p = m.restrict(&if alone { m.predict_parallel(x, tinyasr::lid::Mode::Fast) } else { m.predict(x, tinyasr::lid::Mode::Fast) }, &codes);
            self.at.iter().map(|i| p[*i].max(1e-6).ln()).collect::<Vec<f32>>()
        };
        if v.iter().filter(|x| !x.is_empty()).count() < 2 { return v.iter().map(|x| one(x, true)).collect() }
        let (next, out) = (std::sync::atomic::AtomicUsize::new(0), Mutex::new(vec![vec![]; v.len()]));
        std::thread::scope(|sc| for _ in 0..v.len().min(threads() * 2) { sc.spawn(|| loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(x) = v.get(i) else { break };
            let p = one(x, false);
            out.lock()[i] = p;
        }); });
        out.into_inner()
    }
    /// Is it clearly this language, over everything that was heard?
    fn sure(&self, l: usize) -> bool {
        let sum = |k: usize| self.seen.iter().map(|x| x[k]).sum::<f32>();
        (0..self.at.len()).all(|k| k == l || sum(l) - sum(k) > 4.0)
    }
    /// A short "how are you?" next to another language is drowned out by it. Where languages do change, every phrase between
    /// two pauses is heard once more, on its own.
    fn look_closer(&mut self, m: &tinyasr::lid::Model, audio: &[f32], plan: &[Stretch]) -> Vec<Stretch> {
        let hop = RATE / 100;
        let quiet: Vec<bool> = audio.chunks(hop).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt() < self.top * 0.06).collect();
        let (mut phrases, mut begin, mut still): (Vec<(usize, usize)>, _, _) = (vec![], None::<usize>, 0);
        for (i, q) in quiet.iter().chain([true; 12].iter()).enumerate() {
            match (q, begin) {
                (false, None) => (begin, still) = (Some(i), 0),
                (false, _) => still = 0,
                (true, Some(b)) => { still += 1; if still >= 12 { phrases.push((b * hop, ((i + 1 - still) * hop).min(audio.len()))); begin = None } }
                _ => {}
            }
        }
        // Only phrases that lie in a stretch, and not one that is all of it.
        let inside = |p: &Stretch| phrases.iter().copied().filter(|x| x.0 + RATE / 20 >= p.from && x.1 <= p.to + RATE / 20).collect::<Vec<_>>();
        let short = |x: &(usize, usize)| (RATE / 2..RATE * 2).contains(&(x.1 - x.0));
        let todo: Vec<(usize, usize)> = plan.iter().map(&inside).filter(|v| v.len() > 1).flatten().filter(|x| short(x) && !self.again.iter().any(|a| a.0 == *x)).collect();
        for (x, p) in todo.iter().zip(self.listen(m, &todo.iter().map(|x| &audio[x.0..x.1]).collect::<Vec<_>>())) {
            let mut p: Vec<(usize, f32)> = p.into_iter().enumerate().collect();
            p.sort_by(|a, b| b.1.total_cmp(&a.1));
            self.again.push((*x, (p[0].0, p[0].1 - p[1].1)));
        }
        let mut out: Vec<Stretch> = vec![];
        for p in plan {
            let inside = inside(p);
            let mut at = p.from;
            for (i, x) in inside.iter().enumerate() {
                let end = inside.get(i + 1).map_or(p.to, |n| (x.1 + n.0) / 2);
                let lang = self.again.iter().find(|a| inside.len() > 1 && a.0 == *x && a.1.1 > 1.5).map_or(p.lang, |a| a.1.0);
                match out.last_mut() { Some(o) if o.lang == lang => o.to = end, _ => out.push(Stretch { from: at, to: end, lang }) }
                at = end;
            }
            if inside.is_empty() { match out.last_mut() { Some(o) if o.lang == p.lang => o.to = p.to, _ => out.push(Stretch { from: p.from, to: p.to, lang: p.lang }) } }
        }
        out
    }
    /// The likeliest course of languages, with the changes put where it is quietest.
    fn plan(&self, audio: &[f32]) -> Vec<Stretch> {
        let n = self.at.len();
        let loud = |a: usize| { let x = &audio[a.min(audio.len())..(a + RATE * 3 / 100).min(audio.len())]; (x.iter().map(|x| x * x).sum::<f32>() / x.len().max(1) as f32).sqrt() };
        let Some(first) = self.seen.first() else { return vec![Stretch { from: 0, to: audio.len(), lang: 0 }] };
        let (mut score, mut back): (Vec<f32>, Vec<Vec<usize>>) = (first.clone(), vec![]);
        for (i, x) in self.seen.iter().enumerate().skip(1) {
            // People change language between sentences more than within them: a quiet moment makes a change cheaper.
            let edge = i * Self::STEP;
            let calm = (0..25).map(|k| loud((edge + k * RATE / 100).saturating_sub(RATE / 8))).fold(f32::MAX, f32::min);
            let cost = Self::CHANGE * (0.35 + 0.65 * (calm / (self.top * 0.2).max(1e-5)).min(1.0));
            let best = (0..n).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap();
            let step: Vec<usize> = (0..n).map(|k| if score[k] >= score[best] - cost { k } else { best }).collect();
            score = (0..n).map(|k| if step[k] == k { score[k] } else { score[best] - cost } + x[k]).collect();
            back.push(step);
        }
        let mut k = (0..n).rev().max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap();
        let mut way = vec![k];
        for b in back.iter().rev() { k = b[k]; way.push(k) }
        way.reverse();
        let mut out = vec![Stretch { from: 0, to: audio.len(), lang: way[0] }];
        for i in 1..way.len() {
            if way[i] == way[i - 1] { continue }
            let low = (i * Self::STEP).saturating_sub(RATE * 35 / 100);
            let cut = (0..70).map(|k| low + k * RATE / 100).filter(|a| a + RATE * 3 / 100 < audio.len()).min_by(|a, b| loud(*a).total_cmp(&loud(*b))).unwrap_or(low) + RATE * 15 / 1000;
            let last = out.last_mut().unwrap();
            if cut <= last.from { last.lang = way[i]; continue }
            last.to = cut;
            out.push(Stretch { from: cut, to: audio.len(), lang: way[i] });
        }
        out
    }
}
/// Notices when the user pauses.
#[derive(Default)]
pub struct Hush { at: usize, top: f32, sum: f32, n: usize, /** the last sample that was clearly voice */ voice: usize }
impl Hush {
    pub fn hear(&mut self, x: &[f32]) {
        for s in x {
            self.sum += s * s; self.n += 1; self.at += 1;
            if self.n == RATE / 50 {
                let l = (self.sum / self.n as f32).sqrt();
                self.top = (self.top * 0.9995).max(l);
                if l > self.top * 0.05 { self.voice = self.at }
                (self.sum, self.n) = (0.0, 0);
            }
        }
    }
    /// The sound with half a second more of the quiet it ends in. Cut off right after the last word, the model hears a sentence
    /// that goes on, and writes "..." or another last word.
    fn settle(&self, x: &[f32]) -> Vec<f32> {
        let mut v = x.to_vec();
        if x.len() >= self.voice + RATE / 20 { let bit = &x[x.len() - RATE / 20..]; for _ in 0..10 { v.extend_from_slice(bit) } }
        v
    }
    /// The last word is over: nothing for a fifth of a second.
    pub fn quiet(&self) -> bool { self.ready(self.at) }
    fn ready(&self, now: usize) -> bool { self.voice > RATE / 2 && self.top > 0.002 && now - self.voice > RATE * 22 / 100 }
}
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
    /// What the last pass writes when the sound is cut soon after the last word, and what silence after it changes.
    #[test] #[ignore] fn cut_ends() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech"));
        let both: Vec<String> = vec!["en".into(), "bn".into()];
        en.warm(&both);
        let (mut n, mut other) = (0, std::collections::BTreeMap::<String, (usize, usize)>::new());
        for f in std::env::var("KONTHO_CLIPS").unwrap().split(';') {
            let Ok(a) = read_wav(f.as_ref()) else { continue };
            let mut h = Hush::default(); h.hear(&a);
            let Some((lang, _)) = en.detect(&a, &both).unwrap() else { continue };
            let l = [lang.clone()];
            let mut all = a[..h.voice].to_vec(); let room: Vec<f32> = (0..RATE).map(|i| (i as f32 * 12.9898).sin() * 43758.547).map(|x| (x.fract() - 0.5) * 0.001).collect();
            all.extend(&room);
            let good = en.transcribe(&all, &l, &[]).unwrap().0; n += 1;
            let bare = |t: &str| t.to_lowercase().chars().filter(|c| !c.is_ascii_punctuation() && *c != '।').collect::<String>();
            for cut in [0.0f32, 0.05, 0.12, 0.23, 0.3] { for (name, pad) in [("nothing", 0.0f32), ("zeros .25", 0.25), ("zeros .5", 0.5), ("zeros 1", 1.0), ("itself .5", -0.5)] {
                let mut x = all[..h.voice + (cut * 16000.0) as usize].to_vec();
                if pad > 0.0 { x.resize(x.len() + (pad * 16000.0) as usize, 0.0) } else if pad < 0.0 { x = h.settle(&x) }
                let g = en.transcribe(&x, &l, &[]).unwrap().0;
                let o = other.entry(format!("{name:>9} after {cut:.2} s")).or_default();
                if g != good { o.0 += 1; if bare(&g) != bare(&good) { o.1 += 1 } }
            } }
        }
        for (k, v) in other { println!("{k}: {} of {n} differ, {} in their words", v.0, v.1); }
    }
    /// How long the user waits after the last word, for a key let go at once and for one let go after a short pause.
    /// KONTHO_CLIPS="a.wav;b.wav" cargo test stop_delay --profile quick -- --ignored --nocapture
    #[test] #[ignore] fn stop_delay() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech"));
        let both: Vec<String> = vec!["en".into(), "bn".into()];
        en.warm(&both);
        for f in std::env::var("KONTHO_CLIPS").unwrap().split(';') {
            let mut a = read_wav(f.as_ref()).unwrap();
            let loud = a.iter().fold(0f32, |a, b| a.max(b.abs())) * 0.05;
            a.truncate(a.iter().rposition(|x| x.abs() > loud).unwrap() + 800);
            let t = std::time::Instant::now(); let lang = en.detect(&a, &both).unwrap().unwrap().0; let look = t.elapsed();
            let t = std::time::Instant::now(); let plain = en.transcribe(&a, &[lang.clone()], &[]).unwrap().0; let whole = t.elapsed();
            print!("{:>10} {:5.1} s {lang}: language {look:.0?}, words {whole:.0?};", f.rsplit('/').next().unwrap(), a.len() as f32 / 16000.0);
            for langs in [vec![lang.clone()], both.clone()] { for tail in [0.12f32, 0.5] {
                let mut x = a.clone(); x.extend((0..(tail * 16000.0) as usize).map(|i| (i as f32 * 12.9898).sin() * 0.0005));
                let mut took = vec![]; let mut same = true; let mut first = 0.0;
                for _ in 0..3 {
                    let (tx, rx) = std::sync::mpsc::channel(); let t0 = std::time::Instant::now(); let x = x.clone(); let n = x.len() / 160;
                    let h = std::thread::spawn(move || { for (i, c) in x.chunks(160).enumerate() { std::thread::sleep(std::time::Duration::from_millis(10 * (i as u64 + 1)).saturating_sub(t0.elapsed())); let _ = tx.send(Msg::Audio(c.to_vec())); if i == n - 12 && tail < 0.3 { let _ = tx.send(Msg::Ending); } } let _ = tx.send(Msg::Stop); std::time::Instant::now() });
                    first = 0.0;
                    let o = en.live(&langs, &[], &rx, |_| if first == 0.0 { first = t0.elapsed().as_secs_f32() }).unwrap();
                    took.push(h.join().unwrap().elapsed().as_millis()); same &= o.text == plain;
                    if !same { print!(" [{}]", o.text) }
                }
                took.sort();
                print!(" {} lang, {tail} s pause: {} ms{};", langs.len(), took[1], if same { "" } else { " (OTHER WORDS)" });
                if tail > 0.3 { print!(" first words {first:.2} s;") }
            } }
            println!();
        }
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
    /// KONTHO_MIXED=folder of x.wav with x.txt (what should be written): people who change language while they speak.
    #[test] #[ignore] fn mixed_languages() {
        let en = Engine::new(std::env::temp_dir().join("kontho-none"), PathBuf::from("speech")); let both: Vec<String> = vec!["en".into(), "bn".into()]; en.warm(&both);
        let mut files: Vec<PathBuf> = std::fs::read_dir(std::env::var("KONTHO_MIXED").unwrap()).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|x| x == "wav")).collect(); files.sort();
        let words = |t: &str| t.split_whitespace().map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation() || c == '।' || c == '…').to_lowercase()).filter(|w| !w.is_empty()).collect::<Vec<_>>();
        let latin = |w: &String| w.chars().any(|c| c.is_ascii_alphabetic());
        let (next, sum) = (std::sync::atomic::AtomicUsize::new(0), Mutex::new(std::collections::BTreeMap::<String, [usize; 8]>::new()));
        std::thread::scope(|sc| for _ in 0..std::env::var("W").map_or(5, |x| x.parse().unwrap()) { sc.spawn(|| loop {
            let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) else { break };
            let a = read_wav(f).unwrap(); let want = words(&std::fs::read_to_string(f.with_extension("txt")).unwrap());
            if std::env::var("ONCE").is_ok() { // the last pass alone, without waiting for the speaker
                let o = en.mixed(&a, &both, &[], None, &[]).unwrap(); let g = words(&o.text); let miss = |l: bool| want.iter().filter(|w| latin(w) == l && !g.contains(w)).count();
                let mut s = sum.lock(); let z = s.entry(f.file_name().unwrap().to_string_lossy().split('-').next().unwrap().into()).or_default();
                z[0] += want.iter().filter(|w| latin(w)).count(); z[1] += miss(true); z[3] += want.iter().filter(|w| !latin(w)).count(); z[4] += miss(false); z[7] += 1;
                if miss(true) + miss(false) > 1 { println!("{}: {}\n      wanted: {}", f.file_name().unwrap().to_string_lossy(), o.text, want.join(" ")) }
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel(); let a2 = a.clone(); let t0 = std::time::Instant::now();
            let h = std::thread::spawn(move || { for (i, c) in a2.chunks(320).enumerate() { std::thread::sleep(std::time::Duration::from_millis(20 * (i as u64 + 1)).saturating_sub(t0.elapsed())); let _ = tx.send(Msg::Audio(c.to_vec())); } let _ = tx.send(Msg::Stop); std::time::Instant::now() });
            let mut shown = String::new();
            let o = en.live(&both, &[], &rx, |t| shown = t.into()).unwrap(); let took = h.join().unwrap().elapsed().as_millis() as usize;
            let got = words(&o.text); let seen = words(&shown); let once = words(&en.transcribe(&a, &both, &[]).unwrap().0);
            let miss = |g: &Vec<String>, l: bool| want.iter().filter(|w| latin(w) == l && !g.contains(w)).count();
            let mut s = sum.lock(); let z = s.entry(f.file_name().unwrap().to_string_lossy().split('-').next().unwrap().into()).or_default();
            z[0] += want.iter().filter(|w| latin(w)).count(); z[1] += miss(&got, true); z[2] += miss(&seen, true); z[3] += want.iter().filter(|w| !latin(w)).count(); z[4] += miss(&got, false); z[5] += miss(&once, true) + miss(&once, false); z[6] = z[6].max(took); z[7] += 1;
            if std::env::var("ALL").is_ok() || miss(&got, true) + miss(&got, false) > 1 { println!("{}: {}\n      shown: {shown}", f.file_name().unwrap().to_string_lossy(), o.text) }
        }); });
        for (k, z) in sum.lock().iter() { println!("{k}: {} clips; of {} English words missing {} (on screen {}); of {} others missing {}; in one go missing {}; slowest end {} ms", z[7], z[0], z[1], z[2], z[3], z[4], z[5], z[6]) }
    }
    #[test] fn changes_of_language_are_found() {
        let ear = |v: &[[f32; 3]]| Ear { at: vec![0, 1, 2], codes: vec![], top: 0.1, again: vec![], seen: v.iter().map(|x| x.to_vec()).collect() };
        let (a, b, c) = ([0.0, -4.0, -4.0], [-4.0, 0.0, -4.0], [-4.0, -4.0, 0.0]);
        let x: Vec<f32> = (0..RATE * 5).map(|i| if i / (RATE / 4) % 6 == 5 { 0.0 } else { (i as f32 * 0.2).sin() * 0.1 }).collect();
        let plan = |v: &[[f32; 3]]| ear(v).plan(&x).iter().map(|s| (s.lang, s.from / (RATE / 2), s.to / (RATE / 2))).collect::<Vec<_>>();
        assert_eq!(plan(&[a; 20]), [(0, 0, 10)]);
        assert_eq!(plan(&[[a; 6], [b; 6], [c; 6]].concat()).iter().map(|x| x.0).collect::<Vec<_>>(), [0, 1, 2]); // any language, not just two
        let mut one = [a; 20]; one[9] = b; assert_eq!(plan(&one), [(0, 0, 10)]); // one odd word changes nothing
        assert_eq!(plan(&[[0.0; 3]; 20]).len(), 1);
        let p = |l: &str, t: &str, n| Piece { from: 0, to: n, lang: l.into(), text: t.into() };
        let o = together(&[p("bn", "তোমার কি খবর...", 9), p("en", "How is it going?", 5), p("bn", "", 1)]);
        assert_eq!((o.text.as_str(), o.lang.as_str(), o.parts.len()), ("তোমার কি খবর। How is it going?", "bn", 2));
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
