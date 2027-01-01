//! What the Windows and the Mac side share: the rules for shortcuts, the forms text and files take on the clipboard, dry runs.
use parking_lot::{Mutex, RwLock};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::*};
use std::sync::{mpsc::Sender, LazyLock, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Hot { Start(Mode), Switch(Mode), Stop, Cancel, Action(String), Captured(String) }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode { Hold, HandsFree, Command }

/// What the controller is doing, for the hook: 0 idle, 1 held key, 2 hands-free.
pub static ACTIVE: AtomicU8 = AtomicU8::new(0);
pub(crate) static MOUSE: AtomicU32 = AtomicU32::new(0);
pub(crate) static BINDINGS: RwLock<Vec<(String, BTreeSet<u16>)>> = RwLock::new(vec![]);
pub(crate) static TX: OnceLock<Sender<Hot>> = OnceLock::new();
pub(crate) static CAPTURING: AtomicBool = AtomicBool::new(false);
pub(crate) static KEYS: LazyLock<Mutex<Keys>> = LazyLock::new(|| Mutex::new(Keys::default()));

#[derive(Default)]
pub(crate) struct Keys { pub down: BTreeMap<u16, Instant>, swallowed: BTreeSet<u16>, pub captured: BTreeSet<u16>, hold: Option<(BTreeSet<u16>, Instant)>, tap: Option<Instant>, ended: Option<Instant> }
/// A key that is really held repeats many times a second. One that has been silent for this long lost its key-up, or is stuck.
const STALE: Duration = Duration::from_millis(1500);

pub(crate) const CTRL: u16 = 0x11; pub(crate) const SHIFT: u16 = 0x10; pub(crate) const ALT: u16 = 0x12; pub(crate) const WIN: u16 = 0x5B; pub(crate) const ESC: u16 = 0x1B;
/// The Fn (globe) key of a Mac. Windows never sees such a key; 0x1FF is not a number it uses.
pub(crate) const FN: u16 = 0x1FF;
pub(crate) fn is_mod(vk: u16) -> bool { matches!(vk, CTRL | SHIFT | ALT | WIN | FN) }

/// Inside, a Mac's keys carry the numbers of the matching Windows keys, so that there is one set of rules. Only the names differ.
const MODS: usize = if cfg!(target_os = "macos") { 5 } else { 4 };
#[cfg(not(target_os = "macos"))]
pub(crate) const NAMED: &[(u16, &str)] = &[(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win"), (0x20, "Space"), (0x0D, "Enter"), (0x09, "Tab"), (0x14, "CapsLock"),
    (0x2D, "Insert"), (0x2E, "Delete"), (0x24, "Home"), (0x23, "End"), (0x21, "PageUp"), (0x22, "PageDown"), (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"),
    (0x91, "ScrollLock"), (0x13, "Pause"), (0xC0, "`"), (0xBD, "-"), (0xBB, "="), (0xDB, "["), (0xDD, "]"), (0xDC, "\\"), (0xBA, ";"), (0xDE, "'"), (0xBC, ","), (0xBE, "."), (0xBF, "/")];
#[cfg(target_os = "macos")]
pub(crate) const NAMED: &[(u16, &str)] = &[(FN, "Fn"), (CTRL, "Ctrl"), (ALT, "Option"), (SHIFT, "Shift"), (WIN, "Cmd"), (0x20, "Space"), (0x0D, "Return"), (0x08, "Backspace"), (0x09, "Tab"),
    (0x2E, "Delete"), (0x24, "Home"), (0x23, "End"), (0x21, "PageUp"), (0x22, "PageDown"), (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"),
    (0xC0, "`"), (0xBD, "-"), (0xBB, "="), (0xDB, "["), (0xDD, "]"), (0xDC, "\\"), (0xBA, ";"), (0xDE, "'"), (0xBC, ","), (0xBE, "."), (0xBF, "/"),
    (ALT, "Alt"), (WIN, "Win"), (0x0D, "Enter")]; // the last ones: a backup made on Windows
pub(crate) fn key_name(vk: u16) -> String {
    if let Some(n) = NAMED.iter().find(|n| n.0 == vk) { return n.1.into(); }
    match vk { 0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(), 0x70..=0x87 => format!("F{}", vk - 0x6F), 0x60..=0x69 => format!("Num{}", vk - 0x60), _ => format!("Key{vk}") }
}
pub(crate) fn key_code(n: &str) -> Option<u16> {
    if let Some(k) = NAMED.iter().find(|k| k.1.eq_ignore_ascii_case(n)) { return Some(k.0); }
    let b = n.to_ascii_uppercase();
    if b.len() == 1 && b.as_bytes()[0].is_ascii_alphanumeric() { return Some(b.as_bytes()[0] as u16); }
    if let Some(x) = b.strip_prefix("NUM").and_then(|x| x.parse::<u16>().ok()) { return (x < 10).then_some(0x60 + x); }
    if let Some(x) = b.strip_prefix("KEY").and_then(|x| x.parse().ok()) { return Some(x); }
    b.strip_prefix('F').and_then(|x| x.parse::<u16>().ok()).filter(|x| (1..=24).contains(x)).map(|x| 0x6F + x)
}
pub fn parse(s: &str) -> Option<BTreeSet<u16>> { if s.is_empty() { return None; } s.split('+').map(key_code).collect() }
pub(crate) fn show(k: &BTreeSet<u16>) -> String {
    let mut v: Vec<u16> = k.iter().copied().collect();
    v.sort_by_key(|k| (NAMED[..MODS].iter().position(|n| n.0 == *k).unwrap_or(9), *k));
    v.into_iter().map(key_name).collect::<Vec<_>>().join("+")
}

pub(crate) fn keep_bindings(m: &BTreeMap<String, String>, mouse: &str) {
    *BINDINGS.write() = m.iter().filter_map(|(a, s)| Some((a.clone(), parse(s)?))).collect();
    MOUSE.store(match mouse { "middle" => 1, "back" => 2, "forward" => 3, _ => 0 }, Relaxed);
}
pub fn capture_shortcut(on: bool) { KEYS.lock().captured.clear(); CAPTURING.store(on, Relaxed); }
pub(crate) fn send(h: Hot) { if let Some(t) = TX.get() { let _ = t.send(h); } }

/// The decision for one key event. Returns true if the key must not reach other apps. Free of system calls for testing.
pub(crate) fn on_key(k: &mut Keys, vk: u16, down: bool, active: u8, bindings: &[(String, BTreeSet<u16>)], now: Instant, held: impl Fn(u16) -> bool, mut out: impl FnMut(Hot)) -> bool {
    if !down {
        k.down.remove(&vk);
        if let Some((keys, since)) = &k.hold {
            if keys.contains(&vk) {
                if now - *since < Duration::from_millis(280) { out(Hot::Cancel); k.tap = Some(now); } else { out(Hot::Stop) }
                k.hold = None;
            }
        }
        return k.swallowed.remove(&vk);
    }
    if let Some(t) = k.down.get_mut(&vk) { *t = now; return k.swallowed.contains(&vk); } // auto-repeat
    // Key-ups can get lost (lock screen, admin prompts): forget keys that the system says are not held.
    let sw = k.swallowed.clone();
    k.down.retain(|d, seen| if sw.contains(d) { now - *seen < STALE } else { held(*d) });
    let still = &k.down;
    k.swallowed.retain(|d| still.contains_key(d));
    k.down.insert(vk, now);
    // A stuck key, or a device that claims to hold one, must not disable every shortcut.
    let keys: BTreeSet<u16> = k.down.iter().filter(|(d, seen)| is_mod(**d) || now - **seen < STALE).map(|x| *x.0).collect();
    if vk == ESC && active != 0 { k.hold = None; k.swallowed.insert(vk); out(Hot::Cancel); return true; }

    let hit = bindings.iter().find(|b| b.1 == keys).map(|b| b.0.as_str());
    let swallow = match hit {
        Some("dictate") => {
            if active == 2 { k.ended = Some(now); out(Hot::Stop) }
            else if k.tap.take().is_some_and(|t| now - t < Duration::from_millis(450)) { out(Hot::Start(Mode::HandsFree)) }
            else { k.ended = None; k.hold = Some((keys.clone(), now)); out(Hot::Start(Mode::Hold)) }
            true
        }
        // Pressing Ctrl+Win+Space to finish passes through Ctrl+Win, which has already finished it: do not start again.
        Some("handsFree") => { if k.ended.take().is_some_and(|t| now - t < STALE) {} else if active == 2 { out(Hot::Stop) } else if k.hold.take().is_some() { out(Hot::Switch(Mode::HandsFree)) } else { out(Hot::Start(Mode::HandsFree)) } true }
        Some("command") => { let sw = k.hold.is_some(); k.hold = Some((keys.clone(), now)); out(if sw { Hot::Switch(Mode::Command) } else { Hot::Start(Mode::Command) }); true }
        Some(a) => { if k.hold.take().is_some() { out(Hot::Cancel) } out(Hot::Action(a.into())); true }
        None => { if k.hold.is_some() && !bindings.iter().any(|b| b.1.is_superset(&keys)) { k.hold = None; out(Hot::Cancel) } false } // e.g. Ctrl+Win+Left
    };
    if swallow && !is_mod(vk) { k.swallowed.insert(vk); return true; }
    if swallow { out(Hot::Captured(String::new())) } // "a modifier shortcut fired": the caller masks the Start menu
    false
}

/// Play key presses through the same code as the real keyboard (tests only): "Ctrl+Win 900, Ctrl+Win+Space 100".
pub fn rehearse(script: &str) {
    for part in script.split(',') {
        let (keys, ms) = part.trim().split_once(' ').unwrap_or((part.trim(), "100"));
        let keys: Vec<u16> = keys.split('+').filter_map(key_code).collect();
        let one = |vk: u16, down: bool| {
            let mut k = KEYS.lock();
            on_key(&mut k, vk, down, ACTIVE.load(Relaxed), &BINDINGS.read(), Instant::now(), |_| true, |h| if h != Hot::Captured(String::new()) { send(h) });
        };
        for k in &keys { one(*k, true); std::thread::sleep(Duration::from_millis(35)); }
        std::thread::sleep(Duration::from_millis(ms.parse().unwrap_or(100)));
        for k in keys.iter().rev() { one(*k, false); std::thread::sleep(Duration::from_millis(15)); }
    }
}

// ---- clipboard
pub(crate) const TEXT: u32 = 13;
/// A clipboard format: a number Windows defines, or a name apps agreed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format { Id(u32), Named(&'static str) }
pub fn utf16(t: &str) -> Vec<u8> { t.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
pub fn from_utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u).replace("\r\n", "\n")
}
/// A list of files as Explorer copies it (CF_HDROP).
pub fn file_list<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<u8> {
    let mut o: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    for p in paths { o.extend(p.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)) }
    o.extend([0, 0]);
    o
}
pub fn parse_file_list(b: &[u8]) -> Vec<String> {
    let u32at = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let (Some(start), Some(wide)) = (u32at(0), u32at(16)) else { return vec![] };
    if wide == 0 { return vec![]; }
    let u: Vec<u16> = b.get(start as usize..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    u.split(|c| *c == 0).take_while(|x| !x.is_empty()).map(String::from_utf16_lossy).collect()
}

// ---- dry runs
/// Tests keep the windows of the app off the screen, unless they want to look at them.
/// Test hook: the file that the user "chose".
pub fn fake_choice() -> Option<std::path::PathBuf> { std::env::var_os("KONTHO_FAKE_FILE").map(Into::into) }
pub fn on_screen() -> bool { dry().is_none() || std::env::var_os("KONTHO_SHOW").is_some() }
/// A dry run does not listen to the real keyboard, unless KONTHO_LISTEN asks for it: to test the listener inside the whole app.
pub(crate) fn deaf() -> bool { dry().is_some() && std::env::var_os("KONTHO_LISTEN").is_none() }
/// Dry run (KONTHO_DRY, for tests): no key presses, no clipboard, no hooks. Its value stands in for the selected text.
pub fn dry() -> Option<String> { std::env::var("KONTHO_DRY").ok() }

/// Tests only: typing fails for as long as this file exists.
pub(crate) fn stuck() -> bool { std::env::var_os("KONTHO_FAKE_STUCK").is_some_and(|p| std::path::Path::new(&p).exists()) }

// ---- the app in front
#[derive(Clone, Debug, Default)]
pub struct Front { pub exe: String, pub title: String, pub center: (i32, i32), pub hwnd: isize }
/// Which of the user's writing styles fits this window.
pub fn category(f: &Front, map: &BTreeMap<String, String>) -> String {
    if let Some(c) = map.get(&f.exe) { return c.clone(); }
    let t = f.title.to_lowercase();
    let browser = BROWSERS.contains(&f.exe.as_str());
    let has = |x: &[&str]| browser && x.iter().any(|x| t.contains(x));
    if has(&["gmail", "outlook", "proton mail", "yahoo mail"]) { "email" }
    else if has(&["whatsapp", "messenger", "telegram", "discord", "instagram"]) { "personal" }
    else if has(&["slack", "microsoft teams", "google docs", "notion", "linear", "jira", "linkedin"]) { "work" }
    else { "other" }.into()
}
#[cfg(not(target_os = "macos"))]
pub const BROWSERS: &[&str] = &["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe", "zen.exe"];
#[cfg(target_os = "macos")]
pub const BROWSERS: &[&str] = &["safari", "google chrome", "microsoft edge", "firefox", "brave browser", "opera", "vivaldi", "arc", "zen", "chromium", "orion", "dia"];

#[cfg(test)]
mod tests {
    use super::*;
    struct T { k: Keys, b: Vec<(String, BTreeSet<u16>)>, t: Instant, active: u8, out: Vec<Hot> }
    const WINDOWS: &[(&str, &str)] = &[("dictate", "Ctrl+Win"), ("handsFree", "Ctrl+Win+Space"), ("command", "Ctrl+Alt+Win"), ("pasteLast", "Alt+Shift+Z"), ("polish", "Alt+Win+1"), ("clipboard", "Alt+Win+V")];
    fn keys(l: &[(&str, &str)]) -> Vec<(String, BTreeSet<u16>)> { l.iter().map(|(a, s)| (a.to_string(), parse(s).unwrap())).collect() }
    impl T {
        fn new() -> T { T { k: Keys::default(), b: keys(WINDOWS), t: Instant::now(), active: 0, out: vec![] } }
        fn key(&mut self, vk: u16, down: bool, ms: u64) -> bool {
            self.t += Duration::from_millis(ms);
            let mut o = vec![];
            let r = on_key(&mut self.k, vk, down, self.active, &self.b, self.t, |_| true, |h| if h != Hot::Captured(String::new()) { o.push(h) });
            for h in &o { self.active = match h { Hot::Start(Mode::HandsFree) | Hot::Switch(Mode::HandsFree) => 2, Hot::Start(_) | Hot::Switch(_) => 1, Hot::Stop | Hot::Cancel => 0, _ => self.active } }
            self.out.extend(o);
            r
        }
    }
    use Hot::*; use Mode::*;
    #[test] fn hold_to_talk() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10); t.key(WIN, true, 500); t.key(WIN, false, 900); t.key(CTRL, false, 5);
        assert_eq!(t.out, [Start(Hold), Stop]);
    }
    #[test] fn long_hold_with_key_repeat() {
        let mut t = T::new();
        t.key(CTRL, true, 0);
        for _ in 0..400 { t.key(WIN, true, 30); }
        t.key(WIN, false, 5); t.key(CTRL, false, 20);
        assert_eq!(t.out, [Start(Hold), Stop]);
    }
    #[test] fn double_tap_is_hands_free() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10); t.key(WIN, false, 80); t.key(WIN, true, 120); t.key(WIN, false, 80); t.key(CTRL, false, 5);
        assert_eq!(t.out, [Start(Hold), Cancel, Start(HandsFree)]);
        t.key(CTRL, true, 3000); t.key(WIN, true, 10);
        assert_eq!(t.out.last(), Some(&Stop));
    }
    #[test] fn space_makes_it_hands_free_and_is_not_typed() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10);
        assert!(t.key(0x20, true, 300)); assert!(t.key(0x20, true, 30)); assert!(t.key(0x20, false, 30));
        t.key(WIN, false, 10); t.key(CTRL, false, 10);
        assert_eq!(t.out, [Start(Hold), Switch(HandsFree)]);
        assert!(!t.key(0x20, true, 100)); // an ordinary space again
    }
    #[test] fn finishing_with_the_hands_free_keys_does_not_start_again() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10); t.key(0x20, true, 100); t.key(0x20, false, 50); t.key(WIN, false, 10); t.key(CTRL, false, 10);
        t.key(CTRL, true, 4000); t.key(WIN, true, 10); assert!(t.key(0x20, true, 300)); t.key(0x20, false, 50); t.key(WIN, false, 10); t.key(CTRL, false, 10);
        assert_eq!(t.out, [Start(Hold), Switch(HandsFree), Stop]);
        t.key(CTRL, true, 300); t.key(WIN, true, 10); t.key(0x20, true, 100); // and it works the next time
        assert_eq!(t.out[3..], [Start(Hold), Switch(HandsFree)]);
    }
    #[test] fn a_stuck_key_does_not_disable_the_shortcuts() {
        let mut t = T::new();
        t.key(0x41, true, 0); // its key-up never comes, and Windows says it is still held
        t.key(CTRL, true, 3000); t.key(WIN, true, 10);
        assert_eq!(t.out, [Start(Hold)]);
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10); t.key(0x20, true, 50); t.key(WIN, false, 50); t.key(CTRL, false, 10); // Space stays "down"
        t.active = 0;
        t.key(CTRL, true, 5000); t.key(WIN, true, 10);
        assert_eq!(t.out.last(), Some(&Start(Hold)));
    }
    #[test] fn either_order() {
        let mut t = T::new();
        t.key(WIN, true, 0); t.key(CTRL, true, 200); t.key(CTRL, false, 900); t.key(WIN, false, 10);
        assert_eq!(t.out, [Start(Hold), Stop]);
    }
    #[test] fn other_combinations_pass_through() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(WIN, true, 10);
        assert!(!t.key(0x25, true, 50)); // Ctrl+Win+Left switches desktops
        assert_eq!(t.out, [Start(Hold), Cancel]);
        let mut t = T::new();
        t.key(CTRL, true, 0); assert!(!t.key(0x56, true, 10));
        assert!(t.out.is_empty());
    }
    #[test] fn command_and_escape() {
        let mut t = T::new();
        t.key(CTRL, true, 0); t.key(ALT, true, 10); t.key(WIN, true, 10); 
        assert_eq!(t.out, [Start(Command)]);
        assert!(t.key(ESC, true, 500));
        assert_eq!(t.out.last(), Some(&Cancel));
        t.key(ESC, false, 5); t.key(WIN, false, 5); t.key(ALT, false, 5); t.key(CTRL, false, 5);
        assert!(!t.key(ESC, true, 500)); // Escape is only ours while recording
    }
    #[test] fn paste_last() {
        let mut t = T::new();
        t.key(ALT, true, 0); t.key(SHIFT, true, 5); assert!(t.key(0x5A, true, 5));
        assert_eq!(t.out, [Action("pasteLast".into())]);
    }
    /// One key alone, as on a Mac.
    #[test] fn a_single_modifier() {
        let mac = || T { b: vec![("command".into(), [CTRL, FN].into()), ("dictate".into(), [FN].into()), ("handsFree".into(), [FN, 0x20].into())], ..T::new() };
        let mut t = mac(); t.key(FN, true, 0); t.key(FN, false, 1200);
        assert_eq!(t.out, [Start(Hold), Stop]);
        let mut t = mac(); t.key(FN, true, 0); t.key(FN, false, 90); t.key(FN, true, 150); t.key(FN, false, 90);
        assert_eq!(t.out, [Start(Hold), Cancel, Start(HandsFree)]);
        t.key(FN, true, 3000); t.key(FN, false, 90);
        assert_eq!(t.out.last(), Some(&Stop));
        let mut t = mac(); t.key(FN, true, 0); assert!(!t.key(0x25, true, 50)); t.key(0x25, false, 30); t.key(FN, false, 50); // Fn+Left is Home
        assert_eq!(t.out, [Start(Hold), Cancel]);
        let mut t = mac(); t.key(FN, true, 0); assert!(t.key(0x20, true, 300)); t.key(0x20, false, 30); t.key(FN, false, 10);
        assert_eq!(t.out, [Start(Hold), Switch(HandsFree)]);
        let mut t = mac(); t.key(CTRL, true, 0); t.key(FN, true, 40); t.key(FN, false, 900); t.key(CTRL, false, 10);
        assert_eq!(t.out, [Start(Command), Stop]);
    }
    #[test] fn file_lists() {
        let f = ["C:\\a b\\ছবি.png", "D:\\x"];
        assert_eq!(parse_file_list(&file_list(f.into_iter())), f);
        assert!(parse_file_list(&[1, 2, 3]).is_empty());
    }
    #[test] fn names_round_trip() { for s in crate::store::default_shortcuts().values().chain([&"Ctrl+F13".to_string(), &"Shift+Num5".to_string()]) { let k = parse(s).unwrap(); assert_eq!(parse(&show(&k)), Some(k)); } }
}
