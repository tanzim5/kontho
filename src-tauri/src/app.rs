//! Puts the pieces together: the dictation state machine, windows, tray, and the commands the interface calls.
use crate::asr::{self, Engine, Msg, CATALOG};
use crate::store::{e, new_id, Entry, Res, Settings, Store};
use crate::text::{self, Opts, Rule};
use crate::win::{self, Front, Hot, Mode};
use crate::bar::{self, Bar, Look};
use crate::clip::Clips;
use crate::llm::Llm;
use crate::{audio, cal, clip, diar, field, ide, llm, log, media, slides};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder};

pub struct Active { mode: Mode, tx: mpsc::Sender<Msg>, capture: Option<audio::Capture>, quiet: Arc<AtomicBool>, muted: Arc<AtomicBool>, done: Arc<AtomicBool>, shared: Arc<Mutex<Shared>> }
/// What the recogniser thread needs to know once it finishes.
struct Shared { mode: Mode, stopped: Instant }
struct Meeting { id: String, captures: Vec<audio::Capture>, workers: Vec<std::thread::JoinHandle<()>>, txs: Vec<mpsc::Sender<Msg>>, started: i64, over: Arc<AtomicBool>, voices: Arc<Mutex<Vec<Voice>>>, own_title: bool, room: bool }
/// One sentence of a meeting with the fingerprint of its speaker.
struct Voice { segment: i64, print: Vec<f32>, seconds: f32 }
/// A recording that is being written down from a file.
struct Import { name: String, at: f32, of: f32, text: String, stop: Arc<AtomicBool> }
/// Something the voice bar offers: a title for the notes, or an end to them.
struct Offer { what: String, title: String }

pub struct App {
    h: AppHandle, store: Store, engine: Engine, settings: Mutex<Settings>, active: Mutex<Option<Active>>, meeting: Mutex<Option<Meeting>>,
    hot: mpsc::Sender<Hot>, bar: Bar, downloading: AtomicBool, used: Mutex<Instant>, clips_used: Mutex<Instant>,
    llm: Llm, clips: Clips, clip_target: Mutex<isize>, events: Mutex<Vec<cal::Event>>, calendar_errors: Mutex<Vec<String>>, offer: Mutex<Option<Offer>>, import: Mutex<Option<Import>>, focus: Mutex<Option<i64>>, snooze: Mutex<Option<Instant>>,
}
type A<'a> = State<'a, Arc<App>>;

const IN_HISTORY: &str = "Your words are in Kontho under Home.";
/// A fault in one dictation must not take the words or the program with it.
fn guard<T>(f: impl FnOnce() -> Res<T>) -> Res<T> { std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Something went wrong inside Kontho.".into())) }

impl App {
    fn cfg(&self) -> Settings { self.settings.lock().clone() }
    fn bar(&self, v: Value) { self.bar.say(v) }
    fn changed(&self, what: &str) { let _ = self.h.emit("changed", what); }
    fn fail(&self, msg: &str) { log(&format!("told the user: {}", msg.split('“').next().unwrap_or(""))); if self.cfg().sounds { audio::blip("fail"); } self.bar(json!({"state": "error", "text": msg})); }
    fn rules(&self) -> (Vec<Rule>, Vec<Rule>) {
        let f = |v: Vec<Value>, a: &str, b: &str| v.iter().map(|x| Rule { id: x["id"].as_str().unwrap_or("").into(), from: x[a].as_str().unwrap_or("").into(), to: x[b].as_str().unwrap_or("").into() }).filter(|r| !r.from.is_empty()).collect();
        (f(self.store.dictionary().unwrap_or_default(), "phrase", "replacement"), f(self.store.snippets().unwrap_or_default(), "trigger", "body"))
    }
    /// The words recognition should lean towards.
    fn phrases(w: &[Rule]) -> Vec<String> { w.iter().map(|r| if r.to.is_empty() { &r.from } else { &r.to }).filter(|x| x.chars().count() < 60).cloned().collect() }

    fn start(self: &Arc<Self>, mode: Mode) {
        let began = Instant::now();
        let mut slot = self.active.lock();
        if slot.is_some() { return; }
        let s = self.cfg();
        if !self.engine.missing(&s.languages).is_empty() { drop(slot); log("dictation: speech models are missing"); self.show_hub(); return; }
        let front = win::front();
        self.bar.go(front.center);
        // Load what was put away after a long rest. Meanwhile the microphone is already listening.
        *self.used.lock() = Instant::now();
        { let (me, l) = (self.clone(), s.languages.clone()); std::thread::spawn(move || me.engine.warm(&l)); }
        win::ACTIVE.store(if mode == Mode::HandsFree { 2 } else { 1 }, Relaxed);
        self.bar(json!({"state": "listening", "mode": mode_name(mode)}));
        if win::dry().is_some() { println!("[start] {:.1} ms", began.elapsed().as_secs_f64() * 1000.0); }

        let (tx, rx) = mpsc::channel();
        let (tx2, me) = (tx.clone(), self.clone());
        let (mut ear, mut last, mut top) = (bar::Ear::default(), Instant::now(), 0f32);
        let quiet = Arc::new(AtomicBool::new(false));
        let (mut hush, calm) = (asr::Hush::default(), quiet.clone());
        let watched = self.h.get_webview_window("hub").is_some(); // the welcome page shows the voice too
        let cap = audio::capture(audio::Source::Mic(s.mic.clone()), move |x| {
            for c in x.chunks(320) {
                let v = ear.hear(c);
                bar::heard(v);
                top = top.max(v[0]);
            }
            if watched && last.elapsed() >= Duration::from_millis(40) { let _ = me.h.emit_to("hub", "level", top); top = 0.0; last = Instant::now(); }
            hush.hear(&x);
            calm.store(hush.quiet(), Relaxed);
            let _ = tx2.send(Msg::Audio(x));
        });
        let cap = match cap { Ok(c) => c, Err(x) => { win::ACTIVE.store(0, Relaxed); drop(slot); self.fail(&x); return } };

        let (muted, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        if s.sounds { audio::blip("start"); }
        if s.mute_audio {
            let (m, d, wait) = (muted.clone(), done.clone(), if s.sounds { 230 } else { 0 });
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(wait)); // let our own sound finish first
                if !d.load(SeqCst) && audio::set_mute(true) { m.store(true, SeqCst); if d.load(SeqCst) && m.swap(false, SeqCst) { audio::set_mute(false); } }
            });
        }
        let shared = Arc::new(Mutex::new(Shared { mode, stopped: Instant::now() }));
        // While the user speaks there is time to look around: the text at the cursor, the project's files, the language model.
        let around = s.context_aware.then(field::look);
        let (ftx, files) = mpsc::channel();
        if s.tag_files && ide::is_editor(&front.exe) { let f = front.clone(); std::thread::spawn(move || { let _ = ftx.send(ide::names(&f.exe, &f.title)); }); }
        if s.cleanup == "high" || s.auto_polish { let (me, s) = (self.clone(), s.clone()); std::thread::spawn(move || me.llm.warm(&s)); }
        let (me, sh, fr) = (self.clone(), shared.clone(), front.clone());
        std::thread::spawn(move || {
            let (words, snippets) = me.rules();
            let live = s.live_preview;
            let mut shown = String::new(); // the last words that were heard
            let mut r = guard(|| me.engine.live(&s.languages, &App::phrases(&words), &rx, |t| { shown = t.to_string(); if live { me.bar(json!({"state": "partial", "text": t})) } }));
            // If recognition failed while the user is still talking, stop the microphone too.
            if r.is_err() { let a = me.active.lock().take(); if let Some(a) = a { me.wind_down(a); } }
            // Whatever went wrong: words that were heard are typed.
            if let (Err(x), false) = (&r, shown.trim().is_empty()) { log(&format!("dictation: {x} The words that were shown are used.")); r = Ok(asr::Outcome { text: shown, lang: s.languages.first().cloned().unwrap_or_default(), rescue: "live words", ..Default::default() }); }
            let res = r.and_then(|o| if o.cancelled { Ok(false) } else { guard(|| me.finish(o, &s, &words, &snippets, &sh, &fr, around, files)).map(|_| true) });
            match res { Ok(true) => {} Ok(false) => me.bar(json!({"state": "idle"})), Err(x) => me.fail(&x) }
        });
        log(&format!("dictation: started ({})", mode_name(mode)));
        *slot = Some(Active { mode, tx, capture: Some(cap), quiet, muted, done, shared });
    }

    fn wind_down(&self, mut a: Active) {
        win::ACTIVE.store(0, Relaxed);
        a.capture = None; // joins the audio thread: every sample is queued before Stop
        a.done.store(true, SeqCst);
        if a.muted.swap(false, SeqCst) { audio::set_mute(false); }
    }
    fn stop(&self, cancel: bool) {
        let Some(mut a) = self.active.lock().take() else { return };
        let let_go = Instant::now();
        // People let go on the last syllable. Who has already stopped speaking does not wait for it.
        if !cancel {
            let _ = a.tx.send(Msg::Ending);
            while !a.quiet.load(Relaxed) && let_go.elapsed() < Duration::from_millis(120) { std::thread::sleep(Duration::from_millis(5)); }
        }
        a.capture = None;
        a.shared.lock().stopped = let_go;
        let _ = a.tx.send(if cancel { Msg::Cancel } else { Msg::Stop });
        self.bar(json!({"state": if cancel { "idle" } else { "thinking" }}));
        self.wind_down(a);
        if !cancel && self.cfg().sounds { audio::blip("stop"); }
    }
    fn switch(&self, mode: Mode) {
        log(&format!("dictation: now {}", mode_name(mode)));
        if let Some(a) = &mut *self.active.lock() {
            a.mode = mode;
            a.shared.lock().mode = mode;
            win::ACTIVE.store(if mode == Mode::HandsFree { 2 } else { 1 }, Relaxed);
            self.bar(json!({"state": "listening", "mode": mode_name(mode)}));
        }
    }

    fn format(&self, raw: &str, lang: &str, parts: &[(String, String)], front: &Front, s: &Settings, words: &[Rule], snippets: &[Rule]) -> text::Out {
        let style = s.styles.get(&win::category(front, &s.app_categories)).cloned().unwrap_or_default();
        let (mut input, mut parts) = (raw.to_string(), parts);
        if (s.cleanup == "high" || s.auto_polish) && self.llm.ready(s) && raw.split_whitespace().count() > 2 {
            let r = if s.auto_polish { llm::polish(&self.llm, s, raw) } else { llm::cleanup(&self.llm, s, raw) };
            if let Ok(t) = r { input = t; parts = &[] } // the plain transcript is always better than nothing
        }
        text::process(&input, &Opts { lang, cleanup: &s.cleanup, style: &style, press_enter: s.press_enter, words, snippets, parts })
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(self: &Arc<Self>, o: asr::Outcome, s: &Settings, words: &[Rule], snippets: &[Rule], sh: &Mutex<Shared>, front: &Front, around: Option<mpsc::Receiver<Option<field::Around>>>, files: mpsc::Receiver<Vec<String>>) -> Res<()> {
        let (mode, stopped) = { let g = sh.lock(); (g.mode, g.stopped) };
        let peak = o.audio.iter().fold(0f32, |a, b| a.max(b.abs()));
        log(&format!("dictation: {:.1} s of sound, loudest {peak:.3}, {} words ({}){}", o.audio.len() as f32 / asr::RATE as f32, crate::store::count_words(&o.text), o.lang, if o.rescue.is_empty() { String::new() } else { format!(", from the {}", o.rescue) }));
        if o.text.trim().is_empty() {
            log("dictation: nothing to type");
            return Err(if peak < 0.003 { "The microphone is silent. Is it muted?" } else { "I didn’t catch anything." }.into());
        }
        if mode == Mode::Command { return self.command(&o, s, front, stopped); }
        let mut r = guard(|| Ok(self.format(&o.text, &o.lang, &o.parts, front, s, words, snippets))).unwrap_or_else(|x| { log(&format!("dictation: {x} The plain words are used.")); text::Out { text: o.text.clone(), ..Default::default() } });
        if let Ok(f) = files.recv_timeout(Duration::from_millis(200)) { r.text = ide::tag(&r.text, &f); }
        let around = around.and_then(|a| a.recv_timeout(Duration::from_millis(60)).ok().flatten());
        if let Some(a) = around.as_ref().filter(|_| s.after != "copy") { if !r.text.is_empty() { r.text = text::fit(&r.text, &a.before, &a.after, o.lang == "en"); } }
        if s.sign_emails && !s.email_signature.trim().is_empty() && !r.enter && crate::store::count_words(&r.text) >= 12 && win::category(front, &s.app_categories) == "email" && around.is_none_or(|a| a.before.trim().is_empty()) { r.text = format!("{}\n\n{}", r.text.trim_end(), s.email_signature.trim()); }
        let (used_words, used_snippets) = (std::mem::take(&mut r.used_words), std::mem::take(&mut r.used_snippets));
        let count = || { for w in &used_words { self.store.bump("dictionary", w); } for w in &used_snippets { self.store.bump("snippets", w); } }; // on the disk, so after typing
        let (mut took, mut typed) = (stopped.elapsed(), true);
        if !r.text.is_empty() {
            if s.after == "copy" {
                let done = win::copy(&r.text);
                took = stopped.elapsed();
                self.bar(match done { Ok(_) => json!({"state": "done", "text": format!("Copied. Press {} where you want it.", win::PASTE)}), Err(x) => json!({"state": "error", "text": format!("{x} {IN_HISTORY}")}) });
                count();
                return self.record(&o, r.text, r.fixes, "dictation", s, front, took);
            }
            let gap = if s.trailing_space && !r.enter && !r.text.ends_with(char::is_whitespace) { " " } else { "" };
            if win::dry().is_none() && win::out_of_reach(win::front().hwnd) {
                log("dictation: the app in front does not accept keys from Kontho");
                self.bar(if win::copy(&r.text).is_ok() { json!({"state": "done", "text": win::OUT_OF_REACH}) } else { json!({"state": "error", "text": IN_HISTORY}) });
            } else {
                typed = self.type_it(&format!("{}{gap}", r.text), &r.text, || took = stopped.elapsed());
                if typed && s.after == "both" { let _ = win::copy(&r.text); }
            }
        } else { self.bar(json!({"state": "done"})); }
        if !typed {}
        else if r.enter { win::press_enter(); }
        else if s.auto_learn && s.learn_everywhere && s.context_aware && !r.text.is_empty() { self.learn_from_edits(r.text.clone()); }
        count();
        self.record(&o, r.text, r.fixes, "dictation", s, front, took)
    }
    /// Types the words. If that fails they are not lost: they are on the clipboard, and the caller puts them into the history in any case.
    fn type_it(&self, t: &str, plain: &str, typed: impl FnOnce()) -> bool {
        let Err(x) = win::paste(t, || { typed(); self.bar(json!({"state": "done"})) }) else { log("dictation: typed"); return true };
        log(&format!("dictation: could not type: {x}"));
        self.fail(&if win::copy(plain).is_ok() { format!("Kontho couldn’t type here. Your words are copied: press {}.", win::PASTE) } else { format!("Kontho couldn’t type here. {IN_HISTORY}") });
        false
    }
    fn record(&self, o: &asr::Outcome, text: String, fixes: i64, kind: &str, s: &Settings, front: &Front, took: Duration) -> Res<()> {
        let id = new_id();
        let keep = s.retention != "never";
        let has_audio = keep && s.save_audio && asr::write_wav(&self.store.audio_path(&id)?, &o.audio).is_ok();
        self.store.add_history(&id, &Entry {
            raw: o.text.clone(), text, lang: o.lang.clone(), app: front.exe.clone(), title: String::new(), kind: kind.into(),
            duration: o.audio.len() as f64 / asr::RATE as f64, latency_ms: took.as_millis() as i64, fixes, has_audio,
        }, keep)?;
        self.changed("history");
        Ok(())
    }
    /// The user fixes a name in the app they dictated into: remember it.
    fn learn_from_edits(self: &Arc<Self>, typed: String) {
        let me = self.clone();
        field::learn_from(typed.clone(), move |before, after| {
            let (old, new) = text::difference(&before, &after);
            if !typed.contains(&old) { return } // an edit somewhere else in the document
            let learned: Vec<String> = text::learn(&old, &new).into_iter().filter(|(a, b)| me.store.save_word(None, a, Some(b), "learned").is_ok()).map(|x| x.1).collect();
            if !learned.is_empty() { me.changed("dictionary"); if me.active.lock().is_none() { me.bar(json!({"state": "done", "text": format!("Learned “{}”", learned.join("”, “"))})); } }
        });
    }
    /// Command mode: what was said is an instruction about the selected text.
    fn command(&self, o: &asr::Outcome, s: &Settings, front: &Front, stopped: Instant) -> Res<()> {
        let sel = win::selection();
        let new = match text::simple_command(&o.text, &sel).filter(|_| !sel.trim().is_empty()) { Some(t) => t, None => llm::command(&self.llm, s, &o.text, sel.trim())? };
        let mut took = stopped.elapsed();
        self.type_it(&new, &new, || took = stopped.elapsed());
        self.record(o, new, 0, "command", s, front, took)
    }
    /// One of the user's own rewrites, on the selected text.
    fn rewrite_selection(&self, id: &str) -> Res<()> {
        let s = self.cfg();
        let Some(r) = s.rewrites.iter().find(|r| r.id == id) else { return Ok(()) };
        self.bar.go(win::front().center);
        if !self.llm.ready(&s) { return Err(llm::NEEDED.into()); }
        self.bar(json!({"state": "thinking"}));
        let sel = win::selection();
        if sel.trim().is_empty() { return Err(format!("Select some text first, then use “{}”.", r.name)); }
        win::paste(&llm::command(&self.llm, &s, &r.prompt, sel.trim())?, || {})?;
        self.bar(json!({"state": "done"}));
        Ok(())
    }
    fn polish_selection(&self) -> Res<()> {
        self.bar.go(win::front().center);
        let s = self.cfg();
        self.bar(json!({"state": "thinking"}));
        let sel = win::selection();
        if sel.trim().is_empty() { return Err("Select some text first, then polish it.".into()); }
        let (t, rules) = self.polish(&s, &sel)?;
        win::paste(&t, || {})?;
        self.bar(if rules { json!({"state": "done", "text": "Tidied up. For real rewrites, add the AI writer in Settings."}) } else { json!({"state": "done"}) });
        Ok(())
    }
    /// Returns the text and whether only the built-in rules were used.
    fn polish(&self, s: &Settings, t: &str) -> Res<(String, bool)> {
        if self.llm.ready(s) { return Ok((llm::polish(&self.llm, s, t)?, false)); }
        Ok((text::process(t, &Opts { lang: "en", cleanup: "medium", ..Default::default() }).text, true))
    }

    fn action(self: &Arc<Self>, a: &str) {
        log(&format!("shortcut: {a}"));
        let r = match a {
            "pasteLast" => self.store.last_text().and_then(|t| win::paste(&t.ok_or("Nothing dictated yet.")?, || {})),
            "copyLast" => self.store.last_text().and_then(|t| win::copy(&t.ok_or("Nothing dictated yet.")?)).map(|_| self.bar(json!({"state": "done", "text": "Copied"}))),
            "polish" => self.polish_selection(),
            "scratchpad" => { self.open_notepad(); Ok(()) }
            "clipboard" => { self.open_clips(); Ok(()) }
            "meeting" => { let on = self.meeting.lock().is_some(); if on { self.meeting_stop().map(|_| ()) } else { self.meeting_start(None, None, false).map(|_| ()) } }
            "offerYes" => { let o = self.offer.lock().take(); match o { Some(o) if o.what == "start" => self.meeting_start(Some(o.title).filter(|t| !t.is_empty()), None, false).map(|_| ()), Some(_) => self.meeting_stop().map(|_| ()), None => Ok(()) } }
            "offerNo" => { *self.offer.lock() = None; Ok(()) }
            "open" => { self.show_hub(); Ok(()) }
            // The bar was put away for an hour, or dragged to another place.
            "snooze" => { *self.snooze.lock() = Some(Instant::now() + SNOOZE); self.apply(&self.cfg()); self.bar(json!({"state": "done", "text": "Hidden for an hour. It still shows while you speak."})); self.changed("settings"); Ok(()) }
            x if x.starts_with("place:") => { let mut s = self.cfg(); s.bar_place = x[6..].into(); self.store.save_settings(&s).map(|_| { *self.settings.lock() = s.clone(); self.apply(&s); self.changed("settings"); }) }
            x if x.starts_with("rewrite:") => self.rewrite_selection(&x[8..]),
            _ => Ok(()),
        };
        if let Err(x) = r { self.fail(&x) }
    }

    // ---- meetings: the microphone is "You", whatever the speakers play is "Others"
    /// `room`: everybody sits around this microphone, so there is no computer sound to record.
    fn meeting_start(self: &Arc<Self>, title: Option<String>, lang: Option<String>, room: bool) -> Res<String> {
        let mut slot = self.meeting.lock();
        if slot.is_some() { return Err("A meeting is already being recorded.".into()); }
        let s = self.cfg();
        let lang = lang.filter(|l| !l.is_empty()).or(s.languages.first().cloned()).unwrap_or("en".into());
        self.engine.models(&lang)?;
        let phrases = App::phrases(&self.rules().0);
        let title = title.filter(|t| !t.trim().is_empty());
        let own_title = title.is_some();
        let id = self.store.new_meeting(&title.unwrap_or_else(|| chrono::Local::now().format("Meeting, %e %b %H:%M").to_string()))?;
        let (over, voices) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
        let mut m = Meeting { id: id.clone(), captures: vec![], workers: vec![], txs: vec![], started: crate::store::now(), over: over.clone(), voices: voices.clone(), own_title, room };
        let mut errs = vec![];
        let mic = audio::Source::Mic(s.mic.clone());
        for (who, src) in if room { vec![("", mic)] } else { vec![("You", mic), ("", audio::Source::System)] } {
            let (tx, rx) = mpsc::channel();
            let tx2 = tx.clone();
            match audio::capture(src, move |x| { let _ = tx2.send(Msg::Audio(x)); }) {
                Ok(c) => {
                    m.captures.push(c);
                    m.txs.push(tx);
                    let (me, id, lang, phrases, voices, tell) = (self.clone(), id.clone(), lang.clone(), phrases.clone(), voices.clone(), s.tell_speakers && who.is_empty());
                    m.workers.push(std::thread::spawn(move || {
                        let model = if tell && me.speaker_file().is_file() { diar::Voices::load(&me.speaker_file()).map_err(|x| eprintln!("{x}")).ok() } else { None };
                        let mut live = diar::Live::default();
                        let r = me.engine.stream(&lang, &phrases, &rx, |a, b, t, sound| {
                            let print = model.as_ref().and_then(|v| v.print(sound).ok().flatten());
                            let who = match &print { Some(p) => format!("Speaker {}", live.put(p) + 1), None if who.is_empty() => if room { "Room".into() } else { "Others".into() }, None => who.to_string() };
                            let Ok(segment) = me.store.add_segment(&id, &who, a, b, &t) else { return };
                            if let Some(print) = print { voices.lock().push(Voice { segment, print, seconds: b - a }) }
                            let _ = me.h.emit("segment", json!({"meeting": id, "speaker": who, "start": a, "end": b, "text": t}));
                        });
                        if let Err(x) = r { eprintln!("meeting: {x}"); }
                    }));
                }
                Err(x) => errs.push(x),
            }
        }
        if m.captures.is_empty() { let _ = self.store.delete("meetings", &id); return Err(errs.join(" ")); }
        if s.slides { let (me, id, dir, t0) = (self.clone(), id.clone(), self.store.slides_dir(&id)?, Instant::now()); std::thread::spawn(move || me.watch_slides(&id, &dir, &over, t0)); }
        *slot = Some(m);
        drop(slot);
        self.changed("meetings");
        self.bar(json!({"state": "meeting", "on": true}));
        Ok(id)
    }
    fn watch_slides(&self, id: &str, dir: &std::path::Path, over: &AtomicBool, t0: Instant) {
        let (mut pick, mut n) = (slides::Picker::default(), 0);
        while !over.load(SeqCst) && n < 400 {
            // Kontho's own window is not a slide; a dry run must not photograph the user's screen.
            let front = win::front();
            if win::dry().is_none() && front.exe != win::OWN {
                if let Some(p) = win::picture(front.hwnd) { if pick.keep(&p) {
                    let _ = std::fs::create_dir_all(dir);
                    if slides::save(&p, &dir.join(format!("{:07}.jpg", t0.elapsed().as_secs()))).is_ok() { n += 1; let _ = self.h.emit("changed", format!("slides:{id}")); }
                } }
            }
            for _ in 0..10 { if over.load(SeqCst) { break } std::thread::sleep(Duration::from_millis(200)); }
        }
    }
    fn speaker_file(&self) -> std::path::PathBuf { self.store.dir.join("models").join(diar::FILE.0) }
    fn meeting_stop(self: &Arc<Self>) -> Res<String> {
        let mut m = self.meeting.lock().take().ok_or("No meeting is being recorded.")?;
        m.over.store(true, SeqCst);
        m.captures.clear();
        for t in &m.txs { let _ = t.send(Msg::Stop); }
        for w in m.workers { let _ = w.join(); }
        // Now that every voice is known, sort out who was who.
        let v = std::mem::take(&mut *m.voices.lock());
        if !v.is_empty() {
            let g = diar::group(&v.iter().map(|x| (x.print.clone(), x.seconds)).collect::<Vec<_>>(), None);
            let alone = g.iter().all(|x| *x == 0);
            for (x, n) in v.iter().zip(g) { self.store.set_speaker(x.segment, &if alone && !m.room { "Others".to_string() } else { format!("Speaker {}", n + 1) })?; }
        }
        self.store.end_meeting(&m.id)?;
        self.bar(json!({"state": "meeting", "on": false}));
        self.changed("meetings");
        let s = self.cfg();
        if s.auto_summary && self.llm.ready(&s) { let (me, id, titled) = (self.clone(), m.id.clone(), m.own_title); std::thread::spawn(move || { if let Err(x) = me.summarise(&id, !titled) { eprintln!("summary: {x}") } }); }
        Ok(m.id)
    }
    // ---- a recording that exists already: a video or sound file
    fn importing(&self) -> Value { self.import.lock().as_ref().map_or(Value::Null, |i| json!({"name": i.name, "at": i.at, "of": i.of, "text": i.text})) }
    /// Starts to write down a file and returns at once. What comes of it is told by the event "import".
    fn import_start(self: &Arc<Self>, path: String, lang: String, people: Option<usize>) -> Res<()> {
        let mut slot = self.import.lock();
        if slot.is_some() { return Err("Another recording is still being written down.".into()); }
        self.engine.models(&lang)?;
        let p = std::path::PathBuf::from(path);
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        *slot = Some(Import { name, at: 0.0, of: 0.0, text: String::new(), stop: stop.clone() });
        drop(slot);
        let me = self.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = guard(|| me.import_file(&p, &lang, people, &stop));
            *me.import.lock() = None;
            log(&format!("file: {} after {} s", match &r { Ok(Some(_)) => "written down", Ok(None) => "stopped by the user", Err(x) => x }, t.elapsed().as_secs()));
            let _ = me.h.emit("import", match &r { Ok(id) => json!({"id": id, "over": true}), Err(x) => json!({"error": x, "over": true}) });
            me.changed("meetings");
            let s = me.cfg();
            if let Ok(Some(id)) = r { if s.auto_summary && me.llm.ready(&s) { if let Err(x) = me.summarise(&id, false) { eprintln!("summary: {x}") } } }
        });
        Ok(())
    }
    fn import_file(&self, p: &std::path::Path, lang: &str, people: Option<usize>, stop: &AtomicBool) -> Res<Option<String>> {
        let mut sound = media::Sound::open(p)?;
        let of = sound.seconds;
        let phrases = App::phrases(&self.rules().0);
        let voices = if self.speaker_file().is_file() { Some(diar::Voices::short(&self.speaker_file())?) } else { None };
        let (mut words, looks): (Vec<tinyasr::Word>, Mutex<Vec<(diar::Look, f32)>>) = (vec![], Mutex::default());
        // Getting to know the voices takes as long as the words do: a few threads do it meanwhile.
        let (tx, rx) = mpsc::sync_channel::<(f32, Vec<f32>)>(64);
        let rx = Mutex::new(rx);
        let helpers = std::thread::available_parallelism().map_or(1, |n| (n.get() / 4).clamp(1, 4));
        std::thread::scope(|s| -> Res<()> {
            if let Some(v) = &voices { for _ in 0..helpers { s.spawn(|| loop {
                let Ok((at, x)) = rx.lock().recv() else { break };
                if stop.load(Relaxed) { continue }
                let loud: Vec<f32> = x.chunks(320).map(|c| (c.iter().map(|a| a * a).sum::<f32>() / c.len() as f32).sqrt()).collect();
                let level = loud.iter().copied().fold(0.0, f32::max);
                if level < 3e-4 { continue } // nobody
                // How much of it is speech is known once the whole recording is: until then, keep how loud it mostly is.
                let mut l = loud; l.sort_by(f32::total_cmp);
                if let Ok(Some(print)) = v.print(&x) { looks.lock().push((diar::Look { at, speech: l[l.len() * 4 / 10], print }, level)); }
            }); } }
            let (mut told, mut keep, mut base) = (Instant::now(), vec![], 0usize);
            let next = || {
                let x = sound.next()?;
                if voices.is_some() { if let Some(x) = &x {
                    keep.extend_from_slice(x);
                    while keep.len() >= diar::WINDOW { let _ = tx.send((base as f32 / asr::RATE as f32, keep[..diar::WINDOW].to_vec())); keep.drain(..diar::STEP); base += diar::STEP; }
                } }
                Ok(x)
            };
            let r = self.engine.file(lang, &phrases, next, |w, at| {
                if let Some(i) = self.import.lock().as_mut() { i.at = at; i.of = of.max(at); if !w.is_empty() { i.text = asr::join(&w) } }
                words.extend(w);
                if told.elapsed() > Duration::from_millis(200) { told = Instant::now(); let _ = self.h.emit("import", self.importing()); }
                !stop.load(Relaxed)
            });
            drop(tx);
            r
        })?;
        if stop.load(Relaxed) { return Ok(None) }
        if words.is_empty() { return Err("Nobody was heard speaking in this file.".into()); }
        // Who is who
        let mut looks = looks.into_inner();
        looks.sort_by(|a, b| a.0.at.total_cmp(&b.0.at));
        let mut level: Vec<f32> = looks.iter().map(|l| l.1).collect();
        level.sort_by(f32::total_cmp);
        let quiet = level.get(level.len() / 2).copied().unwrap_or(0.0) * 0.06;
        let looks: Vec<diar::Look> = looks.into_iter().map(|(mut l, _)| { l.speech = if l.speech > quiet { 1.0 } else { 0.3 }; l }).collect();
        let joint: Vec<bool> = (0..words.len()).map(|i| i == 0 || asr::ends(&words[i - 1].text) || words[i].start - words[i - 1].end > 0.25).collect();
        let who = diar::speakers(&words.iter().map(|w| (w.start, w.end)).collect::<Vec<_>>(), &joint, &looks, &diar::turns(&looks, people));
        // What one person says in a row becomes a paragraph.
        let mut out: Vec<(String, f32, f32, String)> = vec![];
        let mut from = 0;
        for i in 1..=words.len() {
            let (a, w) = (&words[from], &words[i - 1]);
            if i < words.len() && who[i] == who[from] && !(joint[i] && (words[i].start - w.end > 2.5 || asr::ends(&w.text) && w.end - a.start > 30.0)) { continue }
            let text = asr::join(&words[from..i]).split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() { out.push((if looks.is_empty() { "Speaker".into() } else { format!("Speaker {}", who[from] + 1) }, a.start, w.end, text)); }
            from = i;
        }
        // A recording is saved when it ends.
        let ended = std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or_else(crate::store::now, |d| d.as_millis() as i64);
        let long = of.max(words[words.len() - 1].end);
        let title = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.store.add_meeting(&title, ended - (long * 1000.0) as i64, ended, &out).map(Some)
    }
    fn summarise(&self, id: &str, name_it: bool) -> Res<String> {
        let read = || -> Res<(Value, String, String)> { let m = self.store.meeting(id)?; let f = |k: &str| m[k].as_str().unwrap_or("").to_string(); let (t, n) = (f("title"), f("notes")); Ok((m, t, n)) };
        let (m, _, notes) = read()?;
        let t: Vec<String> = m["segments"].as_array().into_iter().flatten().map(|s| format!("{}: {}", s["speaker"].as_str().unwrap_or(""), s["text"].as_str().unwrap_or(""))).collect();
        if t.is_empty() { return Err("There is no transcript to summarise.".into()); }
        let s = self.cfg();
        let sum = llm::summary(&self.llm, &s, &t, &notes, |i, n| { let _ = self.h.emit("summary", json!({"meeting": id, "step": i, "of": n})); })?;
        let new = if name_it { llm::title(&self.llm, &s, &sum).ok() } else { None };
        let (_, title, notes) = read()?; // the user may have gone on writing meanwhile
        let title = new.unwrap_or(title);
        self.store.save_meeting(id, &title, &notes, &sum)?;
        let _ = self.h.emit("summary", json!({"meeting": id, "text": sum, "title": title}));
        self.changed("meetings");
        Ok(sum)
    }

    // ---- things that happen by themselves: calendar, calls, focus mode
    fn ask(&self, what: &str, title: &str, text: String, yes: &str) {
        if self.active.lock().is_some() { return }
        *self.offer.lock() = Some(Offer { what: what.into(), title: title.into() });
        self.bar(json!({"state": "ask", "text": text, "yes": yes}));
    }
    fn read_calendars(&self) {
        let (list, now) = (self.cfg().calendars, chrono::Utc::now());
        let (mut ev, mut errs) = (vec![], vec![]);
        let dir = self.store.dir.join("calendars");
        for src in &list {
            use sha2::Digest;
            let copy = dir.join(sha2::Sha256::digest(src).iter().take(8).map(|b| format!("{b:02x}")).collect::<String>() + ".ics");
            let t = match cal::fetch(src) { Ok(t) => { let _ = std::fs::create_dir_all(&dir); let _ = std::fs::write(&copy, &t); Some(t) } Err(x) => { errs.push(x); std::fs::read_to_string(&copy).ok() } }; // offline: the last known version
            if let Some(t) = t { ev.extend(cal::events(&t, now - chrono::Duration::hours(1), now + chrono::Duration::days(7))) }
        }
        ev.sort_by_key(|x| x.start);
        ev.truncate(60);
        *self.events.lock() = ev;
        *self.calendar_errors.lock() = errs;
        self.changed("calendar");
    }
    fn focus_check(&self) {
        let until = match *self.focus.lock() { Some(u) => u, None => return };
        if until > 0 && crate::store::now() > until { *self.focus.lock() = None; self.changed("focus"); self.bar(json!({"state": "done", "text": "Focus time is over. Well done."})); return }
        let (s, f) = (self.cfg(), win::front());
        let title = f.title.to_lowercase();
        let hit = s.focus_apps.iter().any(|a| a.eq_ignore_ascii_case(&f.exe)) || (win::BROWSERS.contains(&f.exe.as_str()) && s.focus_sites.iter().any(|w| !w.trim().is_empty() && title.contains(&w.trim().to_lowercase())));
        if hit { win::minimise(f.hwnd); if self.active.lock().is_none() { self.bar(json!({"state": "done", "text": "Focus mode is on. You blocked this one."})); } }
    }
    fn background(self: Arc<Self>) {
        let (mut tick, mut told, mut in_call, mut seen, mut clash) = (0u64, std::collections::HashSet::new(), None::<String>, 0, false);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
            self.focus_check();
            let back = { let mut z = self.snooze.lock(); let over = z.is_some_and(|t| t <= Instant::now()); if over { *z = None } over };
            if back { self.apply(&self.cfg()); self.changed("settings"); }
            if tick % 20 == 0 { self.llm.rest(); self.tidy(); }
            if tick % 30 == 10 && !clash && self.active.lock().is_none() { if let Some(r) = win::rival() {
                clash = true;
                self.fail(&format!("{r} is running too and uses the same shortcuts. Quit one of the two, or both will type."));
            } }
            if tick % 900 == 3 && !self.cfg().calendars.is_empty() { self.read_calendars(); }
            if tick % 1800 == 0 { let s = self.cfg(); if self.store.apply_retention(&s.retention).unwrap_or(0) > 0 { self.changed("history") } let _ = self.clips.prune(&s); }
            if tick % 4 != 0 { continue }
            let s = self.cfg();
            if !s.call_prompt { continue }
            let recording = self.meeting.lock().is_some();
            let now = crate::store::now();
            let due = self.events.lock().iter().find(|e| now >= e.start - 45_000 && now < e.start + 120_000 && !told.contains(&e.id)).cloned();
            if let Some(ev) = due { told.insert(ev.id.clone()); if !recording { self.ask("start", &ev.title, format!("“{}” is starting. Take notes?", ev.title), "Take notes"); } continue }
            // A call has begun when a calling app keeps the microphone open.
            let app = calling_app();
            match (&in_call, app) {
                (None, Some(a)) => { seen += 1; if seen >= 2 { seen = 0; in_call = Some(a.clone()); if !recording { let title = self.events.lock().iter().find(|e| now >= e.start - 600_000 && now < e.end).map(|e| e.title.clone()).unwrap_or_default(); self.ask("start", &title, format!("You’re on a call in {a}. Take notes?"), "Take notes"); } } }
                (Some(a), None) => { seen += 1; if seen >= 2 { seen = 0; let a = a.clone(); in_call = None; if recording { self.ask("stop", "", format!("Your call in {a} has ended. Stop taking notes?"), "Stop"); } } }
                _ => seen = 0,
            }
        }
    }

    // ---- clipboard history
    fn on_copy(&self) {
        let s = self.cfg();
        if !s.clip_on { return }
        let app = win::front().exe;
        if s.clip_ignore.iter().any(|x| x.eq_ignore_ascii_case(&app)) { return }
        if let Some(c) = clip::read(s.clip_images) { match self.clips.add(&c, &app) { Ok(Some(id)) => { if id % 40 == 0 { let _ = self.clips.prune(&s); } self.changed("clips") } Ok(None) => {} Err(x) => eprintln!("clipboard history: {x}") } }
    }
    fn open_clips(self: &Arc<Self>) {
        let target = win::front().hwnd;
        *self.clips_used.lock() = Instant::now();
        let show = |w: &tauri::WebviewWindow| { self.place_clips(w); let _ = self.h.emit_to("clips", "open", ()); if win::dry().is_none() { let _ = w.show(); let _ = w.set_focus(); } };
        if let Some(w) = self.h.get_webview_window("clips") {
            if w.is_visible().unwrap_or(false) { let _ = w.hide(); return }
            *self.clip_target.lock() = target;
            return show(&w);
        }
        *self.clip_target.lock() = target;
        let me = self.clone();
        let made = frame(WebviewWindowBuilder::new(&self.h, "clips", WebviewUrl::App("clips.html".into()))).title("Kontho clipboard").inner_size(CLIPS.0, CLIPS.1).always_on_top(true).skip_taskbar(true).resizable(false).focused(false).visible(false)
            .on_page_load(move |w, p| if p.event() == tauri::webview::PageLoadEvent::Finished { me.place_clips(&w); if win::dry().is_none() { let _ = w.show(); let _ = w.set_focus(); } }).build();
        match made {
            Ok(w) => { win::bare(&w); let (w2, me) = (w.clone(), self.clone()); w.on_window_event(move |ev| match ev {
                tauri::WindowEvent::Focused(false) => { *me.clips_used.lock() = Instant::now(); let _ = w2.hide(); }
                tauri::WindowEvent::CloseRequested { api, .. } => { api.prevent_close(); let _ = w2.hide(); }
                _ => {}
            }); }
            Err(x) => self.fail(&format!("The clipboard window could not be opened: {x}")),
        }
    }
    /// After a while without use, give memory back: the clipboard window goes after five minutes, the speech models after ten.
    fn tidy(&self) {
        if self.clips_used.lock().elapsed() > rest() / 2 { if let Some(w) = self.h.get_webview_window("clips") { if !w.is_visible().unwrap_or(true) { let _ = w.destroy(); } } }
        if self.active.lock().is_none() && self.meeting.lock().is_none() && self.used.lock().elapsed() > rest() { self.engine.rest(); }
    }
    /// Next to the mouse, but always completely on that screen.
    fn place_clips(&self, w: &tauri::WebviewWindow) {
        let (x, y) = win::cursor();
        // Windows counts in dots. A Mac counts in points, whatever the screen.
        let mac = cfg!(target_os = "macos");
        let points = |m: &tauri::Monitor, v: i32| if mac { (v as f64 / m.scale_factor()).round() as i32 } else { v };
        let Some(m) = w.available_monitors().unwrap_or_default().into_iter().find(|m| { let (p, s) = (m.position(), m.size()); let (l, t, w, h) = (points(m, p.x), points(m, p.y), points(m, s.width as i32), points(m, s.height as i32)); x >= l && y >= t && x < l + w && y < t + h }) else { return };
        let (a, sc) = (m.work_area(), if mac { 1.0 } else { m.scale_factor() });
        let p = |v: i32| points(&m, v);
        let (cw, ch) = ((CLIPS.0 * sc) as i32, (CLIPS.1 * sc) as i32);
        if !mac { let _ = w.set_size(tauri::PhysicalSize::new(cw as u32, ch as u32)); }
        let fit = |v: i32, lo: i32, len: i32, size: i32| v.min(lo + len - size - 8).max(lo + 8);
        let (l, t) = (fit(x - cw / 3, p(a.position.x), p(a.size.width as i32), cw), fit(y + 14, p(a.position.y), p(a.size.height as i32), ch));
        let _ = w.set_position(if mac { tauri::Position::Logical(tauri::LogicalPosition::new(l as f64, t as f64)) } else { PhysicalPosition::new(l, t).into() });
    }

    // ---- windows
    fn show_hub(&self) {
        win::in_dock(&self.h, true);
        if let Some(w) = self.h.get_webview_window("hub") { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); return; }
        let h = self.h.clone();
        std::thread::spawn(move || { // building a window from the main thread's event handler would deadlock
            let _ = frame(WebviewWindowBuilder::new(&h, "hub", WebviewUrl::App("index.html".into()))).title("Kontho (কণ্ঠ)").inner_size(1080.0, 740.0).min_inner_size(820.0, 560.0).center().visible(win::on_screen()).focused(win::on_screen()).build()
                .map(|w| if cfg!(target_os = "macos") && win::on_screen() { let _ = w.set_focus(); win::own_menus() }); // a Mac leaves the keyboard with the app before
        });
    }
    fn open_notepad(&self) {
        if let Some(w) = self.h.get_webview_window("notepad") {
            if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) { let _ = w.hide(); } else { let _ = w.show(); let _ = w.set_focus(); }
            return;
        }
        let h = self.h.clone();
        std::thread::spawn(move || { let _ = frame(WebviewWindowBuilder::new(&h, "notepad", WebviewUrl::App("index.html#notepad".into()))).title("Kontho scratchpad").inner_size(420.0, 460.0).min_inner_size(300.0, 240.0).always_on_top(true).build(); });
    }
    fn apply(&self, s: &Settings) {
        win::set_bindings(&s.keys(), &s.mouse_button);
        let mut l = look(s); l.show &= self.snooze.lock().is_none();
        self.bar.look(l);
    }
}
type Builder<'a> = WebviewWindowBuilder<'a, tauri::Wry, AppHandle>;
/// The page draws its own title bar. On a Mac the three round buttons stay those of the system.
#[cfg(not(target_os = "macos"))]
fn frame(b: Builder) -> Builder { b.decorations(false).shadow(true) }
#[cfg(target_os = "macos")]
fn frame(b: Builder) -> Builder { b.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true) }
fn look(s: &Settings) -> Look {
    Look { glow: s.bar_look == "glow", travel: s.bar_travel, color: s.bar_color.clone(), accent: s.accent.clone(), place: s.bar_place.clone(), show: s.show_bar, quiet: s.bar_quiet, keys: s.shortcuts.get("dictate").map(|k| k.split('+').map(Into::into).collect()).unwrap_or_default() }
}
/// What a click or a page of the app asks for
fn wish(what: &str) -> Hot { match what { "handsFree" => Hot::Start(Mode::HandsFree), "command" => Hot::Start(Mode::Command), "stop" => Hot::Stop, "cancel" => Hot::Cancel, x => Hot::Action(x.into()) } }
const SNOOZE: Duration = Duration::from_secs(3600);
/// How long Kontho may sit unused before it gives memory back
fn rest() -> Duration { Duration::from_secs(if win::dry().is_some() { std::env::var("KONTHO_REST").ok().and_then(|x| x.parse().ok()) } else { None }.unwrap_or(180)) }
const CLIPS: (f64, f64) = (430.0, 540.0);
/// The calling app that is using the microphone, if any. Browsers only count when a call page is in front.
fn calling_app() -> Option<String> {
    const APPS: &[(&str, &str)] = &[("zoom", "Zoom"), ("ms-teams", "Teams"), ("msteams", "Teams"), ("teams.exe", "Teams"), ("microsoft teams", "Teams"), ("facetime", "FaceTime"), ("avconferenced", "FaceTime"), ("slack", "Slack"), ("discord", "Discord"), ("webex", "Webex"), ("ciscocollab", "Webex"), ("skype", "Skype"), ("whatsapp", "WhatsApp"), ("telegram", "Telegram"), ("signal", "Signal")];
    let users = if win::dry().is_some() { std::env::var("KONTHO_FAKE_CALL").ok().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().split_whitespace().map(Into::into).collect() } else { win::microphone_users() };
    if let Some(a) = APPS.iter().find(|a| users.iter().any(|u| u.contains(a.0))) { return Some(a.1.into()); }
    if !users.iter().any(|u| win::BROWSERS.contains(&u.as_str())) { return None; }
    let f = win::front();
    let t = f.title.to_lowercase();
    (win::BROWSERS.contains(&f.exe.as_str()) && ["meet", "zoom", "microsoft teams", "webex", "whereby", "jitsi"].iter().any(|x| t.contains(x))).then(|| "your browser".into())
}
fn mode_name(m: Mode) -> &'static str { match m { Mode::Hold => "hold", Mode::HandsFree => "handsFree", Mode::Command => "command" } }

// ---- commands. Anything that may wait runs off the main thread (async).
/// Let the bar move as if someone were speaking, to try out a look.
#[tauri::command] fn bar_demo(a: A) { a.bar.demo() }
/// The few pages the About page can open, in the user's own browser. Fixed here, so nothing else can ask for another address.
#[tauri::command(async)] fn open_link(what: String) -> Res<()> {
    let url = match what.as_str() {
        "x" => "https://x.com/tanzim31", "code" => "https://github.com/tanzim5/kontho", "releases" => "https://github.com/tanzim5/kontho/releases",
        "issues" => "https://github.com/tanzim5/kontho/issues", "license" => "https://github.com/tanzim5/kontho/blob/main/LICENSE", "notices" => "https://github.com/tanzim5/kontho/blob/main/NOTICE.md",
        "privacy" => "https://github.com/tanzim5/kontho/blob/main/PRIVACY.md", _ => return Err("Unknown link.".into()),
    };
    if win::dry().is_some() { println!("[link] {url}"); return Ok(()); }
    win::open_url(url)
}
/// Tests only: press keys, as the keyboard would.
#[tauri::command(async)] fn rehearse(keys: String) -> Res<()> { if win::dry().is_none() { return Err("Only for tests.".into()); } win::rehearse(&keys); Ok(()) }
/// What the system lets Kontho do, for the page that explains it. Nothing on Windows, which does not ask.
#[tauri::command(async)] fn permissions() -> Value { win::permissions() }
#[tauri::command(async)] fn permit(what: String) -> Res<()> { win::permit(&what) }
#[tauri::command] fn get_state(a: A) -> Value {
    let s = a.cfg();
    json!({"settings": s, "langs": CATALOG.langs, "packs": CATALOG.packs, "installed": a.engine.installed(), "included": a.engine.included(), "missing": a.engine.missing(&s.languages).iter().map(|f| &f.id).collect::<Vec<_>>(),
        "mics": audio::microphones(), "meeting": a.meeting.lock().as_ref().map(|m| json!({"id": m.id, "started": m.started})), "clips": a.clips.stats().unwrap_or_default(), "import": a.importing(), "focus": *a.focus.lock(), "snoozed": a.snooze.lock().is_some(), "speakerModel": a.speaker_file().is_file(),
        "llm": {"models": llm::MODELS, "installed": a.llm.installed(), "ready": a.llm.ready(&s), "device": a.llm.device()},
        "dataDir": a.store.dir, "version": env!("CARGO_PKG_VERSION"), "rival": win::rival(), "os": std::env::consts::OS, "permissions": win::permissions()})
}
#[tauri::command] fn save_settings(a: A, settings: Settings) -> Res<()> {
    if settings.languages.is_empty() { return Err("Keep at least one language.".into()); }
    if let Some(l) = settings.languages.iter().find(|l| !CATALOG.langs.iter().any(|c| &c.code == *l)) { return Err(format!("Unknown language {l}")); }
    let old = a.cfg();
    let mut seen = std::collections::BTreeMap::new();
    if settings.rewrites.len() > 12 { return Err("Twelve rewrites is the most.".into()); }
    let all = settings.keys();
    for (k, v) in &all {
        if v.is_empty() { continue; }
        let keys = win::parse(v).ok_or_else(|| format!("“{v}” is not a shortcut Kontho understands."))?;
        if seen.insert(keys, k).is_some() { return Err(format!("{v} is already used by another shortcut.")); }
    }
    if settings.open_at_login != old.open_at_login && win::dry().is_none() { win::open_at_login(settings.open_at_login)?; }
    a.store.save_settings(&settings)?;
    if settings.retention != old.retention { a.store.apply_retention(&settings.retention)?; a.changed("history"); }
    *a.settings.lock() = settings.clone();
    if settings.show_bar != old.show_bar { *a.snooze.lock() = None; }
    if settings.languages != old.languages { let (a, l) = (a.inner().clone(), settings.languages.clone()); std::thread::spawn(move || a.engine.warm(&l)); }
    if settings.calendars != old.calendars { let a = a.inner().clone(); std::thread::spawn(move || a.read_calendars()); }
    if (settings.clip_limit, settings.clip_days) != (old.clip_limit, old.clip_days) { a.clips.prune(&settings)?; a.changed("clips"); }
    a.apply(&settings);
    a.changed("settings");
    Ok(())
}
#[tauri::command(async)] fn download_models(a: A, langs: Vec<String>) -> Res<()> {
    if a.downloading.swap(true, SeqCst) { return Err("A download is already running.".into()); }
    let r = (|| {
        let todo = a.engine.missing(&langs);
        let total: u64 = todo.iter().map(|f| f.size).sum();
        let mut before = 0;
        for f in todo {
            let mut last = 0;
            a.engine.download(f, |n| if n - last > 300_000 { last = n; let _ = a.h.emit("download", json!({"id": f.id, "done": before + n, "total": total})); })?;
            before += f.size;
            let _ = a.h.emit("download", json!({"id": f.id, "done": before, "total": total}));
        }
        Ok(())
    })();
    a.downloading.store(false, SeqCst);
    a.changed("models");
    r
}
#[tauri::command] fn remove_model(a: A, id: String) -> Res<()> {
    if a.cfg().languages.iter().any(|l| a.engine.pack_for(l).is_ok_and(|p| p.id == id)) { return Err("One of your languages uses this model. Remove the language first.".into()); }
    a.engine.remove(&id)?; a.changed("models"); Ok(())
}
#[tauri::command] fn history(a: A, query: String, offset: i64) -> Res<Vec<Value>> { a.store.history(&query, offset) }
#[tauri::command] fn edit_history(a: A, id: String, text: String) -> Res<Vec<String>> {
    let old = a.store.history_text(&id)?.unwrap_or_default();
    a.store.update_history(&id, &text, None, None)?;
    let mut learned = vec![];
    if a.cfg().auto_learn { for (from, to) in text::learn(&old, &text) { if a.store.save_word(None, &from, Some(&to), "learned").is_ok() { learned.push(to) } } }
    a.changed("history");
    if !learned.is_empty() { a.changed("dictionary"); }
    Ok(learned)
}
#[tauri::command] fn delete_history(a: A, id: String) -> Res<()> { a.store.delete_history(&id)?; a.changed("history"); Ok(()) }
#[tauri::command] fn clear_history(a: A) -> Res<usize> { let n = a.store.purge(crate::store::now() + 1)?; a.changed("history"); Ok(n) }
#[tauri::command(async)] fn retry_history(a: A, id: String, lang: Option<String>) -> Res<String> {
    let s = a.cfg();
    let x = asr::read_wav(&a.store.audio_path(&id)?)?;
    let (words, snippets) = a.rules();
    let langs = lang.map_or(s.languages.clone(), |l| vec![l]);
    let asr::Outcome { text: raw, lang: l, parts, .. } = a.engine.mixed(&x, &langs, &App::phrases(&words), None, &[])?;
    let t = a.format(&raw, &l, &parts, &Front::default(), &s, &words, &snippets).text;
    a.store.update_history(&id, &t, Some(&raw), Some(&l))?;
    a.changed("history");
    Ok(t)
}
#[tauri::command(async)] fn history_audio(a: A, id: String) -> Res<String> {
    use base64::Engine as _;
    let b = std::fs::read(a.store.audio_path(&id)?).map_err(|_| "The recording for this entry is no longer there.")?;
    Ok(format!("data:audio/wav;base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
}
#[tauri::command] fn dictionary(a: A) -> Res<Vec<Value>> { a.store.dictionary() }
#[tauri::command] fn save_word(a: A, id: Option<String>, phrase: String, replacement: Option<String>) -> Res<()> { a.store.save_word(id.as_deref(), &phrase, replacement.as_deref(), "manual") }
#[tauri::command] fn star_word(a: A, id: String, on: bool) -> Res<()> { a.store.star_word(&id, on) }
#[tauri::command] fn snippets(a: A) -> Res<Vec<Value>> { a.store.snippets() }
#[tauri::command] fn save_snippet(a: A, id: Option<String>, trigger: String, body: String) -> Res<()> { a.store.save_snippet(id.as_deref(), &trigger, &body) }
#[tauri::command] fn remove(a: A, table: String, id: String) -> Res<()> {
    if table == "meetings" && a.meeting.lock().as_ref().is_some_and(|m| m.id == id) { return Err("Stop the recording first.".into()); }
    a.store.delete(&table, &id)?; a.changed(&table); Ok(())
}
#[tauri::command] fn notes(a: A) -> Res<Vec<Value>> { a.store.notes() }
#[tauri::command] fn save_note(a: A, id: Option<String>, body: String, pinned: bool) -> Res<String> { let id = a.store.save_note(id, &body, pinned)?; a.changed("notes"); Ok(id) }
#[tauri::command] fn insights(a: A) -> Res<Value> { a.store.insights() }
#[tauri::command(async)] fn start_meeting(a: A, title: Option<String>, lang: Option<String>, room: Option<bool>) -> Res<String> { a.meeting_start(title, lang, room.unwrap_or(false)) }
#[tauri::command(async)] fn stop_meeting(a: A) -> Res<String> { a.meeting_stop() }
#[tauri::command(async)] fn choose_recording() -> Res<Option<String>> { Ok(win::choose_file(media::KINDS)?.map(|p| p.to_string_lossy().to_string())) }
/// What is in a file, before anything is done with it.
#[tauri::command(async)] fn look_at_recording(path: String) -> Res<Value> { let p = std::path::Path::new(&path); let s = media::Sound::open(p)?; Ok(json!({"path": path, "name": p.file_name().map(|n| n.to_string_lossy().to_string()), "seconds": s.seconds})) }
#[tauri::command(async)] fn import_recording(a: A, path: String, lang: String, people: Option<usize>) -> Res<()> { a.import_start(path, lang, people.filter(|n| *n > 0)) }
#[tauri::command] fn stop_import(a: A) { if let Some(i) = a.import.lock().as_ref() { i.stop.store(true, Relaxed) } }
/// A transcript as a file in Downloads.
#[tauri::command(async)] fn save_transcript(a: A, name: String, text: String) -> Res<String> {
    let dir = if win::dry().is_some() { a.store.dir.clone() } else { a.h.path().download_dir().map_err(e)? };
    let clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).take(80).collect();
    let clean = clean.trim().trim_end_matches('.');
    let file = |n: usize| dir.join(format!("{}{}.txt", if clean.is_empty() { "Meeting" } else { clean }, if n == 0 { String::new() } else { format!(" ({n})") }));
    for n in 0..1000 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(file(n)) { // never over something that is there
            Ok(mut f) => { use std::io::Write; f.write_all(text.replace('\n', "\r\n").as_bytes()).map_err(e)?; return Ok(file(n).display().to_string()) }
            Err(x) if x.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(x) => return Err(e(x)),
        }
    }
    Err("The file could not be saved.".into())
}
#[tauri::command] fn meetings(a: A) -> Res<Vec<Value>> { a.store.meetings() }
#[tauri::command(async)] fn search_meetings(a: A, query: String) -> Res<Vec<Value>> { a.store.search_meetings(&query) }
#[tauri::command(async)] fn ask_meetings(a: A, question: String) -> Res<String> {
    let s = a.cfg();
    if !a.llm.ready(&s) { return Err(llm::NEEDED.into()); }
    let found = a.store.about(&question, 12_000)?;
    if found.is_empty() { return Ok("Nothing in your meetings is about that.".into()); }
    llm::answer(&a.llm, &s, &question, &found)
}
#[tauri::command(async)] fn rewrite_text(a: A, id: String, text: String) -> Res<String> {
    let s = a.cfg();
    let r = s.rewrites.iter().find(|r| r.id == id).ok_or("That rewrite no longer exists.")?;
    if text.trim().is_empty() { return Err("There is nothing to rewrite yet.".into()); }
    llm::command(&a.llm, &s, &r.prompt, text.trim())
}
#[tauri::command] fn meeting(a: A, id: String) -> Res<Value> { a.store.meeting(&id) }
#[tauri::command] fn save_meeting(a: A, id: String, title: String, notes: String, summary: String) -> Res<()> { a.store.save_meeting(&id, &title, &notes, &summary) }
#[tauri::command(async)] fn summarise_meeting(a: A, id: String) -> Res<String> { a.summarise(&id, false) }
#[tauri::command] fn rename_speaker(a: A, id: String, from: String, to: String) -> Res<()> { a.store.rename_speaker(&id, &from, &to).map(|_| ()) }
#[tauri::command] fn slide_list(a: A, id: String) -> Res<Vec<String>> {
    let mut v: Vec<String> = std::fs::read_dir(a.store.slides_dir(&id)?).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().trim_end_matches(".jpg").to_string()).filter(|n| n.bytes().all(|b| b.is_ascii_digit())).collect();
    v.sort();
    Ok(v)
}
#[tauri::command(async)] fn slide(a: A, id: String, name: String) -> Res<String> { if !name.bytes().all(|b| b.is_ascii_digit()) { return Err("No such picture.".into()); } data_url("image/jpeg", &std::fs::read(a.store.slides_dir(&id)?.join(name + ".jpg")).map_err(e)?) }
#[tauri::command] fn delete_slide(a: A, id: String, name: String) -> Res<()> { if !name.bytes().all(|b| b.is_ascii_digit()) { return Err("No such picture.".into()); } std::fs::remove_file(a.store.slides_dir(&id)?.join(name + ".jpg")).map_err(e) }
#[tauri::command] fn upcoming(a: A) -> Value { json!({"events": *a.events.lock(), "errors": *a.calendar_errors.lock()}) }
/// Refuses an address that is no calendar before it is saved.
#[tauri::command(async)] fn check_calendar(source: String) -> Res<()> { cal::fetch(&source).map(|_| ()) }
#[tauri::command] fn set_focus(a: A, minutes: Option<i64>) { *a.focus.lock() = minutes.map(|m| if m == 0 { 0 } else { crate::store::now() + m * 60_000 }); a.changed("focus"); }
fn data_url(kind: &str, b: &[u8]) -> Res<String> { use base64::Engine as _; Ok(format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(b))) }

#[tauri::command(async)] fn llm_download(a: A, id: String) -> Res<()> {
    if a.downloading.swap(true, SeqCst) { return Err("A download is already running.".into()); }
    let total = llm::MODELS.iter().find(|m| m.id == id).map_or(0, |m| m.size);
    let r = a.llm.download(&id, |n| { let _ = a.h.emit("download", json!({"id": id, "done": n, "total": total})); });
    a.downloading.store(false, SeqCst);
    r?;
    let mut s = a.cfg();
    s.llm_model = id;
    a.store.save_settings(&s)?;
    *a.settings.lock() = s;
    a.changed("settings");
    // The very first start is slow on a graphics card. Better now than during the first dictation.
    let a = a.inner().clone();
    std::thread::spawn(move || a.llm.settle(&a.cfg()));
    Ok(())
}
#[tauri::command] fn llm_pause(a: A) { a.llm.pause.store(true, SeqCst) }
#[tauri::command(async)] fn llm_remove(a: A, id: String) -> Res<()> { a.llm.remove(&id)?; a.changed("settings"); Ok(()) }
#[tauri::command(async)] fn llm_try(a: A) -> Res<String> { let t = Instant::now(); let s = a.cfg(); let r = llm::command(&a.llm, &s, "Say hello in one short, friendly sentence.", "")?; Ok(format!("{r} ({:.1} s on {})", t.elapsed().as_secs_f32(), a.llm.device().unwrap_or_default())) }
#[tauri::command(async)] fn speaker_download(a: A) -> Res<()> {
    let (_, url, size, sum) = diar::FILE;
    crate::fetch::to_file(url, &a.speaker_file(), size, sum, &AtomicBool::new(false), |n| { let _ = a.h.emit("download", json!({"id": "speakers", "done": n, "total": size})); })?;
    a.changed("settings");
    Ok(())
}

#[tauri::command(async)] fn clips(a: A, query: String, kind: String, group: String, offset: i64) -> Res<Vec<Value>> { a.clips.list(&query, &kind, &group, offset, 60) }
#[tauri::command(async)] fn clip_stats(a: A) -> Res<Value> { a.clips.stats() }
#[tauri::command(async)] fn clip_text(a: A, id: i64) -> Res<String> { a.clips.text(id) }
#[tauri::command(async)] fn clip_image(a: A, id: i64, full: bool) -> Res<String> { data_url("image/png", &a.clips.data(id, if full { "png" } else { "thumb" }).ok_or("The picture is missing.")?) }
#[tauri::command] fn clip_add(a: A, text: String) -> Res<()> { a.clips.add(&clip::Copied { text, ..Default::default() }, "")?.ok_or("A clip needs some text.")?; a.changed("clips"); Ok(()) }
#[tauri::command] fn clip_pin(a: A, id: i64, on: bool) -> Res<()> { a.clips.pin(id, on)?; a.changed("clips"); Ok(()) }
#[tauri::command] fn clip_organise(a: A, id: i64, name: String, group: String) -> Res<()> { a.clips.organise(id, &name, &group)?; a.changed("clips"); Ok(()) }
#[tauri::command] fn clip_edit(a: A, id: i64, text: String) -> Res<()> { a.clips.edit(id, &text)?; a.changed("clips"); Ok(()) }
#[tauri::command] fn clip_delete(a: A, id: i64) -> Res<()> { a.clips.delete(id)?; a.changed("clips"); Ok(()) }
#[tauri::command(async)] fn clip_clear(a: A, all: bool) -> Res<usize> { let n = a.clips.clear(all)?; a.changed("clips"); Ok(n) }
/// `into`: paste where the user came from; otherwise only put it on the clipboard.
#[tauri::command(async)] fn clip_paste(a: A, ids: Vec<i64>, how: String, into: bool) -> Res<()> {
    let f = a.clips.formats(&ids, &how)?;
    if let Some(w) = a.h.get_webview_window("clips").filter(|_| into) { let _ = w.hide(); }
    let target = *a.clip_target.lock();
    let r = win::paste_formats(&f, into.then_some(target));
    for i in ids { a.clips.used(i) }
    a.changed("clips");
    if let (Err(x), true) = (&r, into) { a.fail(x) }
    r
}
/// Rewrite a clip with the language model and paste the result.
#[tauri::command(async)] fn clip_rewrite(a: A, id: i64, instruction: String) -> Res<()> {
    let (s, t) = (a.cfg(), a.clips.text(id)?);
    let new = match text::simple_command(&instruction, &t) { Some(t) => t, None => llm::command(&a.llm, &s, &instruction, &t)? };
    let new = a.clips.add(&clip::Copied { text: new, ..Default::default() }, win::OWN)?.ok_or("Nothing came back.")?;
    clip_paste(a, vec![new], String::new(), true)
}
#[tauri::command] fn clips_hide(a: A) { if let Some(w) = a.h.get_webview_window("clips") { let _ = w.hide(); } }

#[tauri::command] fn export_data(a: A) -> Res<String> {
    let dir = if win::dry().is_some() { a.store.dir.clone() } else { a.h.path().download_dir().map_err(e)? };
    let p = dir.join(format!("Kontho backup {}.json", chrono::Local::now().format("%Y-%m-%d %H%M%S")));
    std::fs::write(&p, serde_json::to_vec_pretty(&a.store.export()?).map_err(e)?).map_err(e)?;
    Ok(p.display().to_string())
}
#[tauri::command] fn import_data(a: A, data: Value) -> Res<usize> { let n = a.store.import(&data)?; for w in ["dictionary", "notes"] { a.changed(w) } Ok(n) }
#[tauri::command(async)] fn polish_text(a: A, text: String) -> Res<Value> { a.polish(&a.cfg(), &text).map(|(t, rules)| json!({"text": t, "rulesOnly": rules})) }
#[tauri::command] fn copy_text(text: String) -> Res<()> { win::copy(&text) }
#[tauri::command] fn control(a: A, what: String) -> Res<()> { a.hot.send(wish(&what)).map_err(e) }
#[tauri::command] fn capture_shortcut(on: bool) { win::capture_shortcut(on) }
#[tauri::command(async)] fn open_hub(a: A) { a.show_hub() }

fn controller(a: Arc<App>, rx: mpsc::Receiver<Hot>) {
    for h in rx {
        match h {
            Hot::Start(m) => a.start(m),
            Hot::Switch(m) => a.switch(m),
            Hot::Stop => a.stop(false),
            Hot::Cancel => a.stop(true),
            Hot::Captured(s) => { let _ = a.h.emit("captured", s); }
            Hot::Action(x) => { let a = a.clone(); std::thread::spawn(move || a.action(&x)); }
        }
    }
}
pub fn run() {
    let (hot, rx) = mpsc::channel();
    let hot2 = hot.clone();
    // Tauri otherwise asks Windows for raw keyboard input for its windows. Then, whenever such a window has the focus, Windows does not
    // call this program's own shortcut listener, and every shortcut is dead until another program is in front.
    let mut builder = tauri::Builder::default().device_event_filter(tauri::DeviceEventFilter::Always);
    // Tests run several copies side by side.
    if win::dry().is_none() { builder = builder.plugin(tauri_plugin_single_instance::init(|h, _, _| if let Some(a) = h.try_state::<Arc<App>>() { a.show_hub() })); }
    builder
        .invoke_handler(tauri::generate_handler![get_state, permissions, permit, save_settings, download_models, remove_model, history, edit_history, delete_history, clear_history, retry_history, history_audio, dictionary, save_word, star_word,
            snippets, save_snippet, remove, notes, save_note, insights, start_meeting, stop_meeting, choose_recording, look_at_recording, import_recording, stop_import, save_transcript, meetings, meeting, save_meeting, summarise_meeting, polish_text, search_meetings, ask_meetings, rewrite_text, rename_speaker, slide_list, slide, delete_slide, upcoming, check_calendar, set_focus, llm_download, llm_pause, llm_remove, llm_try, speaker_download,
            clips, clip_stats, clip_text, clip_image, clip_add, clip_pin, clip_organise, clip_edit, clip_delete, clip_clear, clip_paste, clip_rewrite, clips_hide, export_data, import_data, copy_text, control, bar_demo, open_link, rehearse, capture_shortcut, open_hub])
        .setup(move |t| {
            let h = t.handle().clone();
            let dir = std::env::var_os("KONTHO_DATA").map(Into::into).map_or_else(|| h.path().app_data_dir(), Ok)?;
            win::go_first();
            win::in_dock(&h, false);
            let store = Store::open(&dir)?;
            let _ = crate::LOG.set(dir.join("kontho.log"));
            log(&format!("Kontho {} started", env!("CARGO_PKG_VERSION")));
            let s = store.settings();
            let _ = store.apply_retention(&s.retention);
            let engine = Engine::new(dir.join("models"), win::beside("speech"));
            let (llm, clips) = (Llm::new(dir.join("models")), Clips::open(&dir)?);
            let _ = clips.prune(&s);
            let tx = hot2.clone();
            let bar = Bar::start(look(&s), move |w| { let _ = tx.send(wish(w)); })?;
            let app = Arc::new(App { h: h.clone(), store, engine, llm, clips, clip_target: Mutex::default(), events: Mutex::default(), calendar_errors: Mutex::default(), offer: Mutex::default(), import: Mutex::default(), focus: Mutex::default(), snooze: Mutex::default(), settings: Mutex::new(s.clone()), active: Mutex::default(), meeting: Mutex::default(), hot: hot2.clone(), bar, used: Mutex::new(Instant::now()), clips_used: Mutex::new(Instant::now()), downloading: AtomicBool::new(false) });
            t.manage(app.clone());

            app.apply(&s);

            let item = |id: &str, t: &str| MenuItem::with_id(&h, id, t, true, None::<&str>);
            let sep = || PredefinedMenuItem::separator(&h);
            let menu = Menu::with_items(&h, &[&item("open", "Open Kontho")?, &sep()?, &item("handsFree", "Start hands-free dictation")?, &item("pasteLast", "Paste last transcript")?, &item("clipboard", "Clipboard history")?, &item("scratchpad", "Scratchpad")?, &item("meeting", "Start or stop meeting notes")?, &sep()?, &item("quit", "Quit Kontho")?])?;
            let (m1, m2) = (app.clone(), app.clone());
            tauri::tray::TrayIconBuilder::with_id("tray").icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?).tooltip("Kontho (কণ্ঠ)").menu(&menu).show_menu_on_left_click(false)
                .on_menu_event(move |h, ev| match ev.id.as_ref() {
                    "open" => m1.show_hub(),
                    "quit" => { m1.stop(true); if m1.meeting.lock().is_some() { let _ = m1.meeting_stop(); } h.exit(0) }
                    "handsFree" => { let _ = m1.hot.send(Hot::Start(Mode::HandsFree)); }
                    x => { let _ = m1.hot.send(Hot::Action(x.into())); }
                })
                .on_tray_icon_event(move |_, ev| if let tauri::tray::TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, button_state: tauri::tray::MouseButtonState::Up, .. } = ev { m2.show_hub() })
                .build(&h)?;

            win::install(hot2.clone());
            let a = app.clone();
            std::thread::spawn(move || controller(a, rx));
            let a = app.clone();
            std::thread::spawn(move || { // warm up, so the first dictation is as quick as the rest
                a.engine.warm(&s.languages);
                log("ready");
                if s.open_at_login && win::dry().is_none() { let _ = win::open_at_login(true); } // the program may have moved
                // Make sure that shortcuts arrive, and say so if they don't: a dead shortcut looks like a dead app.
                if win::dry().is_some() && std::env::var_os("KONTHO_LISTEN").is_some() { std::thread::sleep(Duration::from_secs(3)); log(&format!("test: own window in front: {}", win::own_window_in_front())); }
                if !win::allowed() { log("shortcuts: the user has not allowed them yet"); a.show_hub() }
                else if win::hears_keys() || { std::thread::sleep(Duration::from_secs(9)); win::hears_keys() } { log("shortcuts: checked, they arrive") } else { a.fail(win::DEAF) }
            });
            let a = app.clone();
            std::thread::spawn(move || a.background());
            if win::dry().is_none() { let a = app.clone(); win::watch_clipboard(move || a.on_copy()); }
            if !std::env::args().any(|x| x == "--hidden") { app.show_hub(); }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Kontho could not start")
        .run(|h, ev| match ev {
            tauri::RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(), // closing the window keeps the shortcut alive
            tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::Destroyed, .. } if label == "hub" => win::in_dock(h, false),
            #[cfg(target_os = "macos")] // a click on the icon in the Dock or in Finder, and Cmd+Q
            tauri::RunEvent::Reopen { .. } => h.state::<Arc<App>>().show_hub(),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Exit => { let a = h.state::<Arc<App>>(); a.stop(true); if a.meeting.lock().is_some() { let _ = a.meeting_stop(); } }
            _ => {}
        });
    drop(hot);
}
