//! Settings and everything the user has said, in one local SQLite file. Nothing here ever leaves the machine.
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Res<T> = Result<T, String>;
pub fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }
pub fn now() -> i64 { chrono::Utc::now().timestamp_millis() }
pub fn new_id() -> String { uuid::Uuid::new_v4().to_string() }

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Rewrite { pub id: String, pub name: String, pub prompt: String, pub keys: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub onboarded: bool,
    pub languages: Vec<String>,
    pub mic: Option<String>,
    pub shortcuts: BTreeMap<String, String>,
    pub mouse_button: String,
    /// none | light | medium | high (high needs a local language model)
    pub cleanup: String,
    /// category -> formal | casual | veryCasual | excited
    pub styles: BTreeMap<String, String>,
    /// lower-case exe name -> category
    pub app_categories: BTreeMap<String, String>,
    pub mute_audio: bool,
    pub sounds: bool,
    pub press_enter: bool,
    pub trailing_space: bool,
    /// Where the words go: "type" them, "copy" them, or "both"
    pub after: String,
    pub show_bar: bool,
    /// How the voice bar looks: "wave" (bars) or "glow" (liquid light)
    pub bar_look: String,
    /// "#rrggbb", or empty for the colour that goes with the look
    pub bar_color: String,
    /// bottom | left | right | at:x,y with x and y as parts of the screen, 0 to 1
    pub bar_place: String,
    /// Out of sight while a film or a game fills the screen
    pub bar_quiet: bool,
    /// The wave wanders off to the left as you speak, instead of rising and falling in its place
    pub bar_travel: bool,
    /// Colour theme of the windows; the list is in ui/color.js
    pub accent: String,
    /// Which defaults these settings were last brought up to date with
    pub rev: u32,
    pub live_preview: bool,
    pub auto_learn: bool,
    pub save_audio: bool,
    /// forever | 30d | 7d | 24h | never
    pub retention: String,
    pub theme: String,
    pub open_at_login: bool,
    /// id of the language model to use; empty: none
    pub llm_model: String,
    /// auto | cpu | gpu
    pub llm_device: String,
    /// Fit text to what stands around the cursor
    pub context_aware: bool,
    /// Learn names from corrections made in other apps
    pub learn_everywhere: bool,
    pub tag_files: bool,
    pub sign_emails: bool,
    pub email_signature: String,
    pub call_prompt: bool,
    pub tell_speakers: bool,
    pub slides: bool,
    pub auto_summary: bool,
    pub calendars: Vec<String>,
    pub focus_apps: Vec<String>,
    pub focus_sites: Vec<String>,
    pub clip_on: bool,
    pub clip_images: bool,
    /// 0: no limit
    pub clip_limit: u32,
    pub clip_days: u32,
    pub clip_ignore: Vec<String>,
    pub polish: BTreeMap<String, bool>,
    pub polish_custom: String,
    /// The user's own rewrites of selected text, each with a shortcut
    pub rewrites: Vec<Rewrite>,
    pub auto_polish: bool,
}

/// Turns loose thoughts into a request an AI can work with.
const PROMPT: &str = "Rewrite this rough spoken idea as a clear prompt for an AI assistant. Begin with the goal in one sentence. Then give the context, the requirements as bullet points, and what the answer should look like. Keep every detail, add nothing that was not said, and do not answer the prompt yourself.";

impl Settings {
    /// Every shortcut in use: the built-in ones, and those of the user's own rewrites as "rewrite:<id>".
    pub fn keys(&self) -> BTreeMap<String, String> { let mut m = self.shortcuts.clone(); m.extend(self.rewrites.iter().filter(|r| !r.keys.is_empty()).map(|r| (format!("rewrite:{}", r.id), r.keys.clone()))); m }
}

fn map<V: Clone>(x: &[(&str, V)]) -> BTreeMap<String, V> { x.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }

#[cfg(target_os = "macos")]
pub fn default_shortcuts() -> BTreeMap<String, String> {
    map(&[("dictate", "Fn"), ("handsFree", "Fn+Space"), ("command", "Fn+Ctrl"), ("pasteLast", "Ctrl+Cmd+V"), ("copyLast", "Ctrl+Cmd+C"), ("polish", "Ctrl+Option+1"), ("scratchpad", "Ctrl+Option+S"),
        ("meeting", "Ctrl+Option+M"), ("clipboard", "Ctrl+Option+V")].map(|(k, v)| (k, v.to_string())))
}
/// Apps whose way of writing is known, and password managers, whose copies are never kept
#[cfg(target_os = "macos")]
mod apps {
    pub const WORK: &[&str] = &["slack", "microsoft teams", "microsoft word", "pages", "notion", "linear"];
    pub const EMAIL: &[&str] = &["mail", "microsoft outlook", "thunderbird", "spark", "spark desktop", "superhuman", "mimestream"];
    pub const PERSONAL: &[&str] = &["messages", "whatsapp", "telegram", "discord", "signal", "messenger"];
    pub const SECRET: &[&str] = &["passwords", "keychain access", "keepassxc", "macpass", "strongbox", "1password", "bitwarden", "lastpass", "dashlane", "nordpass", "enpass", "proton pass"];
}
#[cfg(not(target_os = "macos"))]
mod apps {
    pub const WORK: &[&str] = &["slack.exe", "ms-teams.exe", "teams.exe", "winword.exe", "notion.exe"];
    pub const EMAIL: &[&str] = &["outlook.exe", "olk.exe", "thunderbird.exe", "hxoutlook.exe"];
    pub const PERSONAL: &[&str] = &["whatsapp.exe", "whatsapp.root.exe", "telegram.exe", "discord.exe", "signal.exe", "messenger.exe"];
    pub const SECRET: &[&str] = &["keepass.exe", "keepassxc.exe", "1password.exe", "bitwarden.exe", "lastpass.exe", "dashlane.exe", "nordpass.exe", "enpass.exe", "protonpass.exe"];
}
#[cfg(not(target_os = "macos"))]
pub fn default_shortcuts() -> BTreeMap<String, String> {
    map(&[
        ("dictate", "Ctrl+Win"),
        ("handsFree", "Ctrl+Win+Space"),
        ("command", "Ctrl+Alt+Win"),
        ("pasteLast", "Alt+Shift+Z"),
        ("copyLast", "Alt+Shift+X"),
        ("polish", "Alt+Win+1"),
        ("scratchpad", "Alt+Win+S"),
        ("meeting", "Alt+Win+M"),
        ("clipboard", "Alt+Win+V"),
    ].map(|(k, v)| (k, v.to_string())))
}

impl Default for Settings {
    fn default() -> Self {
        let s = |x: &str| x.to_string();
        Settings {
            onboarded: false, languages: vec![s("en"), s("bn")], mic: None, shortcuts: default_shortcuts(), mouse_button: s("none"),
            cleanup: s("medium"),
            styles: map(&[("personal", s("casual")), ("work", s("formal")), ("email", s("formal")), ("other", s("formal"))]),
            app_categories: [(apps::WORK, "work"), (apps::EMAIL, "email"), (apps::PERSONAL, "personal")].iter().flat_map(|(l, c)| l.iter().map(|a| (s(a), s(c)))).collect(),
            mute_audio: true, sounds: true, press_enter: false, trailing_space: true, after: s("type"), show_bar: true, bar_look: s("wave"), bar_color: s(""), bar_place: s("bottom"), bar_quiet: true, bar_travel: false, accent: s("ocean"), rev: 5, live_preview: true,
            auto_learn: true, save_audio: false, retention: s("forever"), theme: s("system"), open_at_login: false,
            llm_model: String::new(), llm_device: s("auto"), context_aware: true, learn_everywhere: true, tag_files: true, sign_emails: false, email_signature: String::new(),
            call_prompt: true, tell_speakers: true, slides: false, auto_summary: true, calendars: vec![],
            focus_apps: vec![], focus_sites: ["youtube", "facebook", "instagram", "reddit", "tiktok", "netflix"].map(s).into(),
            clip_on: true, clip_images: false, clip_limit: 0, clip_days: 0,
            clip_ignore: apps::SECRET.iter().map(|x| s(x)).collect(),
            polish: map(&[("Make more concise", true), ("Maintain your tone", true), ("Reword for clarity", true),
                ("Reorder for readability", true), ("Add structure for readability", false), ("Refine phrasing for impact", false)]),
            polish_custom: String::new(), auto_polish: false,
            rewrites: vec![Rewrite { id: s("prompt"), name: s("Prompt for an AI"), keys: s(if cfg!(target_os = "macos") { "Ctrl+Option+2" } else { "Alt+Win+2" }), prompt: s(PROMPT) }],
        }
    }
}

pub struct Store { pub dir: PathBuf, db: Mutex<Connection> }

#[derive(Default, Clone, Debug)]
pub struct Entry {
    pub raw: String, pub text: String, pub lang: String, pub app: String, pub title: String, pub kind: String,
    pub duration: f64, pub latency_ms: i64, pub fixes: i64, pub has_audio: bool,
}

const SCHEMA: &str = "
PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1), json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY, ts INTEGER NOT NULL, raw TEXT NOT NULL, text TEXT NOT NULL, lang TEXT, app TEXT, title TEXT,
  kind TEXT NOT NULL DEFAULT 'dictation', duration REAL, words INTEGER, latency INTEGER, fixes INTEGER DEFAULT 0, edited INTEGER DEFAULT 0, audio INTEGER DEFAULT 0);
CREATE INDEX IF NOT EXISTS history_ts ON history(ts DESC);
-- Counts survive when transcripts are deleted by the retention policy, so Insights stays correct.
CREATE TABLE IF NOT EXISTS usage(day TEXT NOT NULL, app TEXT NOT NULL, words INTEGER NOT NULL, seconds REAL NOT NULL, count INTEGER NOT NULL, fixes INTEGER NOT NULL, PRIMARY KEY(day,app));
CREATE TABLE IF NOT EXISTS dictionary(id TEXT PRIMARY KEY, phrase TEXT NOT NULL UNIQUE COLLATE NOCASE, replacement TEXT, source TEXT NOT NULL DEFAULT 'manual', starred INTEGER DEFAULT 0, used INTEGER DEFAULT 0, created INTEGER);
CREATE TABLE IF NOT EXISTS snippets(id TEXT PRIMARY KEY, trigger TEXT NOT NULL UNIQUE COLLATE NOCASE, body TEXT NOT NULL, used INTEGER DEFAULT 0, created INTEGER);
CREATE TABLE IF NOT EXISTS notes(id TEXT PRIMARY KEY, body TEXT NOT NULL, pinned INTEGER DEFAULT 0, created INTEGER, modified INTEGER);
CREATE TABLE IF NOT EXISTS meetings(id TEXT PRIMARY KEY, title TEXT NOT NULL, started INTEGER, ended INTEGER, notes TEXT DEFAULT '', summary TEXT DEFAULT '');
CREATE TABLE IF NOT EXISTS segments(id INTEGER PRIMARY KEY, meeting TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE, speaker TEXT, start REAL, end REAL, text TEXT);
";

pub fn count_words(s: &str) -> i64 { s.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count() as i64 }

/// What was only an old default moves to the new one; what the user chose stays.
fn upgrade(mut v: Value) -> Value {
    if v.get("rev").is_none() {
        if let Some(p) = v.get("pill").cloned() { v["showBar"] = json!(p != "speaking") } else {
            if v["cleanup"] == "light" { v["cleanup"] = json!("medium") }
            if v["clipLimit"] == 2000 && v["clipDays"] == 60 { v["clipLimit"] = json!(0); v["clipDays"] = json!(0) }
        }
        v["rev"] = json!(4);
        if let Some(k) = v["shortcuts"].as_object_mut() { k.remove("find"); k.remove("listen"); }
    }
    // 0.5: pictures and recordings are kept only by those who ask for it. What is there already stays.
    if v["rev"].as_u64().unwrap_or(0) < 5 { v["clipImages"] = json!(false); v["saveAudio"] = json!(false); v["rev"] = json!(5) }
    v
}

impl Store {
    pub fn open(dir: &Path) -> Res<Store> {
        std::fs::create_dir_all(dir.join("audio")).map_err(e)?;
        let db = Connection::open(dir.join("kontho.db")).map_err(e)?;
        db.execute_batch(SCHEMA).map_err(e)?;
        Ok(Store { dir: dir.into(), db: Mutex::new(db) })
    }
    pub fn audio_path(&self, id: &str) -> Res<PathBuf> {
        uuid::Uuid::parse_str(id).map_err(e)?; // ids come from the UI: never let one walk out of the folder
        Ok(self.dir.join("audio").join(format!("{id}.wav")))
    }
    pub fn settings(&self) -> Settings {
        let t: Option<String> = self.db.lock().query_row("SELECT json FROM settings WHERE id=1", [], |r| r.get(0)).optional().ok().flatten();
        let mut s: Settings = t.and_then(|t| serde_json::from_str(&t).ok().map(upgrade)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        for (k, v) in default_shortcuts() { s.shortcuts.entry(k).or_insert(v); }
        s
    }
    pub fn save_settings(&self, s: &Settings) -> Res<()> {
        self.db.lock().execute("INSERT INTO settings(id,json) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET json=?1", [serde_json::to_string(s).map_err(e)?]).map_err(e)?;
        Ok(())
    }

    fn rows(&self, sql: &str, p: impl rusqlite::Params) -> Res<Vec<Value>> {
        let db = self.db.lock();
        let mut st = db.prepare(sql).map_err(e)?;
        let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
        let r = st.query_map(p, |r| {
            let mut o = serde_json::Map::new();
            for (i, n) in names.iter().enumerate() {
                o.insert(n.clone(), match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Integer(x) => json!(x),
                    rusqlite::types::ValueRef::Real(x) => json!(x),
                    rusqlite::types::ValueRef::Text(x) => json!(String::from_utf8_lossy(x)),
                    _ => Value::Null,
                });
            }
            Ok(Value::Object(o))
        }).map_err(e)?.collect::<Result<Vec<_>, _>>().map_err(e)?;
        Ok(r)
    }
    fn exec(&self, sql: &str, p: impl rusqlite::Params) -> Res<usize> { self.db.lock().execute(sql, p).map_err(e) }

    // ---- history
    pub fn add_history(&self, id: &str, x: &Entry, keep_text: bool) -> Res<()> {
        let words = count_words(&x.text);
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.exec("INSERT INTO usage VALUES(?1,?2,?3,?4,1,?5) ON CONFLICT(day,app) DO UPDATE SET words=words+?3, seconds=seconds+?4, count=count+1, fixes=fixes+?5",
            params![day, x.app, words, x.duration, x.fixes])?;
        if keep_text {
            self.exec("INSERT INTO history(id,ts,raw,text,lang,app,title,kind,duration,words,latency,fixes,audio) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![id, now(), x.raw, x.text, x.lang, x.app, x.title, x.kind, x.duration, words, x.latency_ms, x.fixes, x.has_audio])?;
        }
        Ok(())
    }
    pub fn history(&self, q: &str, offset: i64) -> Res<Vec<Value>> {
        let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        self.rows("SELECT * FROM history WHERE text LIKE ?1 ESCAPE '\\' ORDER BY ts DESC LIMIT 60 OFFSET ?2", params![like, offset])
    }
    pub fn history_text(&self, id: &str) -> Res<Option<String>> {
        self.db.lock().query_row("SELECT text FROM history WHERE id=?1", [id], |r| r.get(0)).optional().map_err(e)
    }
    pub fn last_text(&self) -> Res<Option<String>> {
        self.db.lock().query_row("SELECT text FROM history WHERE text<>'' AND kind<>'action' ORDER BY ts DESC LIMIT 1", [], |r| r.get(0)).optional().map_err(e)
    }
    pub fn update_history(&self, id: &str, text: &str, raw: Option<&str>, lang: Option<&str>) -> Res<()> {
        self.exec("UPDATE history SET text=?2, words=?3, edited=1, raw=COALESCE(?4,raw), lang=COALESCE(?5,lang) WHERE id=?1", params![id, text, count_words(text), raw, lang])?;
        Ok(())
    }
    pub fn delete_history(&self, id: &str) -> Res<()> {
        let p = self.audio_path(id)?;
        self.exec("DELETE FROM history WHERE id=?1", [id])?;
        let _ = std::fs::remove_file(p);
        Ok(())
    }
    pub fn purge(&self, before: i64) -> Res<usize> {
        let ids = self.rows("SELECT id FROM history WHERE ts<?1", [before])?;
        for i in &ids { self.delete_history(i["id"].as_str().unwrap_or_default())?; }
        Ok(ids.len())
    }
    pub fn apply_retention(&self, policy: &str) -> Res<usize> {
        let ms = match policy { "never" => 0, "24h" => 86_400_000, "7d" => 7 * 86_400_000, "30d" => 30 * 86_400_000i64, _ => return Ok(0) };
        self.purge(now() - ms + if ms == 0 { 1 } else { 0 })
    }

    // ---- dictionary, snippets
    pub fn dictionary(&self) -> Res<Vec<Value>> { self.rows("SELECT * FROM dictionary ORDER BY starred DESC, created DESC", []) }
    pub fn save_word(&self, id: Option<&str>, phrase: &str, replacement: Option<&str>, source: &str) -> Res<()> {
        let (phrase, replacement) = (phrase.trim(), replacement.map(str::trim).filter(|x| !x.is_empty()));
        if phrase.is_empty() { return Err("Type a word first.".into()); }
        match id {
            Some(id) => self.exec("UPDATE dictionary SET phrase=?2, replacement=?3 WHERE id=?1", params![id, phrase, replacement]),
            None => self.exec("INSERT INTO dictionary(id,phrase,replacement,source,created) VALUES(?1,?2,?3,?4,?5)", params![new_id(), phrase, replacement, source, now()]),
        }.map_err(|x| if x.contains("UNIQUE") { format!("“{phrase}” is already in your dictionary.") } else { x })?;
        Ok(())
    }
    pub fn star_word(&self, id: &str, on: bool) -> Res<()> { self.exec("UPDATE dictionary SET starred=?2 WHERE id=?1", params![id, on]).map(|_| ()) }
    pub fn snippets(&self) -> Res<Vec<Value>> { self.rows("SELECT * FROM snippets ORDER BY created DESC", []) }
    pub fn save_snippet(&self, id: Option<&str>, trigger: &str, body: &str) -> Res<()> {
        let t = trigger.trim();
        if t.is_empty() || body.trim().is_empty() { return Err("A snippet needs both a phrase and its text.".into()); }
        match id {
            Some(id) => self.exec("UPDATE snippets SET trigger=?2, body=?3 WHERE id=?1", params![id, t, body]),
            None => self.exec("INSERT INTO snippets(id,trigger,body,created) VALUES(?1,?2,?3,?4)", params![new_id(), t, body, now()]),
        }.map_err(|x| if x.contains("UNIQUE") { format!("You already have a snippet called “{t}”.") } else { x })?;
        Ok(())
    }
    pub fn bump(&self, table: &str, id: &str) {
        if matches!(table, "dictionary" | "snippets") { let _ = self.exec(&format!("UPDATE {table} SET used=used+1 WHERE id=?1"), [id]); }
    }
    pub fn delete(&self, table: &str, id: &str) -> Res<()> {
        if !matches!(table, "dictionary" | "snippets" | "notes" | "meetings") { return Err("unknown table".into()); }
        if table == "meetings" { let _ = std::fs::remove_dir_all(self.slides_dir(id)?); }
        self.exec(&format!("DELETE FROM {table} WHERE id=?1"), [id]).map(|_| ())
    }

    // ---- notes
    pub fn notes(&self) -> Res<Vec<Value>> { self.rows("SELECT * FROM notes ORDER BY pinned DESC, modified DESC", []) }
    pub fn save_note(&self, id: Option<String>, body: &str, pinned: bool) -> Res<String> {
        let id = id.unwrap_or_else(new_id);
        self.exec("INSERT INTO notes VALUES(?1,?2,?3,?4,?4) ON CONFLICT(id) DO UPDATE SET modified=CASE WHEN body=?2 THEN modified ELSE ?4 END, body=?2, pinned=?3", params![id, body, pinned, now()])?;
        Ok(id)
    }

    // ---- meetings
    pub fn new_meeting(&self, title: &str) -> Res<String> {
        let id = new_id();
        self.exec("INSERT INTO meetings(id,title,started) VALUES(?1,?2,?3)", params![id, title, now()])?;
        Ok(id)
    }
    /// A meeting that was written down from a file, all at once: (speaker, start, end, text).
    pub fn add_meeting(&self, title: &str, started: i64, ended: i64, lines: &[(String, f32, f32, String)]) -> Res<String> {
        let id = new_id();
        let mut db = self.db.lock();
        let t = db.transaction().map_err(e)?;
        t.execute("INSERT INTO meetings(id,title,started,ended) VALUES(?1,?2,?3,?4)", params![id, title, started, ended]).map_err(e)?;
        for (who, a, b, text) in lines { t.execute("INSERT INTO segments(meeting,speaker,start,end,text) VALUES(?1,?2,?3,?4,?5)", params![id, who, a, b, text]).map_err(e)?; }
        t.commit().map_err(e)?;
        Ok(id)
    }
    pub fn end_meeting(&self, id: &str) -> Res<()> { self.exec("UPDATE meetings SET ended=?2 WHERE id=?1", params![id, now()]).map(|_| ()) }
    pub fn add_segment(&self, m: &str, speaker: &str, start: f32, end: f32, text: &str) -> Res<i64> {
        let db = self.db.lock();
        db.execute("INSERT INTO segments(meeting,speaker,start,end,text) VALUES(?1,?2,?3,?4,?5)", params![m, speaker, start, end, text]).map_err(e)?;
        Ok(db.last_insert_rowid())
    }
    pub fn set_speaker(&self, segment: i64, speaker: &str) -> Res<()> { self.exec("UPDATE segments SET speaker=?2 WHERE id=?1", params![segment, speaker]).map(|_| ()) }
    pub fn rename_speaker(&self, m: &str, old: &str, new: &str) -> Res<usize> {
        if new.trim().is_empty() { return Err("Type a name.".into()); }
        self.exec("UPDATE segments SET speaker=?3 WHERE meeting=?1 AND speaker=?2", params![m, old, new.trim()])
    }
    pub fn slides_dir(&self, m: &str) -> Res<PathBuf> { uuid::Uuid::parse_str(m).map_err(e)?; Ok(self.dir.join("slides").join(m)) }
    pub fn meetings(&self) -> Res<Vec<Value>> {
        self.rows("SELECT m.id,m.title,m.started,m.ended,m.summary<>'' AS summarised,(SELECT COUNT(*) FROM segments s WHERE s.meeting=m.id) AS lines FROM meetings m ORDER BY started DESC", [])
    }
    /// Lines, notes and summaries of every meeting that contain these words.
    pub fn search_meetings(&self, q: &str) -> Res<Vec<Value>> {
        let like = format!("%{}%", q.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        self.rows("SELECT m.id,m.title,m.started,s.speaker,s.start,s.text FROM segments s JOIN meetings m ON m.id=s.meeting WHERE s.text LIKE ?1 ESCAPE '\\' UNION ALL SELECT id,title,started,NULL,NULL,CASE WHEN summary LIKE ?1 ESCAPE '\\' THEN summary WHEN notes LIKE ?1 ESCAPE '\\' THEN notes ELSE '' END FROM meetings WHERE title LIKE ?1 ESCAPE '\\' OR notes LIKE ?1 ESCAPE '\\' OR summary LIKE ?1 ESCAPE '\\' ORDER BY 3 DESC, 5 LIMIT 80", [like])
    }
    /// What the meetings hold about a question, as text for the AI writer: the passages that share the most words with it, newest first among equals.
    pub fn about(&self, question: &str, room: usize) -> Res<String> {
        const SMALL: &[&str] = &["the", "and", "what", "who", "did", "was", "were", "are", "for", "that", "this", "with", "about", "when", "where", "how", "say", "said", "meeting", "meetings", "does", "have", "had", "our", "you", "they", "from"];
        let split = |t: &str| -> Vec<String> { t.to_lowercase().split(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || matches!(c, '।' | '“' | '”' | '’')).filter(|w| w.chars().count() > 2 && !SMALL.contains(w)).map(Into::into).collect() };
        let words = split(question);
        let score = |t: &str| { let l = t.to_lowercase(); words.iter().filter(|w| { let stem: String = w.chars().take(if w.chars().count() > 5 { w.chars().count() - 2 } else { 9 }).collect(); l.contains(&stem) }).count() };
        let mut found: Vec<(usize, i64, String)> = vec![];
        for (age, m) in self.meetings()?.iter().enumerate().take(200) {
            let m = self.meeting(m["id"].as_str().unwrap_or(""))?;
            let (get, started) = (|k: &str| m[k].as_str().unwrap_or("").to_string(), m["started"].as_i64().unwrap_or(0));
            let day = chrono::DateTime::from_timestamp_millis(started).map(|d| d.with_timezone(&chrono::Local).format("%e %B %Y").to_string()).unwrap_or_default();
            let (head, base) = (format!("[{}, {}]", get("title"), day.trim()), score(&get("title")));
            for t in [get("summary"), get("notes")] { if !t.trim().is_empty() { let t: String = t.chars().take(1500).collect(); found.push((base + score(&t) + usize::from(age < 2), started, format!("{head}\n{t}"))) } }
            let lines: Vec<String> = m["segments"].as_array().unwrap().iter().map(|s| format!("{}: {}", s["speaker"].as_str().unwrap_or(""), s["text"].as_str().unwrap_or(""))).collect();
            for part in lines.chunks(6) { let t = part.join("\n"); let n = score(&t); if n > 0 { found.push((base + n, started, format!("{head}\n{t}"))) } }
        }
        found.retain(|x| x.0 > 0);
        found.sort_by_key(|x| (std::cmp::Reverse(x.0), std::cmp::Reverse(x.1)));
        let mut out = String::new();
        for (_, _, t) in found { if out.len() + t.len() > room { continue } out += &t; out += "\n\n"; }
        Ok(out)
    }
    pub fn meeting(&self, id: &str) -> Res<Value> {
        let mut m = self.rows("SELECT * FROM meetings WHERE id=?1", [id])?.pop().ok_or("That meeting no longer exists.")?;
        m["segments"] = Value::Array(self.rows("SELECT speaker,start,end,text FROM segments WHERE meeting=?1 ORDER BY start", [id])?);
        Ok(m)
    }
    pub fn save_meeting(&self, id: &str, title: &str, notes: &str, summary: &str) -> Res<()> {
        self.exec("UPDATE meetings SET title=?2, notes=?3, summary=?4 WHERE id=?1", params![id, title, notes, summary]).map(|_| ())
    }

    // ---- moving to another computer
    pub fn export(&self) -> Res<Value> {
        Ok(json!({"kontho": 1, "dictionary": self.rows("SELECT phrase,replacement,starred FROM dictionary", [])?, "snippets": self.rows("SELECT trigger,body FROM snippets", [])?, "notes": self.rows("SELECT body,pinned FROM notes", [])?}))
    }
    /// Adds what is new; what is already there stays as it is.
    pub fn import(&self, v: &Value) -> Res<usize> {
        if v["kontho"] != 1 { return Err("That isn’t a Kontho backup.".into()); }
        let (mut n, list) = (0, |k: &str| v[k].as_array().cloned().unwrap_or_default());
        for x in list("dictionary") { n += self.save_word(None, x["phrase"].as_str().unwrap_or(""), x["replacement"].as_str(), "manual").is_ok() as usize; }
        for x in list("snippets") { n += self.save_snippet(None, x["trigger"].as_str().unwrap_or(""), x["body"].as_str().unwrap_or("")).is_ok() as usize; }
        let have: std::collections::HashSet<String> = self.notes()?.iter().filter_map(|x| x["body"].as_str().map(Into::into)).collect();
        for x in list("notes") { if let Some(b) = x["body"].as_str() { if !b.trim().is_empty() && !have.contains(b) { self.save_note(None, b, x["pinned"] == 1)?; n += 1; } } }
        Ok(n)
    }

    // ---- insights
    pub fn insights(&self) -> Res<Value> {
        let total = self.rows("SELECT COALESCE(SUM(words),0) words, COALESCE(SUM(seconds),0.0) seconds, COALESCE(SUM(count),0) count, COALESCE(SUM(fixes),0) fixes FROM usage", [])?.pop();
        let days = self.rows("SELECT day, SUM(words) words FROM usage GROUP BY day ORDER BY day", [])?;
        let apps = self.rows("SELECT app, SUM(words) words FROM usage GROUP BY app ORDER BY words DESC LIMIT 6", [])?;
        let set: std::collections::HashSet<String> = days.iter().filter_map(|d| d["day"].as_str().map(Into::into)).collect();
        let mut d = chrono::Local::now().date_naive();
        if !set.contains(&d.to_string()) { d -= chrono::Duration::days(1); } // today is not over yet
        let mut streak = 0;
        while set.contains(&d.to_string()) { streak += 1; d -= chrono::Duration::days(1); }
        let langs = self.rows("SELECT lang, SUM(words) words FROM history GROUP BY lang ORDER BY words DESC LIMIT 6", [])?;
        Ok(json!({"total": total, "days": days, "apps": apps, "streak": streak, "langs": langs}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn settings_come_up_to_date() {
        let old: Settings = serde_json::from_value(upgrade(json!({"rev": 4, "clipImages": true, "saveAudio": true, "theme": "dark"}))).unwrap();
        assert_eq!((old.rev, old.clip_images, old.save_audio, old.theme.as_str(), old.accent.as_str(), old.bar_look.as_str(), old.bar_place.as_str()), (5, false, false, "dark", "ocean", "wave", "bottom"));
        let chosen: Settings = serde_json::from_value(upgrade(json!({"rev": 5, "clipImages": true, "saveAudio": true}))).unwrap();
        assert!(chosen.clip_images && chosen.save_audio);
        let fresh = Settings::default(); assert!(!fresh.clip_images && !fresh.save_audio && fresh.rev == 5);
    }
    /// What the app shows and what is published must be the same policy.
    #[test] fn privacy_policy_is_the_same_everywhere() {
        let (ui, md) = (include_str!("../../ui/hub.js"), include_str!("../../PRIVACY.md"));
        let block = &ui[ui.find("const POLICY = [").unwrap()..]; let block = &block[..block.find("\n];").or_else(|| block.find("\r\n];")).unwrap()];
        let lines: Vec<&str> = block.split('\'').skip(1).step_by(2).collect();
        assert!(lines.len() > 12); for l in lines { assert!(md.contains(l), "not in PRIVACY.md: {l}"); }
    }
    #[test] fn backup_round_trip_and_speakers() {
        let d = |n: &str| std::env::temp_dir().join(format!("{n}-{}", new_id()));
        let (da, db) = (d("a"), d("b"));
        let (a, b) = (Store::open(&da).unwrap(), Store::open(&db).unwrap());
        a.save_word(None, "Confo", Some("Kontho"), "manual").unwrap(); a.save_snippet(None, "sig", "Best,\nT").unwrap(); a.save_note(None, "note", true).unwrap();
        let x: Value = serde_json::from_str(&a.export().unwrap().to_string()).unwrap();
        assert_eq!((b.import(&x).unwrap(), b.import(&x).unwrap()), (3, 0));
        assert_eq!(b.dictionary().unwrap()[0]["replacement"], "Kontho");
        assert!(b.import(&json!({})).is_err());
        let m = a.new_meeting("m").unwrap();
        let s = a.add_segment(&m, "Speaker 1", 0.0, 1.0, "hi").unwrap();
        a.set_speaker(s, "Speaker 2").unwrap();
        assert_eq!(a.rename_speaker(&m, "Speaker 2", " Mira ").unwrap(), 1);
        assert_eq!(a.meeting(&m).unwrap()["segments"][0]["speaker"], "Mira");
        assert!(a.slides_dir("../x").is_err());
        // settings saved by an older version still load, with new fields at their defaults
        a.db.lock().execute("INSERT INTO settings(id,json) VALUES(1,?1)", [r#"{"onboarded":true,"llmUrl":"http://127.0.0.1:11434/v1","shortcuts":{"dictate":"Ctrl+F9"}}"#]).unwrap();
        let s = a.settings();
        assert!(s.onboarded && s.clip_on && s.shortcuts["dictate"] == "Ctrl+F9" && s.shortcuts["clipboard"] == default_shortcuts()["clipboard"]);
        drop((a, b)); for x in [da, db] { std::fs::remove_dir_all(x).unwrap(); }
    }
}
