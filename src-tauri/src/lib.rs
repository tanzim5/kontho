mod app;
mod asr;
mod audio;
mod bar;
mod cal;
mod clip;
mod common;
mod diar;
mod fetch;
mod field;
mod ide;
mod llm;
mod ramble;
mod slides;
mod store;
mod text;
#[cfg(not(target_os = "macos"))]
mod win;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod win;
#[cfg(target_os = "macos")]
mod mac_sound;

/// A short diary for finding out what went wrong: when things started, stopped or failed. Never what was said or typed.
static LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
pub fn log(t: &str) {
    use std::io::Write;
    let Some(p) = LOG.get() else { return };
    if std::fs::metadata(p).is_ok_and(|m| m.len() > 400_000) { let _ = std::fs::rename(p, p.with_extension("old.log")); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = writeln!(f, "{} {t}", chrono::Local::now().format("%m-%d %H:%M:%S%.3f")); }
}

pub fn run() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).is_some_and(|x| x == "--llm-worker") { return llm::worker_main(a.get(2).map_or("", |x| x), a.get(3).map_or("0", |x| x)); }
    app::run()
}
