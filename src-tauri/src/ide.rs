//! File names in code editors: "at main dot rs" becomes @main.rs when the open project has such a file.
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

#[cfg(not(target_os = "macos"))]
const EDITORS: &[(&str, &str)] = &[("code.exe", "Code"), ("cursor.exe", "Cursor"), ("windsurf.exe", "Windsurf"), ("antigravity.exe", "Antigravity"), ("code - insiders.exe", "Code - Insiders"), ("vscodium.exe", "VSCodium"), ("trae.exe", "Trae"), ("kiro.exe", "Kiro")];
#[cfg(target_os = "macos")]
const EDITORS: &[(&str, &str)] = &[("visual studio code", "Code"), ("cursor", "Cursor"), ("windsurf", "Windsurf"), ("antigravity", "Antigravity"), ("visual studio code - insiders", "Code - Insiders"), ("vscodium", "VSCodium"), ("trae", "Trae"), ("kiro", "Kiro")];
/// Where the editors keep their settings
fn settings() -> Option<PathBuf> { if cfg!(target_os = "macos") { Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")) } else { Some(PathBuf::from(std::env::var_os("APPDATA")?)) } }
type Cache = Option<(PathBuf, Instant, Vec<String>)>;
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

pub fn is_editor(exe: &str) -> bool { EDITORS.iter().any(|x| x.0 == exe) }

fn from_uri(u: &str) -> Option<PathBuf> {
    let p = u.strip_prefix(if cfg!(windows) { "file:///" } else { "file://" })?;
    let mut o = vec![];
    let mut b = p.bytes();
    while let Some(c) = b.next() { if c == b'%' { let h = [b.next()?, b.next()?]; o.push(u8::from_str_radix(std::str::from_utf8(&h).ok()?, 16).ok()?) } else { o.push(c) } }
    let p = String::from_utf8(o).ok()?;
    Some(PathBuf::from(if cfg!(windows) { p.replace('/', "\\") } else { p }))
}
/// The editor's own list of recent folders, matched with the folder name in its window title.
fn project(exe: &str, title: &str) -> Option<PathBuf> {
    let app = EDITORS.iter().find(|x| x.0 == exe)?.1;
    let f = settings()?.join(app).join("User/globalStorage/storage.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(f).ok()?).ok()?;
    let mut dirs: Vec<PathBuf> = v["profileAssociations"]["workspaces"].as_object().into_iter().flatten().filter_map(|(k, _)| from_uri(k)).collect();
    dirs.extend(v["backupWorkspaces"]["folders"].as_array().into_iter().flatten().filter_map(|x| from_uri(x["folderUri"].as_str()?)));
    pick(dirs, title)
}
fn pick(dirs: Vec<PathBuf>, title: &str) -> Option<PathBuf> {
    let parts: Vec<String> = (if cfg!(target_os = "macos") { title.replace(" — ", " - ") } else { title.to_string() }).split(" - ").map(|x| x.trim().trim_end_matches(" (Workspace)").to_lowercase()).collect();
    dirs.into_iter().filter(|d| d.file_name().is_some_and(|n| parts.contains(&n.to_string_lossy().to_lowercase())) && d.is_dir()).last()
}
fn files(root: &Path) -> Vec<String> {
    let (mut v, mut todo, t) = (vec![], vec![(root.to_path_buf(), 0)], Instant::now());
    while let Some((d, depth)) = todo.pop() {
        if v.len() > 20_000 || t.elapsed() > Duration::from_millis(800) { break }
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            let Ok(ty) = f.file_type() else { continue };
            if ty.is_dir() { if depth < 12 && !n.starts_with('.') && !matches!(n.as_str(), "node_modules" | "target" | "dist" | "build" | "out" | "vendor" | "venv" | "__pycache__" | "bin" | "obj") { todo.push((f.path(), depth + 1)) } }
            else if ty.is_file() { v.push(n) }
        }
    }
    v.sort(); v.dedup();
    v
}
/// File names of the project in front. Empty if this is not an editor or the project is unknown.
pub fn names(exe: &str, title: &str) -> Vec<String> {
    if !is_editor(exe) { return vec![]; }
    let Some(p) = project(exe, title) else { return vec![] };
    let mut c = CACHE.lock();
    if let Some((d, t, f)) = &*c { if *d == p && t.elapsed() < Duration::from_secs(60) { return f.clone(); } }
    let f = files(&p);
    *c = Some((p, Instant::now(), f.clone()));
    f
}

fn squash(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }
/// How an extension sounds: "t s x", "java script".
fn ext(s: &str) -> String { match squash(s).as_str() { "javascript" => "js".into(), "typescript" => "ts".into(), "python" => "py".into(), "rust" => "rs".into(), "markdown" => "md".into(), "jason" => "json".into(), x => x.into() } }

pub fn tag(text: &str, files: &[String]) -> String {
    if files.is_empty() { return text.into(); }
    let w: Vec<&str> = text.split(' ').collect();
    let known: Vec<(String, String, &String)> = files.iter().filter_map(|f| { let (a, b) = f.rsplit_once('.')?; Some((squash(a), b.to_lowercase(), f)) }).collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    'word: while i < w.len() {
        // Try the longest name first: up to five words, then "dot" or a point, then up to three words of extension.
        for n in (1..=9.min(w.len() - i)).rev() {
            let s = w[i..i + n].join(" ");
            let core = s.trim_end_matches([',', '.', '!', '?', ':', ';']);
            let lower = core.to_lowercase();
            let Some((stem, e)) = lower.rfind(" dot ").map(|k| (&core[..k], &core[k + 5..])).or_else(|| core.rfind('.').map(|k| (&core[..k], &core[k + 1..]))) else { continue };
            if stem.split(' ').count() > 5 || e.split(' ').count() > 3 { continue }
            let (mut stem, mut at) = (stem, false);
            for p in ["at ", "tag ", "At ", "Tag ", "@"] { if let Some(r) = stem.strip_prefix(p) { stem = r; at = true; } }
            let (a, b) = (squash(&stem.to_lowercase().replace("underscore", "").replace("dash", "").replace(" dot ", " ")), ext(e));
            if a.is_empty() { continue }
            if let Some((_, _, f)) = known.iter().find(|k| k.0 == a && k.1 == b) {
                out.push(format!("{}{f}{}", if at { "@" } else { "" }, &s[core.len()..]));
                i += n;
                continue 'word;
            }
        }
        out.push(w[i].into());
        i += 1;
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn file_names() {
        let f: Vec<String> = ["main.rs", "hub.js", "user_profile.tsx", "README.md", "vite.config.ts"].map(Into::into).into();
        let t = |s| tag(s, &f);
        assert_eq!(t("Look at main dot rs, please."), "Look @main.rs, please.");
        assert_eq!(t("Fix the bug in hub.js."), "Fix the bug in hub.js.");
        assert_eq!(t("Open user profile dot T S X and read me dot md"), "Open user_profile.tsx and README.md");
        assert_eq!(t("Tag user underscore profile.tsx"), "@user_profile.tsx");
        assert_eq!(t("Change vite config dot ts"), "Change vite.config.ts");
        for s in ["The dot com era.", "Version 3.5 is out.", "At noon. We leave.", ""] { assert_eq!(t(s), s); }
    }
    #[test] fn finds_the_project() {
        if cfg!(windows) { assert_eq!(from_uri("file:///c%3A/Users/a%20b/x"), Some(PathBuf::from("c:\\Users\\a b\\x"))); } else { assert_eq!(from_uri("file:///Users/a%20b/x"), Some(PathBuf::from("/Users/a b/x"))); }
        let d = std::env::temp_dir().join("Kontho-Ide-Test"); std::fs::create_dir_all(d.join("node_modules")).unwrap();
        std::fs::write(d.join("a.rs"), "").unwrap(); std::fs::write(d.join("node_modules/b.js"), "").unwrap();
        assert_eq!(pick(vec![d.clone()], "a.rs - kontho-ide-test - Visual Studio Code"), Some(d.clone()));
        assert_eq!(files(&d), ["a.rs"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
