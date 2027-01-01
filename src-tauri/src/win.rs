//! Everything Windows-specific: global shortcuts, typing into other apps, and knowing which app is in front.
pub use crate::common::*;
use crate::store::Res;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::{DataExchange::*, Memory::*, Threading::*};
use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

/// Marks our own synthetic key presses so that the hook ignores them.
const OURS: usize = 0x4B4F_4E54;

// What this side is called where people read it
pub const OWN: &str = "kontho.exe";
pub const PASTE: &str = "Ctrl+V";
pub const DEAF: &str = "Windows isn’t passing key presses to Kontho, so shortcuts won’t work. Quit Kontho from the tray icon and start it again.";
pub const OUT_OF_REACH: &str = "This app runs as administrator, so Windows won’t let Kontho type in it. Your words are copied: press Ctrl+V.";
pub const NO_MIC: &str = "No microphone found. Plug one in or check Windows sound settings.";
pub const MIC_BLOCKED: &str = "Could not open the audio device. Check that Windows lets desktop apps use the microphone.";
/// A folder that comes with the program
pub fn beside(name: &str) -> std::path::PathBuf { std::env::current_exe().unwrap_or_default().with_file_name(name) }
/// Windows asks for nothing before it lets Kontho listen and type.
pub fn permissions() -> serde_json::Value { serde_json::Value::Null }
pub fn permit(_what: &str) -> Res<()> { Ok(()) }
/// A program window is always in the taskbar, and draws its own frame: nothing to do. A Mac needs both.
pub fn in_dock(_: &tauri::AppHandle, _: bool) {}
pub fn bare(_: &tauri::WebviewWindow) {}
pub fn own_menus() {}
pub fn allowed() -> bool { true }

static THREAD: AtomicU32 = AtomicU32::new(0);
/// Kontho's own marked key presses that came back through the hook: proof that it is alive.
static SEEN: AtomicU32 = AtomicU32::new(0);
fn norm(vk: u16) -> u16 { match vk { 0xA0 | 0xA1 => SHIFT, 0xA2 | 0xA3 => CTRL, 0xA4 | 0xA5 => ALT, 0x5C => WIN, x => x } }
pub fn set_bindings(m: &BTreeMap<String, String>, mouse: &str) {
    keep_bindings(m, mouse);
    let t = THREAD.load(Relaxed);
    if t != 0 { unsafe { let _ = PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0)); } }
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
// ---- synthetic input
fn key(vk: u16, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: OURS } } }
}
/// False if Windows did not take the keys: a protected program is in front, or a security program forbids it.
fn tap_keys(k: &[u16]) -> bool {
    let v: Vec<INPUT> = k.iter().map(|k| key(*k, false)).chain(k.iter().rev().map(|k| key(*k, true))).collect();
    unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32) as usize == v.len() }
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
        std::thread::sleep(Duration::from_millis(2));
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

trait Number { fn id(self) -> u32; }
impl Number for Format { fn id(self) -> u32 { match self { Format::Id(i) => i, Format::Named(n) => unsafe { RegisterClipboardFormatW(&HSTRING::from(n)) } } } }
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
    if dry().is_some() { if stuck() { return Err("The test says no.".into()) } println!("[typed] {}", serde_json::json!(t)); typed(); return Ok(()); }
    let _one = PASTING.lock();
    release_modifiers();
    let old = save();
    let seq = write(&[(TEXT, utf16(t))], true, true)?;
    let to = unsafe { GetForegroundWindow() };
    if !tap_keys(&[0xA2, 0x56]) { let _ = write(&old, false, true); return Err("Windows did not take the keys.".into()) } // Ctrl+V
    typed();
    std::thread::sleep(Duration::from_millis(350)); // slow apps read the clipboard late
    let late = catch_up(to);
    if late > Duration::from_millis(50) { crate::log(&format!("paste: the app was busy for {} ms more", late.as_millis())); }
    if unsafe { GetClipboardSequenceNumber() } == seq && write(&old, false, true).is_err() { crate::log("paste: the clipboard could not be put back") } // unless the user copied something meanwhile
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
pub fn minimise(hwnd: isize) { if dry().is_none() { unsafe { let _ = ShowWindow(HWND(hwnd as _), SW_MINIMIZE); } } }
pub fn cursor() -> (i32, i32) { let mut p = POINT::default(); unsafe { let _ = GetCursorPos(&mut p); } (p.x, p.y) }

/// A picture of the monitor that shows the given window.
pub fn picture(hwnd: isize) -> Option<crate::clip::Pic> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let m = MonitorFromWindow(HWND(hwnd as _), MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() { return None; }
        let r = i.rcMonitor;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(dc), r.left, r.top, SRCCOPY).is_ok();
        SelectObject(mem, old);
        let mut b = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let n = GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut b, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into()); let _ = DeleteDC(mem); ReleaseDC(None, dc);
        if !ok || n == 0 { return None; }
        px.chunks_exact_mut(4).for_each(|c| { c.swap(0, 2); c[3] = 255 });
        Some(crate::clip::Pic { w: w as usize, h: h as usize, rgba: px })
    }
}

// ---- sound
/// Plays a small WAV file from memory.
pub fn play(wav: &'static [u8]) {
    use windows::{core::PCWSTR, Win32::Media::Audio::*};
    unsafe { let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }
}
/// Mutes the speakers; `true` if this call changed anything (so we only undo our own mute).
pub fn set_mute(on: bool) -> bool {
    use windows::Win32::{Media::Audio::Endpoints::IAudioEndpointVolume, Media::Audio::*, System::Com::*};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f = || -> windows::core::Result<bool> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let v: IAudioEndpointVolume = en.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            if v.GetMute()?.as_bool() == on { return Ok(false); }
            v.SetMute(on, std::ptr::null())?;
            Ok(true)
        };
        f().unwrap_or(false)
    }
}

/// Hands a web address to the default browser. Only ever called with the fixed addresses in `open_link`.
pub fn open_url(url: &str) -> Res<()> {
    use windows::core::{w, HSTRING, PCWSTR};
    let r = unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("Windows couldn’t open the browser.".into()) }
}
/// Lets the user choose a recording. None: changed their mind.
pub fn choose_file(kinds: &[&str]) -> Res<Option<std::path::PathBuf>> {
    use windows::Win32::{System::Com::*, UI::Shell::{Common::COMDLG_FILTERSPEC, *}};
    if dry().is_some() { return Ok(fake_choice()) }
    let owner = if own_window_in_front() { Some(unsafe { GetForegroundWindow() }.0 as isize) } else { None };
    let list = HSTRING::from(kinds.iter().map(|k| format!("*.{k}")).collect::<Vec<_>>().join(";"));
    // Such a window wants a thread of its own kind.
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f = || -> windows::core::Result<Option<std::path::PathBuf>> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetTitle(w!("Choose a recording"))?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Video and sound"), pszSpec: windows::core::PCWSTR(list.as_ptr()) }, COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") }])?;
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
            if d.Show(owner.map(|h| HWND(h as _))).is_err() { return Ok(None) }
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = String::from_utf16_lossy(p.as_wide());
            CoTaskMemFree(Some(p.0 as _));
            Ok(Some(s.into()))
        };
        let r = f().map_err(|_| "Windows couldn’t show the file window. Drop the file here instead.".to_string());
        CoUninitialize();
        r
    }).join().map_err(|_| "Windows couldn’t show the file window.".to_string())?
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
                    if c.GetState()? == AudioSessionStateActive { let x = exe_of(c.GetProcessId()?); if !x.is_empty() && x != OWN && !v.contains(&x) { v.push(x) } }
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
    use super::*;
    /// The real listener of Windows, which dry runs leave out. It sends only the unassigned key that Kontho itself uses for its check,
    /// and has no shortcuts, so nobody at the keyboard notices.   cargo test the_real_listener --profile quick -- --ignored --nocapture
    #[test] #[ignore] fn the_real_listener_hears_keys() {
        let hears = |what: &str| { let t = Instant::now(); let ok = super::hears_keys(); println!("{what}: {ok} after {} ms", t.elapsed().as_millis()); ok };
        super::install(std::sync::mpsc::channel().0);
        std::thread::sleep(Duration::from_millis(300));
        let alone = hears("listener alone");
        let bar = crate::bar::Bar::start(crate::bar::Look { glow: false, travel: false, color: String::new(), accent: String::new(), place: "bottom".into(), show: false, quiet: false, keys: vec![] }, |_| {}).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let with = hears("with the bar");
        std::thread::sleep(Duration::from_millis(8500));
        let later = hears("after the listener was renewed");
        drop(bar);
        assert!(alone && with && later);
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
        assert!(ready < Duration::from_millis(200), "{ready:?}");
        let busy = catch_up(HWND(rx.recv().unwrap() as _));
        assert!(busy > Duration::from_millis(800) && busy < Duration::from_millis(1500), "{busy:?}");
        assert!(catch_up(HWND::default()) < Duration::from_millis(200)); // no window at all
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
}
