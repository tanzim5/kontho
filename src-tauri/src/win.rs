//! Everything Windows-specific: global shortcuts, typing into other apps, and knowing which app is in front.
use crate::store::Res;
use parking_lot::{Mutex, RwLock};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::*};
use std::sync::{mpsc::Sender, LazyLock, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::{DataExchange::*, Memory::*, Threading::*};
use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

/// Marks our own synthetic key presses so that the hook ignores them.
const OURS: usize = 0x4B4F_4E54;

#[derive(Debug, Clone, PartialEq)]
pub enum Hot { Start(Mode), Switch(Mode), Stop, Cancel, Action(String), Captured(String) }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode { Hold, HandsFree, Command }

/// What the controller is doing, for the hook: 0 idle, 1 held key, 2 hands-free.
pub static ACTIVE: AtomicU8 = AtomicU8::new(0);
static MOUSE: AtomicU32 = AtomicU32::new(0);
static BINDINGS: RwLock<Vec<(String, BTreeSet<u16>)>> = RwLock::new(vec![]);
static TX: OnceLock<Sender<Hot>> = OnceLock::new();
static CAPTURING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Kontho's own marked key presses that came back through the hook: proof that it is alive.
static SEEN: AtomicU32 = AtomicU32::new(0);
static KEYS: LazyLock<Mutex<Keys>> = LazyLock::new(|| Mutex::new(Keys::default()));

#[derive(Default)]
struct Keys { down: BTreeMap<u16, Instant>, swallowed: BTreeSet<u16>, captured: BTreeSet<u16>, hold: Option<(BTreeSet<u16>, Instant)>, tap: Option<Instant>, ended: Option<Instant> }
/// A key that is really held repeats many times a second. One that has been silent for this long lost its key-up, or is stuck.
const STALE: Duration = Duration::from_millis(1500);

const CTRL: u16 = 0x11; const SHIFT: u16 = 0x10; const ALT: u16 = 0x12; const WIN: u16 = 0x5B; const ESC: u16 = 0x1B;
fn norm(vk: u16) -> u16 { match vk { 0xA0 | 0xA1 => SHIFT, 0xA2 | 0xA3 => CTRL, 0xA4 | 0xA5 => ALT, 0x5C => WIN, x => x } }
fn is_mod(vk: u16) -> bool { matches!(vk, CTRL | SHIFT | ALT | WIN) }

const NAMED: &[(u16, &str)] = &[(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win"), (0x20, "Space"), (0x0D, "Enter"), (0x09, "Tab"), (0x14, "CapsLock"),
    (0x2D, "Insert"), (0x2E, "Delete"), (0x24, "Home"), (0x23, "End"), (0x21, "PageUp"), (0x22, "PageDown"), (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"),
    (0x91, "ScrollLock"), (0x13, "Pause"), (0xC0, "`"), (0xBD, "-"), (0xBB, "="), (0xDB, "["), (0xDD, "]"), (0xDC, "\\"), (0xBA, ";"), (0xDE, "'"), (0xBC, ","), (0xBE, "."), (0xBF, "/")];
fn key_name(vk: u16) -> String {
    if let Some(n) = NAMED.iter().find(|n| n.0 == vk) { return n.1.into(); }
    match vk { 0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(), 0x70..=0x87 => format!("F{}", vk - 0x6F), 0x60..=0x69 => format!("Num{}", vk - 0x60), _ => format!("Key{vk}") }
}
fn key_code(n: &str) -> Option<u16> {
    if let Some(k) = NAMED.iter().find(|k| k.1.eq_ignore_ascii_case(n)) { return Some(k.0); }
    let b = n.to_ascii_uppercase();
    if b.len() == 1 && b.as_bytes()[0].is_ascii_alphanumeric() { return Some(b.as_bytes()[0] as u16); }
    if let Some(x) = b.strip_prefix("NUM").and_then(|x| x.parse::<u16>().ok()) { return (x < 10).then_some(0x60 + x); }
    if let Some(x) = b.strip_prefix("KEY").and_then(|x| x.parse().ok()) { return Some(x); }
    b.strip_prefix('F').and_then(|x| x.parse::<u16>().ok()).filter(|x| (1..=24).contains(x)).map(|x| 0x6F + x)
}
pub fn parse(s: &str) -> Option<BTreeSet<u16>> { if s.is_empty() { return None; } s.split('+').map(key_code).collect() }
fn show(k: &BTreeSet<u16>) -> String {
    let mut v: Vec<u16> = k.iter().copied().collect();
    v.sort_by_key(|k| (NAMED[..4].iter().position(|n| n.0 == *k).unwrap_or(9), *k));
    v.into_iter().map(key_name).collect::<Vec<_>>().join("+")
}

pub fn set_bindings(m: &BTreeMap<String, String>, mouse: &str) {
    *BINDINGS.write() = m.iter().filter_map(|(a, s)| Some((a.clone(), parse(s)?))).collect();
    MOUSE.store(match mouse { "middle" => 1, "back" => 2, "forward" => 3, _ => 0 }, Relaxed);
    let t = THREAD.load(Relaxed);
    if t != 0 { unsafe { let _ = PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0)); } }
}
pub fn capture_shortcut(on: bool) { KEYS.lock().captured.clear(); CAPTURING.store(on, Relaxed); }
fn send(h: Hot) { if let Some(t) = TX.get() { let _ = t.send(h); } }

/// The decision for one key event. Returns true if the key must not reach other apps. Free of Windows calls for testing.
fn on_key(k: &mut Keys, vk: u16, down: bool, active: u8, bindings: &[(String, BTreeSet<u16>)], now: Instant, held: impl Fn(u16) -> bool, mut out: impl FnMut(Hot)) -> bool {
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
    // Key-ups can get lost (lock screen, admin prompts): forget keys that Windows says are not held.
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

unsafe extern "system" fn keyboard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ev = &*(lp.0 as *const KBDLLHOOKSTRUCT);
    if ev.dwExtraInfo == OURS { SEEN.fetch_add(1, Relaxed); }
    if code < 0 || ev.dwExtraInfo == OURS { return CallNextHookEx(None, code, wp, lp); }
    let (vk, down) = (norm(ev.vkCode as u16), matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
    let mut k = KEYS.lock();
    if CAPTURING.load(Relaxed) {
        if down { k.down.insert(vk, Instant::now()); k.captured.insert(vk); } else {
            k.down.remove(&vk);
            if k.down.is_empty() && !k.captured.is_empty() {
                let c = std::mem::take(&mut k.captured);
                CAPTURING.store(false, Relaxed);
                send(Hot::Captured(if c.len() == 1 && c.contains(&ESC) { String::new() } else { show(&c) }));
            }
        }
        return LRESULT(1);
    }
    let mut mask = false;
    let eat = on_key(&mut k, vk, down, ACTIVE.load(Relaxed), &BINDINGS.read(), Instant::now(), |v| GetAsyncKeyState(v as i32) < 0 || (v == WIN && GetAsyncKeyState(0x5C) < 0), |h| if h == Hot::Captured(String::new()) { mask = true } else { send(h) });
    drop(k);
    if mask || eat { tap_keys(&[0xE8]); } // an unassigned key, so releasing Win or Alt does not open Start or a menu
    if eat { LRESULT(1) } else { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let ev = &*(lp.0 as *const MSLLHOOKSTRUCT);
        let x = ev.mouseData >> 16;
        let (b, down) = match wp.0 as u32 { WM_MBUTTONDOWN => (1, true), WM_MBUTTONUP => (1, false), WM_XBUTTONDOWN => (1 + x, true), WM_XBUTTONUP => (1 + x, false), _ => (0, false) };
        if b != 0 && b == MOUSE.load(Relaxed) {
            let active = ACTIVE.load(Relaxed);
            if down { send(if active == 2 { Hot::Stop } else { Hot::Start(Mode::Hold) }) } else if active != 2 { send(Hot::Stop) }
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

pub fn install(tx: Sender<Hot>) {
    let _ = TX.set(tx);
    if deaf() { return; }
    std::thread::spawn(|| unsafe {
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL); // Windows drops a listener that answers late
        let mut kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0);
        crate::log(&match &kb { Ok(_) => "shortcuts: listening".to_string(), Err(x) => format!("shortcuts: Windows refused the listener: {x}") });
        SetTimer(None, 0, 8000, None);
        let mut ms: Option<HHOOK> = None;
        let mut m = MSG::default();
        loop {
            // A mouse hook sees every movement, so it only exists while a mouse button is assigned.
            match (MOUSE.load(Relaxed) != 0, ms) {
                (true, None) => ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0).ok(),
                (false, Some(h)) => { let _ = UnhookWindowsHookEx(h); ms = None }
                _ => {}
            }
            if !GetMessageW(&mut m, None, 0, 0).as_bool() { break }
            // Windows removes a listener without a word if the PC was too busy for it once too often, and other programs can put
            // theirs in front. So it is renewed regularly, whenever no key is held.
            if m.message == WM_TIMER && KEYS.lock().down.is_empty() && !CAPTURING.load(Relaxed) {
                if let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0) {
                    if let Ok(old) = kb { if UnhookWindowsHookEx(old).is_err() { crate::log("shortcuts: Windows had dropped the listener; it is back") } }
                    kb = Ok(new);
                }
            }
        }
    });
}

/// Dictation has to keep up while something heavy (a render, a build) uses every core. Kontho rests nearly all the time, so
/// going first costs the others next to nothing. The AI writer's helper process stays at normal priority.
pub fn go_first() { unsafe { let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS); } }
/// Another dictation program that listens to the same keys. Both would type.
pub fn rival() -> Option<&'static str> {
    let mut ids = [0u32; 4096]; let mut got = 0;
    unsafe { windows::Win32::System::ProcessStatus::EnumProcesses(ids.as_mut_ptr(), std::mem::size_of_val(&ids) as u32, &mut got).ok()?; }
    ids[..got as usize / 4].iter().any(|p| exe_of(*p).to_lowercase().ends_with("wispr flow.exe")).then_some("Wispr Flow")
}
pub fn own_window_in_front() -> bool { let mut p = 0; unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut p)); } p == std::process::id() }
/// Does the listener hear keys? Sends an unassigned key that no program reacts to, and waits for it to come by.
pub fn hears_keys() -> bool {
    if deaf() { return true; }
    let n = SEEN.load(Relaxed);
    tap_keys(&[0xE8]);
    (0..50).any(|_| { std::thread::sleep(Duration::from_millis(10)); SEEN.load(Relaxed) != n })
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

// ---- synthetic input
fn key(vk: u16, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: OURS } } }
}
fn tap_keys(k: &[u16]) {
    let v: Vec<INPUT> = k.iter().map(|k| key(*k, false)).chain(k.iter().rev().map(|k| key(*k, true))).collect();
    unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32); }
}
/// Wait for the user to let go of the shortcut; a held Win or Alt would turn Ctrl+V into something else.
fn release_modifiers() {
    let mods = [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C];
    let t = Instant::now();
    loop {
        let held: Vec<u16> = mods.iter().copied().filter(|v| unsafe { GetAsyncKeyState(*v as i32) } < 0).collect();
        if held.is_empty() { return; }
        if t.elapsed() > Duration::from_millis(700) {
            let v: Vec<INPUT> = held.iter().map(|k| key(*k, true)).collect();
            unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32); }
            return;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}
pub fn press_enter() { if dry().is_some() { println!("[enter]"); return; } tap_keys(&[0x0D]); }

// ---- clipboard
struct Clip;
impl Clip {
    fn open() -> Res<Clip> {
        for _ in 0..40 { if unsafe { OpenClipboard(None) }.is_ok() { return Ok(Clip); } std::thread::sleep(Duration::from_millis(10)); }
        Err("Another app is holding the clipboard.".into())
    }
}
impl Drop for Clip { fn drop(&mut self) { unsafe { let _ = CloseClipboard(); } } }

const TEXT: u32 = 13;
/// A clipboard format: a number Windows defines, or a name apps agreed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format { Id(u32), Named(&'static str) }
impl Format { fn id(self) -> u32 { match self { Format::Id(i) => i, Format::Named(n) => unsafe { RegisterClipboardFormatW(&HSTRING::from(n)) } } } }
/// Formats with which an app says "do not keep this". Password managers set them.
const PRIVATE: [&str; 3] = ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

fn bytes(fmt: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(fmt).ok()?.0);
        let (n, p) = (GlobalSize(h), GlobalLock(h));
        if p.is_null() { return None; }
        let v = std::slice::from_raw_parts(p as *const u8, n).to_vec();
        let _ = GlobalUnlock(h);
        Some(v)
    }
}
fn put(fmt: u32, d: &[u8]) {
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, d.len().max(1)) else { return };
        let p = GlobalLock(h);
        if p.is_null() { return }
        std::ptr::copy_nonoverlapping(d.as_ptr(), p as *mut u8, d.len());
        let _ = GlobalUnlock(h);
        let _ = SetClipboardData(fmt, Some(HANDLE(h.0)));
    }
}
/// Everything on the clipboard that can be put back later, including any "do not keep this" marks.
fn save() -> Vec<(u32, Vec<u8>)> {
    let Ok(_c) = Clip::open() else { return vec![] };
    let (mut v, mut f, mut size, t) = (vec![], 0, 0, Instant::now());
    let ole: Vec<u32> = ["DataObject", "Ole Private Data", "Object Descriptor", "Link Source", "Link Source Descriptor", "Embed Source", "OwnerLink", "Native"].iter().map(|n| Format::Named(n).id()).collect();
    loop {
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 { break }
        // Handles to drawings are not memory blocks; Windows rebuilds bitmaps from the DIB. Links to a running app cannot be copied.
        if matches!(f, 2 | 3 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF) || ole.contains(&f) { continue }
        // Some apps produce each format on request and take their time: the text and pictures come first, the rest if there is time.
        let main = matches!(f, TEXT | 8 | 15) || PRIVATE.iter().any(|n| Format::Named(n).id() == f);
        if !main && (t.elapsed() > Duration::from_millis(120) || size > 32 << 20) { continue }
        if let Some(d) = bytes(f) { size += d.len(); v.push((f, d)) }
    }
    v
}
/// Clipboard changes made by Kontho itself while typing; they are not something the user copied.
static OURS_SEQ: Mutex<[u32; 8]> = Mutex::new([0; 8]);
fn write(items: &[(u32, Vec<u8>)], private: bool, ours: bool) -> Res<u32> {
    let mut own = OURS_SEQ.lock(); // held until the number is known, so the listener cannot look too early
    let c = Clip::open()?;
    unsafe {
        let _ = EmptyClipboard();
        for (f, d) in items { put(*f, d) }
        if private { for n in PRIVATE { put(Format::Named(n).id(), &[0; 4]) } } // keep passing text out of Win+V history and cloud clipboard
    }
    drop(c);
    let seq = unsafe { GetClipboardSequenceNumber() };
    if ours { own.rotate_right(1); own[0] = seq; }
    Ok(seq)
}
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
pub fn copy(t: &str) -> Res<()> { if dry().is_some() { println!("[copied] {t:?}"); return Ok(()); } write(&[(TEXT, utf16(t))], false, false).map(|_| ()) }
fn clipboard_text() -> Option<String> { let _c = Clip::open().ok()?; Some(from_utf16(&bytes(TEXT)?)) }

/// What the history may keep of the current clipboard. None if it is Kontho's own or marked private.
pub fn read_formats(images: bool) -> Option<Vec<(Format, Vec<u8>)>> {
    let own = *OURS_SEQ.lock();
    let _c = Clip::open().ok()?;
    if own.contains(&unsafe { GetClipboardSequenceNumber() }) { return None; }
    let has = |f: u32| unsafe { IsClipboardFormatAvailable(f) }.is_ok();
    if has(Format::Named(PRIVATE[0]).id()) || has(Format::Named("Clipboard Viewer Ignore").id()) { return None; }
    if has(Format::Named(PRIVATE[1]).id()) && bytes(Format::Named(PRIVATE[1]).id()).is_some_and(|d| d.iter().take(4).all(|b| *b == 0)) { return None; }
    let mut want = vec![Format::Id(15), Format::Id(TEXT), Format::Named("HTML Format"), Format::Named("Rich Text Format")];
    if images && !has(TEXT) && !has(15) { want.extend(if has(Format::Named("PNG").id()) { [Format::Named("PNG")] } else { [Format::Id(8)] }) }
    Some(want.into_iter().filter(|f| has(f.id())).filter_map(|f| Some((f, bytes(f.id())?))).collect())
}
/// Calls `f` after every change of the clipboard, on a thread of its own.
pub fn watch_clipboard(mut f: impl FnMut() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) else { return };
        if AddClipboardFormatListener(h).is_err() { return }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_CLIPBOARDUPDATE {
                std::thread::sleep(Duration::from_millis(60)); // apps write several formats one after the other
                while PeekMessageW(&mut m, None, WM_CLIPBOARDUPDATE, WM_CLIPBOARDUPDATE, PM_REMOVE).as_bool() {}
                f();
            } else { DispatchMessageW(&m); }
        }
    });
}
/// Put a clip on the clipboard and, if asked, press Ctrl+V in the window the user came from. It stays there, as if just copied.
pub fn paste_formats(items: &[(Format, Vec<u8>)], into: Option<isize>) -> Res<()> {
    if dry().is_some() { println!("[pasted] {}", items.iter().map(|(f, d)| if *f == Format::Id(TEXT) { serde_json::json!(from_utf16(d)).to_string() } else { format!("{f:?}:{}", d.len()) }).collect::<Vec<_>>().join(" ")); return Ok(()); }
    let _one = PASTING.lock();
    let v: Vec<(u32, Vec<u8>)> = items.iter().map(|(f, d)| (f.id(), d.clone())).collect();
    write(&v, false, true)?;
    if let Some(h) = into {
        let h = HWND(h as _);
        unsafe { let _ = SetForegroundWindow(h); }
        let t = Instant::now();
        while unsafe { GetForegroundWindow() } != h { if t.elapsed() > Duration::from_millis(500) { return Err("It’s on your clipboard. Press Ctrl+V where you want it.".into()); } std::thread::sleep(Duration::from_millis(5)); }
        release_modifiers();
        std::thread::sleep(Duration::from_millis(30)); // the window needs a moment to give its text box the focus back
        tap_keys(&[0xA2, 0x56]);
    }
    Ok(())
}

/// Tests keep the windows of the app off the screen, unless they want to look at them.
pub fn on_screen() -> bool { dry().is_none() || std::env::var_os("KONTHO_SHOW").is_some() }
/// A dry run does not listen to the real keyboard, unless KONTHO_LISTEN asks for it: to test the listener inside the whole app.
fn deaf() -> bool { dry().is_some() && std::env::var_os("KONTHO_LISTEN").is_none() }
/// Dry run (KONTHO_DRY, for tests): no key presses, no clipboard, no hooks. Its value stands in for the selected text.
pub fn dry() -> Option<String> { std::env::var("KONTHO_DRY").ok() }
static PASTING: Mutex<()> = Mutex::new(());
/// Wait for a busy program (a slow computer, a page still loading) to get to the keys it was sent: until then it has not
/// read the clipboard. Costs nothing when the program answers at once; gives up after 4 seconds.
fn catch_up(h: HWND) -> Duration {
    let t = Instant::now();
    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, 4000, None); }
    if t.elapsed() > Duration::from_millis(50) { std::thread::sleep(Duration::from_millis(250)); } // it answers first and takes its keys next
    t.elapsed()
}
/// Type text into the focused app through the clipboard, then put back what was on the clipboard.
/// `typed` runs as soon as the keys are sent, before the wait that protects the clipboard.
pub fn paste(t: &str, typed: impl FnOnce()) -> Res<()> {
    if dry().is_some() { println!("[typed] {}", serde_json::json!(t)); typed(); return Ok(()); }
    let _one = PASTING.lock();
    release_modifiers();
    let old = save();
    let seq = write(&[(TEXT, utf16(t))], true, true)?;
    let to = unsafe { GetForegroundWindow() };
    tap_keys(&[0xA2, 0x56]); // Ctrl+V
    typed();
    std::thread::sleep(Duration::from_millis(350)); // slow apps read the clipboard late
    let late = catch_up(to);
    if late > Duration::from_millis(50) { crate::log(&format!("paste: the app was busy for {} ms more", late.as_millis())); }
    if unsafe { GetClipboardSequenceNumber() } == seq { write(&old, false, true)?; } // unless the user copied something meanwhile
    Ok(())
}
/// The selected text in the focused app; empty if nothing is selected.
pub fn selection() -> String {
    if let Some(s) = dry() { return s; }
    let _one = PASTING.lock();
    release_modifiers();
    let old = save();
    let Ok(seq) = write(&[], true, true) else { return String::new() };
    tap_keys(&[0xA2, 0x43]); // Ctrl+C
    let t = Instant::now();
    while unsafe { GetClipboardSequenceNumber() } == seq && t.elapsed() < Duration::from_millis(400) { std::thread::sleep(Duration::from_millis(10)); }
    std::thread::sleep(Duration::from_millis(30));
    let got = if unsafe { GetClipboardSequenceNumber() } != seq { clipboard_text() } else { None };
    let _ = write(&old, false, true);
    got.unwrap_or_default()
}

// ---- foreground app
/// The program behind a process, like "chrome.exe".
fn exe_of(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if ok { String::from_utf16_lossy(&b[..n as usize]).rsplit('\\').next().unwrap_or("").to_lowercase() } else { String::new() }
    }
}
/// Does this window belong to a program with administrator rights that Kontho does not have? Windows keeps its keys from us.
pub fn out_of_reach(hwnd: isize) -> bool {
    use windows::Win32::Security::*;
    unsafe fn raised(p: HANDLE) -> Option<bool> {
        let mut t = HANDLE::default();
        OpenProcessToken(p, TOKEN_QUERY, &mut t).ok()?;
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        let r = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        let _ = CloseHandle(t);
        r.ok().map(|_| e.TokenIsElevated != 0)
    }
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(HWND(hwnd as _), Some(&mut pid));
        if pid == 0 || raised(GetCurrentProcess()) == Some(true) { return false; }
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let r = raised(p);
        let _ = CloseHandle(p);
        r == Some(true)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Front { pub exe: String, pub title: String, pub center: (i32, i32), pub hwnd: isize }
pub fn front() -> Front {
    unsafe {
        let h = GetForegroundWindow();
        let mut b = [0u16; 512];
        let n = GetWindowTextW(h, &mut b) as usize;
        let title = String::from_utf16_lossy(&b[..n]);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let exe = exe_of(pid);
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        Front { exe, title, center: ((r.left + r.right) / 2, (r.top + r.bottom) / 2), hwnd: h.0 as isize }
    }
}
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
pub const BROWSERS: [&str; 8] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe", "zen.exe"];
pub fn minimise(hwnd: isize) { if dry().is_none() { unsafe { let _ = ShowWindow(HWND(hwnd as _), SW_MINIMIZE); } } }
pub fn cursor() -> (i32, i32) { let mut p = POINT::default(); unsafe { let _ = GetCursorPos(&mut p); } (p.x, p.y) }

/// Hands a web address to the default browser. Only ever called with the fixed addresses in `open_link`.
pub fn open_url(url: &str) -> Res<()> {
    use windows::core::{w, HSTRING, PCWSTR};
    let r = unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("Windows couldn’t open the browser.".into()) }
}
pub fn open_at_login(on: bool) -> Res<()> {
    use windows::Win32::System::Registry::*;
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    unsafe {
        if on {
            let v: Vec<u16> = format!("\"{}\" --hidden", std::env::current_exe().map_err(|x| x.to_string())?.display()).encode_utf16().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("Kontho"), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2).ok().map_err(|x| x.to_string())
        } else { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("Kontho")); Ok(()) }
    }
}

/// Programs that are recording from any microphone right now. Asked from the audio system; the list Windows keeps for its
/// privacy settings is read as well, but newer versions of Windows 11 no longer fill it.
pub fn microphone_users() -> Vec<String> {
    use windows::core::Interface;
    use windows::Win32::{Media::Audio::*, System::Com::*, System::Registry::*};
    let mut v = vec![];
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut ask = || -> windows::core::Result<()> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let ds = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            for i in 0..ds.GetCount()? {
                let Ok(m) = ds.Item(i)?.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let s = m.GetSessionEnumerator()?;
                for j in 0..s.GetCount()? {
                    let c: IAudioSessionControl2 = s.GetSession(j)?.cast()?;
                    if c.GetState()? == AudioSessionStateActive { let x = exe_of(c.GetProcessId()?); if !x.is_empty() && x != "kontho.exe" && !v.contains(&x) { v.push(x) } }
                }
            }
            Ok(())
        };
        let _ = ask();
    }
    unsafe {
        for (path, packaged) in [("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone", true), ("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged", false)] {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() { continue }
            for i in 0.. {
                let (mut n, mut len) = ([0u16; 512], 512u32);
                if RegEnumKeyExW(k, i, Some(PWSTR(n.as_mut_ptr())), &mut len, None, None, None, None).is_err() { break }
                let name = String::from_utf16_lossy(&n[..len as usize]);
                let (mut stop, mut size) = (1u64, 8u32);
                if RegGetValueW(k, &HSTRING::from(&name), w!("LastUsedTimeStop"), RRF_RT_REG_QWORD, None, Some(&mut stop as *mut _ as _), Some(&mut size)).is_ok() && stop == 0 {
                    v.push(if packaged { name.split('_').next().unwrap_or("").to_lowercase() } else { name.rsplit('#').next().unwrap_or("").to_lowercase() });
                }
            }
            let _ = RegCloseKey(k);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    /// The real listener of Windows, which dry runs leave out. It sends only the unassigned key that Kontho itself uses for its check,
    /// and has no shortcuts, so nobody at the keyboard notices.   cargo test the_real_listener --profile quick -- --ignored --nocapture
    #[test] #[ignore] fn the_real_listener_hears_keys() {
        let hears = |what: &str| { let t = Instant::now(); let ok = super::hears_keys(); println!("{what}: {ok} after {} ms", t.elapsed().as_millis()); ok };
        super::install(std::sync::mpsc::channel().0);
        std::thread::sleep(Duration::from_millis(300));
        let alone = hears("listener alone");
        let bar = crate::bar::Bar::start(crate::bar::Look { glow: false, color: String::new(), accent: String::new(), place: "bottom".into(), show: false, keys: vec![] }, |_| {}).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let with = hears("with the bar");
        std::thread::sleep(Duration::from_millis(8500));
        let later = hears("after the listener was renewed");
        drop(bar);
        assert!(alone && with && later);
    }

    use super::*;
    struct T { k: Keys, b: Vec<(String, BTreeSet<u16>)>, t: Instant, active: u8, out: Vec<Hot> }
    impl T {
        fn new() -> T { T { k: Keys::default(), b: crate::store::default_shortcuts().iter().map(|(a, s)| (a.clone(), parse(s).unwrap())).collect(), t: Instant::now(), active: 0, out: vec![] } }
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
    #[test] fn a_busy_program_is_waited_for() {
        // a window of our own that does not look at its messages for a while, like a program on a slow computer
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            for busy in [0, 700] {
                tx.send(h.0 as isize).unwrap();
                std::thread::sleep(Duration::from_millis(busy));
                let t = Instant::now();
                let mut m = MSG::default();
                while t.elapsed() < Duration::from_millis(400) { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); } std::thread::sleep(Duration::from_millis(1)); }
            }
        });
        let ready = catch_up(HWND(rx.recv().unwrap() as _));
        assert!(ready < Duration::from_millis(50), "{ready:?}");
        let busy = catch_up(HWND(rx.recv().unwrap() as _));
        assert!(busy > Duration::from_millis(800) && busy < Duration::from_millis(1500), "{busy:?}");
        assert!(catch_up(HWND::default()) < Duration::from_millis(50)); // no window at all
    }
    #[test] fn file_lists() {
        let f = ["C:\\a b\\ছবি.png", "D:\\x"];
        assert_eq!(parse_file_list(&file_list(f.into_iter())), f);
        assert!(parse_file_list(&[1, 2, 3]).is_empty());
    }
    /// The real clipboard code, but never on the user's clipboard. A clipboard belongs to a window station, and a process that is
    /// already running stays with the one it was started on. So this starts a second process inside a station of its own.
    #[test] #[ignore] fn clipboard_for_real() {
        use windows::core::{HSTRING, PCWSTR, PWSTR};
        use windows::Win32::System::{StationsAndDesktops::*, Threading::*};
        let name = |h| unsafe { let mut b = [0u16; 256]; GetUserObjectInformationW(h, UOI_NAME, Some(b.as_mut_ptr() as _), 512, None).unwrap(); String::from_utf16_lossy(&b).trim_end_matches('\0').to_string() };
        let mine = unsafe { GetProcessWindowStation().unwrap() };
        let Ok(want) = std::env::var("KONTHO_TEST_STATION") else {
            unsafe {
                let st = CreateWindowStationW(None, 0, 0x10000000, None).unwrap();
                SetProcessWindowStation(st).unwrap();
                let desk = CreateDesktopW(&HSTRING::from("kontho"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x10000000, None).unwrap();
                SetProcessWindowStation(mine).unwrap();
                let station = name(windows::Win32::Foundation::HANDLE(st.0));
                let users = GetClipboardSequenceNumber(); // counts every change of the user's clipboard
                std::env::set_var("KONTHO_TEST_STATION", &station);
                std::env::set_var("KONTHO_TEST_USERS", users.to_string());
                let mut at: Vec<u16> = format!("{station}\\kontho\0").encode_utf16().collect();
                let mut cmd: Vec<u16> = format!("\"{}\" clipboard_for_real --ignored --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
                let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(at.as_mut_ptr()), ..Default::default() };
                let mut pi = PROCESS_INFORMATION::default();
                CreateProcessW(PCWSTR::null(), Some(PWSTR(cmd.as_mut_ptr())), None, None, true, PROCESS_CREATION_FLAGS(0), None, PCWSTR::null(), &si, &mut pi).unwrap();
                WaitForSingleObject(pi.hProcess, 30_000);
                let mut code = 1;
                GetExitCodeProcess(pi.hProcess, &mut code).unwrap();
                let _ = CloseDesktop(desk);
                assert_eq!(code, 0, "the test failed inside its own window station");
                println!("the user's clipboard: {users} changes before, {} after", GetClipboardSequenceNumber());
            }
            return;
        };
        // Nothing is written unless all of this holds: our own station, by name, with a clipboard that is not the user's.
        assert_eq!(name(windows::Win32::Foundation::HANDLE(mine.0)), want);
        assert_ne!(want.to_lowercase(), "winsta0", "this is the user's desktop");
        assert_ne!(unsafe { GetClipboardSequenceNumber() }.to_string(), std::env::var("KONTHO_TEST_USERS").unwrap(), "this may be the user's clipboard");
        write(&[], false, false).unwrap(); // Windows reuses the station, with what the last test left
        println!("inside {want}");
        let (tx, rx) = std::sync::mpsc::channel();
        watch_clipboard(move || { let _ = tx.send(crate::clip::read(true)); });
        std::thread::sleep(Duration::from_millis(200));
        let next = || rx.recv_timeout(Duration::from_secs(2)).expect("the listener was not told");
        copy("Hello\nবাংলা").unwrap();
        assert_eq!(next().unwrap().text, "Hello\nবাংলা");
        // rich text, then everything put back exactly as it was
        write(&[(TEXT, utf16("rich")), (Format::Named("HTML Format").id(), b"<b>rich</b>\0".to_vec()), (Format::Named("Csv").id(), b"a,b".to_vec())], false, false).unwrap();
        let c = next().unwrap();
        assert_eq!((c.text.as_str(), c.html.as_deref()), ("rich", Some(&b"<b>rich</b>"[..])));
        let old = save();
        write(&[(TEXT, utf16("dictated"))], true, true).unwrap();
        assert!(next().is_none(), "Kontho's own typing was recorded");
        write(&old, false, true).unwrap();
        assert!(next().is_none());
        assert_eq!(save(), old);
        // a password manager
        write(&[(TEXT, utf16("hunter2"))], true, false).unwrap();
        assert!(next().is_none(), "a private item was recorded");
        let secret = save();
        write(&secret, false, false).unwrap();
        assert!(next().is_none(), "putting a private item back made it public");
        // files and pictures
        write(&[(15, file_list(["C:\\x.txt"].into_iter()))], false, false).unwrap();
        assert_eq!(next().unwrap().kind, "files");
        let pic = crate::clip::Pic { w: 5, h: 3, rgba: vec![255; 60] };
        write(&[(8, crate::clip::png_to_dib(&crate::clip::png_encode(&pic).unwrap()).unwrap())], false, false).unwrap();
        let c = next().unwrap();
        assert_eq!((c.kind, c.size), ("image", (5, 3)));
    }
    #[test] fn names_round_trip() { for s in crate::store::default_shortcuts().values().chain([&"Ctrl+F13".to_string(), &"CapsLock".to_string()]) { let k = parse(s).unwrap(); assert_eq!(parse(&show(&k)), Some(k)); } }
}
