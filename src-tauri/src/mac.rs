//! Everything that is special about a Mac: global shortcuts, typing into other apps, and knowing which app is in front.
//! It offers the same functions as win.rs, so the rest of Kontho does not care which of the two it talks to.
pub use crate::common::*;
pub use crate::mac_sound::{microphone_users, play, set_mute};
use crate::clip::Pic;
use crate::store::{e, Res};
use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::ProtocolObject;
use objc2::AnyThread;
use objc2_app_kit::*;
use objc2_application_services::{AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::*;
use objc2_core_graphics::*;
use objc2_foundation::*;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU16, Ordering::*};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// Marks our own synthetic key presses so that the listener ignores them.
const OURS: i64 = 0x4B4F_4E54;

// What this side is called where people read it
pub const OWN: &str = "kontho";
pub const PASTE: &str = "Cmd+V";
pub const DEAF: &str = "Your Mac isn’t passing key presses to Kontho, so shortcuts won’t work. Check Kontho under Privacy & Security → Accessibility.";
pub const OUT_OF_REACH: &str = "Kontho may not type yet: allow it under Privacy & Security → Accessibility. Your words are copied: press Cmd+V.";
pub const NO_MIC: &str = "No microphone found. Plug one in or check the sound settings of your Mac.";
pub const MIC_BLOCKED: &str = "Could not open the microphone. Allow Kontho under System Settings → Privacy & Security → Microphone.";
/// A folder that comes with the program: Kontho.app/Contents/Resources, or next to the program while it is being built
pub fn beside(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let p = exe.parent().and_then(|p| p.parent()).unwrap_or(&exe).join("Resources").join(name);
    if p.exists() { p } else { exe.with_file_name(name) }
}

// ---- what a Mac asks the user before an app may listen and type
/// "yes", "no" or "ask" (the Mac has not asked yet)
fn microphone_allowed() -> &'static str {
    use objc2_av_foundation::*;
    let s = unsafe { AVMediaTypeAudio.map(|t| AVCaptureDevice::authorizationStatusForMediaType(t)) };
    match s { Some(AVAuthorizationStatus::Authorized) => "yes", Some(AVAuthorizationStatus::NotDetermined) => "ask", _ => "no" }
}
/// Kontho lives in the menu bar. It is in the Dock only while its window is open.
pub fn in_dock(h: &tauri::AppHandle, on: bool) { let _ = h.set_activation_policy(if on { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory }); }
/// An app that was in front already when it moved into the Dock keeps the menus of the app before it. It gets its own when it comes to
/// the front once more, so go to the Dock and back.
pub fn own_menus() {
    let me = std::process::id() as i32;
    let main = |f: fn()| dispatch2::DispatchQueue::main().exec_async(move || autoreleasepool(|_| f()));
    let wrong = || autoreleasepool(|_| front_app().is_some_and(|a| a.processIdentifier() == me) && NSWorkspace::sharedWorkspace().menuBarOwningApplication().is_some_and(|a| a.processIdentifier() != me));
    std::thread::sleep(Duration::from_millis(250));
    if !wrong() { return }
    main(|| if let Some(d) = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.apple.dock")).firstObject() { d.activateWithOptions(NSApplicationActivationOptions(0)); });
    std::thread::sleep(Duration::from_millis(120));
    #[allow(deprecated)] // the newer way only asks, and is told no here
    main(|| if let Some(m) = objc2::MainThreadMarker::new() { NSApplication::sharedApplication(m).activateIgnoringOtherApps(true) });
}
/// A window without the three round buttons
pub fn bare(w: &tauri::WebviewWindow) {
    let w = w.clone();
    let _ = w.clone().run_on_main_thread(move || if let Ok(p) = w.ns_window() {
        let w = unsafe { &*(p as *const NSWindow) };
        for b in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] { if let Some(b) = w.standardWindowButton(b) { b.setHidden(true) } }
    });
}
pub fn allowed() -> bool { dry().is_some() || unsafe { AXIsProcessTrusted() } }
/// Does the Fn key have a job of its own (emoji, input language, Apple's dictation)? Then it does that too when it is a shortcut.
fn globe_is_busy() -> bool { autoreleasepool(|_| NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(ns_string!("com.apple.HIToolbox"))).is_none_or(|d| d.objectForKey(ns_string!("AppleFnUsageType")).is_none() || d.integerForKey(ns_string!("AppleFnUsageType")) != 0)) }
pub fn permissions() -> Value {
    let trusted = unsafe { AXIsProcessTrusted() };
    json!({"microphone": microphone_allowed(), "accessibility": trusted, "listening": TAP_ON.load(Relaxed), "refused": trusted && REFUSED.load(Relaxed), "globe": !globe_is_busy(), "screen": CGPreflightScreenCaptureAccess()})
}
/// Lets the Mac ask, or opens the page of System Settings where the user can say yes.
pub fn permit(what: &str) -> Res<()> {
    let page = |p: &str| open_url(&format!("x-apple.systempreferences:com.apple.preference.security?Privacy_{p}"));
    match what {
        "microphone" if microphone_allowed() == "ask" => {
            use objc2_av_foundation::*;
            unsafe { if let Some(t) = AVMediaTypeAudio { AVCaptureDevice::requestAccessForMediaType_completionHandler(t, &RcBlock::new(|_: objc2::runtime::Bool| {})) } }
            Ok(())
        }
        "microphone" => page("Microphone"),
        "accessibility" => {
            unsafe {
                let yes = CFDictionary::from_slices(&[objc2_application_services::kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true)]);
                AXIsProcessTrustedWithOptions(Some(yes.as_opaque())); // puts Kontho on the list
            }
            page("Accessibility")
        }
        "keys" => { CGRequestListenEventAccess(); page("ListenEvent") }
        "screen" => { CGRequestScreenCaptureAccess(); page("ScreenCapture") }
        "globe" => open_url("x-apple.systempreferences:com.apple.Keyboard-Settings.extension"),
        _ => Err("Unknown permission.".into()),
    }
}

// ---- keys
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, key: &CFString) -> *const CFData;
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(layout: *const u8, key: u16, action: u16, modifiers: u32, keyboard: u32, options: u32, dead: *mut u32, max: usize, len: *mut usize, out: *mut u16) -> i32;
}

/// The key numbers of a Mac keyboard and the matching ones of Windows, which Kontho uses inside
const KEYMAP: &[(u16, u16)] = &[(0, 0x41), (1, 0x53), (2, 0x44), (3, 0x46), (4, 0x48), (5, 0x47), (6, 0x5A), (7, 0x58), (8, 0x43), (9, 0x56), (11, 0x42), (12, 0x51), (13, 0x57), (14, 0x45), (15, 0x52), (16, 0x59), (17, 0x54),
    (18, 0x31), (19, 0x32), (20, 0x33), (21, 0x34), (22, 0x36), (23, 0x35), (24, 0xBB), (25, 0x39), (26, 0x37), (27, 0xBD), (28, 0x38), (29, 0x30), (30, 0xDD), (31, 0x4F), (32, 0x55), (33, 0xDB), (34, 0x49), (35, 0x50), (36, 0x0D),
    (37, 0x4C), (38, 0x4A), (39, 0xDE), (40, 0x4B), (41, 0xBA), (42, 0xDC), (43, 0xBC), (44, 0xBF), (45, 0x4E), (46, 0x4D), (47, 0xBE), (48, 0x09), (49, 0x20), (50, 0xC0), (51, 0x08), (53, 0x1B),
    (55, WIN), (54, WIN), (56, SHIFT), (60, SHIFT), (58, ALT), (61, ALT), (59, CTRL), (62, CTRL), (63, FN),
    (64, 0x80), (79, 0x81), (80, 0x82), (90, 0x83), (96, 0x74), (97, 0x75), (98, 0x76), (99, 0x72), (100, 0x77), (101, 0x78), (103, 0x7A), (105, 0x7C), (106, 0x7F), (107, 0x7D), (109, 0x79), (111, 0x7B), (113, 0x7E), (118, 0x73), (120, 0x71), (122, 0x70),
    (115, 0x24), (116, 0x21), (117, 0x2E), (119, 0x23), (121, 0x22), (123, 0x25), (124, 0x27), (125, 0x28), (126, 0x26), (76, 0x0D),
    (82, 0x60), (83, 0x61), (84, 0x62), (85, 0x63), (86, 0x64), (87, 0x65), (88, 0x66), (89, 0x67), (91, 0x68), (92, 0x69)];
/// The key with the globe, on some keyboards an ordinary key as well
const GLOBE: u16 = 179;
/// Keys without a counterpart on Windows get numbers that no other key has.
fn vk_of(code: u16) -> u16 { KEYMAP.iter().find(|k| k.0 == code).map_or(0x300 + code, |k| k.1) }
fn mask_of(vk: u16) -> CGEventFlags { match vk { CTRL => CGEventFlags::MaskControl, SHIFT => CGEventFlags::MaskShift, ALT => CGEventFlags::MaskAlternate, WIN => CGEventFlags::MaskCommand, FN => CGEventFlags::MaskSecondaryFn, _ => CGEventFlags(0) } }
fn is_down(vk: u16) -> bool {
    if vk == FN && FN_ALONE.load(Relaxed) { return true } // kept from the Mac, so it cannot know: only our own list does
    if is_mod(vk) { return CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).contains(mask_of(vk)); }
    KEYMAP.iter().filter(|k| k.1 == vk).any(|k| CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, k.0))
}

static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(std::ptr::null_mut());
static TAP_ON: AtomicBool = AtomicBool::new(false);
/// The Mac trusts Kontho and still does not let it listen: Input Monitoring is switched off for it.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// Is Fn a shortcut all by itself? Then the Mac must not see it, or it would open the emoji picker as well.
static FN_ALONE: AtomicBool = AtomicBool::new(false);

pub fn set_bindings(m: &BTreeMap<String, String>, mouse: &str) {
    keep_bindings(m, mouse);
    FN_ALONE.store(BINDINGS.read().iter().any(|b| b.1.len() == 1 && b.1.contains(&FN)), Relaxed);
}
/// Decides about one key. True if no other app may see it.
fn key_event(vk: u16, down: bool) -> bool {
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
        return true;
    }
    let eat = on_key(&mut k, vk, down, ACTIVE.load(Relaxed), &BINDINGS.read(), Instant::now(), is_down, |h| if h != Hot::Captured(String::new()) { send(h) });
    eat || vk == FN && FN_ALONE.load(Relaxed)
}
unsafe extern "C-unwind" fn heard(_: CGEventTapProxy, kind: CGEventType, ev: NonNull<CGEvent>, _: *mut c_void) -> *mut CGEvent {
    let pass = ev.as_ptr();
    if matches!(kind, CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput) { if let Some(t) = TAP.load(Relaxed).as_ref() { CGEvent::tap_enable(t, true) } return pass }
    let ev = Some(ev.as_ref());
    if CGEvent::integer_value_field(ev, CGEventField::EventSourceUserData) == OURS { return pass }
    let eat = match kind {
        CGEventType::OtherMouseDown | CGEventType::OtherMouseUp => {
            let b = match CGEvent::integer_value_field(ev, CGEventField::MouseEventButtonNumber) { 2 => 1, 3 => 2, 4 => 3, _ => 0 };
            if b == 0 || b != MOUSE.load(Relaxed) { return pass }
            let active = ACTIVE.load(Relaxed);
            if kind == CGEventType::OtherMouseDown { send(if active == 2 { Hot::Stop } else { Hot::Start(Mode::Hold) }) } else if active != 2 { send(Hot::Stop) }
            true
        }
        _ => {
            let code = CGEvent::integer_value_field(ev, CGEventField::KeyboardEventKeycode) as u16;
            if code == GLOBE { FN_ALONE.load(Relaxed) }
            else if kind == CGEventType::FlagsChanged { let vk = vk_of(code); if !is_mod(vk) { return pass } key_event(vk, CGEvent::flags(ev).contains(mask_of(vk))) } // CapsLock is a switch, not a key that is held
            else { key_event(vk_of(code), kind == CGEventType::KeyDown) }
        }
    };
    if eat { std::ptr::null_mut() } else { pass }
}
pub fn install(tx: Sender<Hot>) {
    let _ = TX.set(tx);
    learn_layout();
    if deaf() { return; }
    std::thread::Builder::new().name("keys".into()).spawn(|| unsafe {
        urgent(); // a slow answer would hold up every key press
        let kinds = [CGEventType::KeyDown, CGEventType::KeyUp, CGEventType::FlagsChanged, CGEventType::OtherMouseDown, CGEventType::OtherMouseUp].iter().fold(0u64, |m, k| m | 1 << k.0);
        let mut told = "";
        let mut tell = |t: &'static str| if told != t { told = t; crate::log(&format!("shortcuts: {t}")) };
        loop {
            // The user may say yes at any time, and no again later. A listener without permission would hold up every key press.
            if !AXIsProcessTrusted() { tell("waiting for the permission"); std::thread::sleep(Duration::from_millis(700)); continue }
            let Some(tap) = CGEvent::tap_create(CGEventTapLocation::HIDEventTap, CGEventTapPlacement::HeadInsertEventTap, CGEventTapOptions::Default, kinds, Some(heard), std::ptr::null_mut()) else { REFUSED.store(true, Relaxed); tell("the Mac refused the listener"); std::thread::sleep(Duration::from_secs(2)); continue };
            let (Some(source), Some(run)) = (CFMachPort::new_run_loop_source(None, Some(&tap), 0), CFRunLoop::current()) else { return };
            run.add_source(Some(&source), kCFRunLoopCommonModes);
            TAP.store(CFRetained::as_ptr(&tap).as_ptr(), Relaxed);
            CGEvent::tap_enable(&tap, true);
            TAP_ON.store(true, Relaxed); REFUSED.store(false, Relaxed);
            tell("listening");
            while AXIsProcessTrusted() {
                CFRunLoop::run_in_mode(kCFRunLoopDefaultMode, 2.0, false);
                if !CGEvent::tap_is_enabled(&tap) { CGEvent::tap_enable(&tap, true); if !CGEvent::tap_is_enabled(&tap) { break } } // slept, or was too slow for once
            }
            TAP_ON.store(false, Relaxed); TAP.store(std::ptr::null_mut(), Relaxed);
            run.remove_source(Some(&source), kCFRunLoopCommonModes);
            tap.invalidate();
        }
    }).expect("a thread for the shortcuts");
}

/// Dictation must not wait: keep the Mac from putting Kontho to sleep between two dictations.
pub fn go_first() { autoreleasepool(|_| std::mem::forget(NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, ns_string!("Listening for the dictation shortcut")))) }
/// Another dictation program that listens to the same keys. Both would type.
pub fn rival() -> Option<&'static str> { autoreleasepool(|_| NSWorkspace::sharedWorkspace().runningApplications().iter().any(|a| a.localizedName().is_some_and(|n| n.to_string() == "Wispr Flow")).then_some("Wispr Flow")) }
fn front_app() -> Option<Retained<NSRunningApplication>> { NSWorkspace::sharedWorkspace().frontmostApplication() }
pub fn own_window_in_front() -> bool { autoreleasepool(|_| front_app().is_some_and(|a| a.processIdentifier() == std::process::id() as i32)) }
/// Does the listener hear keys? Not without the permission, and nobody does while a password is being typed.
pub fn hears_keys() -> bool { deaf() || !allowed() || TAP_ON.load(Relaxed) || unsafe { IsSecureEventInputEnabled() } != 0 }

/// This thread answers the user's hands: the Mac should not let it wait.
pub(crate) fn urgent() { unsafe extern "C" { fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32; } unsafe { pthread_set_qos_class_self_np(0x21, 0); } }

// ---- typing
/// The keys that carry V and C on this keyboard: Cmd+V is a letter, not a place.
static KEY_V: AtomicU16 = AtomicU16::new(9);
static KEY_C: AtomicU16 = AtomicU16::new(8);
fn learn_layout() {
    dispatch2::DispatchQueue::main().exec_async(|| unsafe { // the Mac answers this on the main thread only
        let s = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
        let Some(s) = NonNull::new(s as *mut CFType).map(|p| CFRetained::from_raw(p)) else { return };
        let Some(d) = TISGetInputSourceProperty(CFRetained::as_ptr(&s).as_ptr() as _, kTISPropertyUnicodeKeyLayoutData).as_ref() else { return };
        let letter = |code: u16| { let (mut dead, mut n, mut out) = (0u32, 0usize, [0u16; 4]); (UCKeyTranslate(d.byte_ptr(), code, 3, 1, LMGetKbdType() as u32, 1, &mut dead, 4, &mut n, out.as_mut_ptr()) == 0 && n == 1).then_some(out[0]) }; // with Cmd held
        for (key, c, usual) in [(&KEY_V, b'v', 9), (&KEY_C, b'c', 8)] { key.store((0..50).find(|k| letter(*k) == Some(c as u16)).unwrap_or(usual), Relaxed); }
    });
}
fn tap_key(code: u16, flags: CGEventFlags) {
    let s = CGEventSource::new(CGEventSourceStateID::Private);
    for down in [true, false] {
        let Some(ev) = CGEvent::new_keyboard_event(s.as_deref(), code, down) else { return };
        CGEvent::set_flags(Some(&ev), flags);
        CGEvent::set_integer_value_field(Some(&ev), CGEventField::EventSourceUserData, OURS);
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&ev));
        if down { std::thread::sleep(Duration::from_millis(6)); }
    }
}
/// Wait for the user to let go of the shortcut; a held key would turn Cmd+V into something else.
fn release_modifiers() {
    let all = CGEventFlags::MaskControl | CGEventFlags::MaskShift | CGEventFlags::MaskAlternate | CGEventFlags::MaskCommand;
    let t = Instant::now();
    while CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).intersects(all) && t.elapsed() < Duration::from_millis(700) { std::thread::sleep(Duration::from_millis(8)); }
}
pub fn press_enter() { if dry().is_some() { println!("[enter]"); return; } tap_key(36, CGEventFlags(0)); }

// ---- clipboard
const PLAIN: &str = "public.utf8-plain-text";
const FILE: &str = "public.file-url";
/// Marks with which an app says "do not keep this". Password managers set them.
const PRIVATE: [&str; 3] = ["org.nspasteboard.TransientType", "org.nspasteboard.ConcealedType", "org.nspasteboard.AutoGeneratedType"];
type Item = Vec<(String, Vec<u8>)>;
/// Clipboard changes made by Kontho itself while typing; they are not something the user copied. Also keeps threads apart.
static OURS_SEQ: Mutex<[isize; 8]> = Mutex::new([0; 8]);
/// Tests use a clipboard of their own and never the user's.
fn board() -> Retained<NSPasteboard> { #[cfg(test)] { NSPasteboard::pasteboardWithName(ns_string!("app.kontho.test")) } #[cfg(not(test))] { NSPasteboard::generalPasteboard() } }
fn seq() -> isize { autoreleasepool(|_| board().changeCount()) }

/// Everything on the clipboard that can be put back later, including any "do not keep this" marks.
fn save() -> Vec<Item> {
    let _own = OURS_SEQ.lock();
    autoreleasepool(|_| {
        let (mut size, t, mut v) = (0, Instant::now(), vec![]);
        for i in board().pasteboardItems().map(|i| i.to_vec()).unwrap_or_default().iter().take(500) {
            let mut item: Item = vec![];
            for ty in i.types().iter() {
                let n = ty.to_string();
                // Some apps produce each form on request and take their time: text and files come first, the rest if there is time.
                let main = n == PLAIN || n == FILE || PRIVATE.contains(&n.as_str());
                if !main && (t.elapsed() > Duration::from_millis(120) || size > 32 << 20) { continue }
                if let Some(d) = i.dataForType(&ty) { size += d.len(); item.push((n, d.to_vec())) }
            }
            v.push(item);
        }
        v
    })
}
fn write(items: &[Item], private: bool, ours: bool) -> Res<isize> {
    let mut own = OURS_SEQ.lock(); // held until the number is known, so the listener cannot look too early
    autoreleasepool(|_| {
        let b = board();
        // Passing text stays on this Mac: it is not offered to the user's other devices.
        if private { b.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly); } else { b.clearContents(); }
        let v: Vec<_> = items.iter().filter(|i| !i.is_empty()).map(|i| {
            let o = NSPasteboardItem::new();
            for (t, d) in i { o.setData_forType(&NSData::with_bytes(d), &NSString::from_str(t)); }
            if private { for p in PRIVATE { o.setData_forType(&NSData::new(), &NSString::from_str(p)); } }
            ProtocolObject::<dyn NSPasteboardWriting>::from_retained(o)
        }).collect();
        let ok = v.is_empty() || b.writeObjects(&NSArray::from_retained_slice(&v));
        let seq = b.changeCount();
        if ours { own.rotate_right(1); own[0] = seq; }
        if ok { Ok(seq) } else { Err("The clipboard could not be used.".into()) }
    })
}
fn text_item(t: &str) -> Vec<Item> { vec![vec![(PLAIN.into(), t.as_bytes().to_vec())]] }
pub fn copy(t: &str) -> Res<()> { if dry().is_some() { println!("[copied] {t:?}"); return Ok(()); } write(&text_item(t), false, false).map(|_| ()) }
fn clipboard_text() -> Option<String> { let _own = OURS_SEQ.lock(); autoreleasepool(|_| board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string())) }

/// What the history may keep of the current clipboard. None if it is Kontho's own or marked private.
pub fn read_formats(images: bool) -> Option<Vec<(Format, Vec<u8>)>> {
    let own = OURS_SEQ.lock();
    autoreleasepool(|_| {
        let b = board();
        if own.contains(&b.changeCount()) { return None; }
        let types: Vec<String> = b.types()?.iter().map(|t| t.to_string()).collect();
        if types.iter().any(|t| PRIVATE.contains(&t.as_str()) || t == "com.agilebits.onepassword" || t == "de.petermaurer.TransientPasteboardType") { return None; }
        let get = |t: &str| types.iter().any(|x| x == t).then(|| b.dataForType(&NSString::from_str(t))).flatten().map(|d| d.to_vec());
        let mut v = vec![];
        let files: Vec<String> = b.pasteboardItems()?.iter().filter_map(|i| i.stringForType(&NSString::from_str(FILE))).filter_map(|u| NSURL::URLWithString(&u)?.path()).map(|p| p.to_string()).collect();
        if !files.is_empty() { v.push((Format::Id(15), file_list(files.iter().map(String::as_str)))) }
        if let Some(t) = b.stringForType(unsafe { NSPasteboardTypeString }) { v.push((Format::Id(TEXT), utf16(&t.to_string()))) }
        for (f, t) in [("HTML Format", "public.html"), ("Rich Text Format", "public.rtf")] { if let Some(d) = get(t) { v.push((Format::Named(f), d)) } }
        if images && v.is_empty() { if let Some(d) = get("public.png").or_else(|| tiff_to_png(&get("public.tiff")?)) { v.push((Format::Named("PNG"), d)) } }
        Some(v)
    })
}
fn tiff_to_png(d: &[u8]) -> Option<Vec<u8>> { unsafe { NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(d))?.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()).map(|d| d.to_vec()) } }
/// Calls `f` after every change of the clipboard, on a thread of its own. A Mac does not tell; the number is looked at twice a second.
pub fn watch_clipboard(mut f: impl FnMut() + Send + 'static) {
    std::thread::spawn(move || {
        let mut last = seq();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = seq();
            if now == last { continue }
            std::thread::sleep(Duration::from_millis(60)); // apps write several forms one after the other
            last = seq();
            f();
        }
    });
}
/// Put a clip on the clipboard and, if asked, press Cmd+V in the app the user came from. It stays there, as if just copied.
pub fn paste_formats(items: &[(Format, Vec<u8>)], into: Option<isize>) -> Res<()> {
    if dry().is_some() { println!("[pasted] {}", items.iter().map(|(f, d)| if *f == Format::Id(TEXT) { json!(from_utf16(d)).to_string() } else { format!("{f:?}:{}", d.len()) }).collect::<Vec<_>>().join(" ")); return Ok(()); }
    let _one = PASTING.lock();
    let mut v: Vec<Item> = vec![];
    let mut one: Item = vec![];
    for (f, d) in items {
        match f {
            Format::Id(15) => v.extend(parse_file_list(d).iter().filter_map(|p| Some(vec![(FILE.to_string(), NSURL::fileURLWithPath(&NSString::from_str(p)).absoluteString()?.to_string().into_bytes())]))),
            Format::Id(TEXT) => one.push((PLAIN.into(), from_utf16(d).into_bytes())),
            Format::Named("HTML Format") => one.push(("public.html".into(), d.clone())),
            Format::Named("Rich Text Format") => one.push(("public.rtf".into(), d.clone())),
            Format::Named("PNG") => one.push(("public.png".into(), d.clone())),
            _ => {} // the Windows form of a picture
        }
    }
    v.insert(0, one);
    write(&v, false, true)?;
    if let Some(pid) = into {
        let pid = pid as i32;
        let front = || autoreleasepool(|_| front_app().is_some_and(|a| a.processIdentifier() == pid));
        if !front() {
            dispatch2::DispatchQueue::main().exec_async(move || {
                let Some(to) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else { return };
                if let Some(m) = objc2::MainThreadMarker::new() { NSApplication::sharedApplication(m).yieldActivationToApplication(&to); }
                to.activateFromApplication_options(&NSRunningApplication::currentApplication(), NSApplicationActivationOptions(0));
            });
        }
        let t = Instant::now();
        while !front() { if t.elapsed() > Duration::from_millis(700) { return Err("It’s on your clipboard. Press Cmd+V where you want it.".into()); } std::thread::sleep(Duration::from_millis(8)); }
        release_modifiers();
        std::thread::sleep(Duration::from_millis(60)); // the window needs a moment to give its text box the focus back
        tap_key(KEY_V.load(Relaxed), CGEventFlags::MaskCommand);
    }
    Ok(())
}

static PASTING: Mutex<()> = Mutex::new(());
/// Type text into the focused app through the clipboard, then put back what was on the clipboard.
/// `typed` runs as soon as the keys are sent, before the wait that protects the clipboard.
pub fn paste(t: &str, typed: impl FnOnce()) -> Res<()> {
    if dry().is_some() { if stuck() { return Err("The test says no.".into()) } println!("[typed] {}", json!(t)); typed(); return Ok(()); }
    let _one = PASTING.lock();
    release_modifiers();
    let old = save();
    let mine = write(&text_item(t), true, true)?;
    tap_key(KEY_V.load(Relaxed), CGEventFlags::MaskCommand);
    typed();
    std::thread::sleep(Duration::from_millis(350)); // slow apps read the clipboard late
    if seq() == mine { let _ = write(&old, false, true); } // unless the user copied something meanwhile
    learn_layout(); // for the next time, if the user changes the keyboard
    Ok(())
}
/// The selected text in the focused app; empty if nothing is selected.
pub fn selection() -> String {
    if let Some(s) = dry() { return s; }
    let _one = PASTING.lock();
    release_modifiers();
    let old = save();
    let Ok(mine) = write(&[], true, true) else { return String::new() };
    tap_key(KEY_C.load(Relaxed), CGEventFlags::MaskCommand);
    let t = Instant::now();
    while seq() == mine && t.elapsed() < Duration::from_millis(400) { std::thread::sleep(Duration::from_millis(10)); }
    std::thread::sleep(Duration::from_millis(30));
    let got = if seq() != mine { clipboard_text() } else { None };
    let _ = write(&old, false, true);
    got.unwrap_or_default()
}

// ---- the app in front
/// Asks another app through the accessibility interface. An app that hangs must not hang dictation with it.
pub(crate) mod ax {
    use super::*;
    pub fn app(pid: i32, secs: f32) -> CFRetained<AXUIElement> { unsafe { let a = AXUIElement::new_application(pid); a.set_messaging_timeout(secs); a } }
    pub fn get(el: &AXUIElement, name: &'static str) -> Result<CFRetained<CFType>, AXError> {
        let mut v: *const CFType = std::ptr::null();
        let r = unsafe { el.copy_attribute_value(&CFString::from_static_str(name), NonNull::from(&mut v)) };
        if r != AXError::Success { return Err(r) }
        NonNull::new(v as *mut CFType).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AXError::NoValue)
    }
    pub fn element(el: &AXUIElement, name: &'static str) -> Result<CFRetained<AXUIElement>, AXError> { get(el, name)?.downcast().map_err(|_| AXError::NoValue) }
    pub fn string(el: &AXUIElement, name: &'static str) -> Option<String> { Some(get(el, name).ok()?.downcast_ref::<CFString>()?.to_string()) }
    /// A point, size or range
    pub fn value<T>(v: &CFType, kind: AXValueType, mut o: T) -> Option<T> { unsafe { v.downcast_ref::<AXValue>()?.value(kind, NonNull::from(&mut o).cast()) }.then_some(o) }
}
/// What an app is called inside Kontho: the name of its folder without ".app", like "google chrome".
pub(crate) fn name_of(a: &NSRunningApplication) -> String {
    let file = |u: Option<Retained<NSURL>>| u.and_then(|u| u.lastPathComponent()).map(|n| n.to_string());
    file(a.bundleURL()).or_else(|| file(a.executableURL())).unwrap_or_default().trim_end_matches(".app").to_lowercase()
}
/// Kontho cannot type anywhere until the user has allowed it.
pub fn out_of_reach(_: isize) -> bool { !allowed() }
pub fn front() -> Front {
    autoreleasepool(|_| {
        let Some(a) = front_app() else { return Front { center: cursor(), ..Default::default() } };
        let pid = a.processIdentifier();
        let mut f = Front { exe: name_of(&a), title: String::new(), center: cursor(), hwnd: pid as isize };
        if pid == std::process::id() as i32 || !unsafe { AXIsProcessTrusted() } { return f }
        if let Ok(w) = ax::element(&ax::app(pid, 0.15), "AXFocusedWindow") {
            unsafe { w.set_messaging_timeout(0.15); }
            f.title = ax::string(&w, "AXTitle").unwrap_or_default();
            let at = ax::get(&w, "AXPosition").ok().and_then(|v| ax::value(&v, AXValueType::CGPoint, CGPoint::ZERO));
            let size = ax::get(&w, "AXSize").ok().and_then(|v| ax::value(&v, AXValueType::CGSize, CGSize::ZERO));
            if let (Some(p), Some(s)) = (at, size) { f.center = ((p.x + s.width / 2.0) as i32, (p.y + s.height / 2.0) as i32) }
        }
        f
    })
}
pub fn minimise(hwnd: isize) { if dry().is_none() { autoreleasepool(|_| if let Some(a) = NSRunningApplication::runningApplicationWithProcessIdentifier(hwnd as i32) { a.hide(); }) } }
/// In points, from the top left corner of the main screen
pub fn cursor() -> (i32, i32) { let p = CGEvent::location(CGEvent::new(None).as_deref()); (p.x as i32, p.y as i32) }

/// A picture of the screen that shows this app's window.
pub fn picture(hwnd: isize) -> Option<Pic> {
    use objc2_screen_capture_kit::*;
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !CGPreflightScreenCaptureAccess() { if !ASKED.swap(true, Relaxed) { CGRequestScreenCaptureAccess(); } return None }
    let f = front();
    let (x, y) = if f.hwnd == hwnd { f.center } else { cursor() };
    let (tx, rx) = std::sync::mpsc::channel::<Option<Pic>>();
    let got = RcBlock::new(move |c: *mut SCShareableContent, _: *mut NSError| {
        let Some(c) = (unsafe { c.as_ref() }) else { let _ = tx.send(None); return };
        let all = unsafe { c.displays() }.to_vec();
        let on = |d: &SCDisplay| { let r = unsafe { d.frame() }; (x as f64) >= r.origin.x && (y as f64) >= r.origin.y && (x as f64) < r.origin.x + r.size.width && (y as f64) < r.origin.y + r.size.height };
        let Some(d) = all.iter().find(|d| on(d)).or(all.first()) else { let _ = tx.send(None); return };
        unsafe {
            let filter = SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), d, &NSArray::new());
            let cfg = SCStreamConfiguration::new();
            let k = filter.pointPixelScale() as f64;
            cfg.setWidth((d.frame().size.width * k) as usize); cfg.setHeight((d.frame().size.height * k) as usize); cfg.setShowsCursor(false);
            let tx = tx.clone();
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter, &cfg, Some(&RcBlock::new(move |i: *mut CGImage, _: *mut NSError| { let _ = tx.send(i.as_ref().and_then(pixels)); })));
        }
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&got) };
    rx.recv_timeout(Duration::from_secs(4)).ok().flatten()
}
fn pixels(i: &CGImage) -> Option<Pic> {
    let (w, h) = (CGImage::width(Some(i)), CGImage::height(Some(i)));
    let mut rgba = vec![0u8; w * h * 4];
    unsafe {
        let space = CGColorSpace::new_device_rgb()?;
        let c = CGBitmapContextCreate(rgba.as_mut_ptr() as _, w, h, 8, w * 4, Some(&space), CGImageAlphaInfo::PremultipliedLast.0)?;
        CGContext::draw_image(Some(&c), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)), Some(i));
    }
    rgba.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    Some(Pic { w, h, rgba })
}

/// Hands a web address or a page of System Settings to the Mac. Only ever called with fixed addresses.
pub fn open_url(url: &str) -> Res<()> { if std::process::Command::new("/usr/bin/open").arg(url).status().is_ok_and(|s| s.success()) { Ok(()) } else { Err("Your Mac couldn’t open this.".into()) } }
/// Lets the user choose a recording. None: changed their mind.
pub fn choose_file(_: &[&str]) -> Res<Option<PathBuf>> {
    if dry().is_some() { return Ok(fake_choice()) }
    let o = std::process::Command::new("/usr/bin/osascript").args(["-e", "POSIX path of (choose file with prompt \"Choose a recording\" of type {\"public.audiovisual-content\"})"]).output().map_err(e)?;
    let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
    Ok(if p.is_empty() { None } else { Some(p.into()) })
}
/// A small file that tells the Mac to start Kontho when the user logs in
pub fn open_at_login(on: bool) -> Res<()> {
    let f = PathBuf::from(std::env::var_os("HOME").ok_or("No home folder.")?).join("Library/LaunchAgents/app.kontho.desktop.plist");
    if !on { let _ = std::fs::remove_file(f); return Ok(()) }
    let exe = std::env::current_exe().map_err(e)?;
    if exe.starts_with("/Volumes") { return Ok(()) } // still running from the disk image: that place will be gone
    let new = login_file(&exe.to_string_lossy());
    if std::fs::read_to_string(&f).is_ok_and(|t| t == new) { return Ok(()) } // the Mac shows a notice whenever this file changes
    std::fs::create_dir_all(f.parent().unwrap()).map_err(e)?;
    std::fs::write(f, new).map_err(e)
}
fn login_file(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>app.kontho.desktop</string>
<key>AssociatedBundleIdentifiers</key><string>app.kontho.desktop</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--hidden</string></array>
<key>RunAtLoad</key><true/>
<key>LimitLoadToSessionType</key><string>Aqua</string>
</dict></plist>
"#)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keys_have_one_number_and_a_name() {
        let codes: std::collections::BTreeSet<u16> = KEYMAP.iter().map(|k| k.0).collect();
        assert_eq!(codes.len(), KEYMAP.len());
        for (code, vk) in KEYMAP { assert_eq!(vk_of(*code), *vk); if *vk != ESC { let n = key_name(*vk); assert!(!n.starts_with("Key"), "{code}: {n}"); assert_eq!(key_code(&n), Some(*vk)); } }
        for s in crate::store::default_shortcuts().values() { for vk in parse(s).unwrap() { assert!(KEYMAP.iter().any(|k| k.1 == vk), "{s}") } }
    }
    /// The real clipboard code, on a clipboard that only this test uses.
    #[test] fn clipboard_for_real() {
        let next = || crate::clip::read(true);
        copy("বাংলা and\nEnglish").unwrap();
        assert_eq!((next().unwrap().text.as_str(), clipboard_text().as_deref()), ("বাংলা and\nEnglish", Some("বাংলা and\nEnglish")));
        // what Kontho types passes through and is not kept; what was there comes back in every form
        write(&[vec![(PLAIN.into(), b"one two".to_vec()), ("public.html".into(), b"<b>one</b> two".to_vec()), ("com.example.own".into(), vec![1, 2, 3])]], false, false).unwrap();
        let old = save();
        let mine = write(&text_item("typed"), true, true).unwrap();
        assert!(next().is_none() && seq() == mine && clipboard_text().unwrap() == "typed");
        write(&old, false, true).unwrap();
        assert!(next().is_none());
        assert_eq!(save()[0].iter().filter(|x| ["com.example.own", "public.html", PLAIN].contains(&x.0.as_str())).count(), 3);
        // a password manager
        write(&[vec![(PLAIN.into(), b"secret".to_vec()), (PRIVATE[1].into(), vec![])]], false, false).unwrap();
        assert!(next().is_none());
        // files and pictures
        paste_formats(&[(Format::Id(15), file_list(["/tmp/a b.txt", "/tmp/ছবি.png"].into_iter()))], None).unwrap();
        OURS_SEQ.lock()[0] = 0;
        let c = next().unwrap();
        assert_eq!((c.kind, c.text.as_str()), ("files", "/tmp/a b.txt\n/tmp/ছবি.png"));
        let png = crate::clip::png_encode(&Pic { w: 5, h: 3, rgba: vec![255; 60] }).unwrap();
        paste_formats(&[(Format::Named("PNG"), png), (Format::Id(8), vec![0; 40])], None).unwrap();
        OURS_SEQ.lock()[0] = 0;
        let c = next().unwrap();
        assert_eq!((c.kind, c.size), ("image", (5, 3)));
    }
    #[test] fn the_login_file_is_well_formed() {
        let f = std::env::temp_dir().join("kontho-login-test.plist");
        std::fs::write(&f, login_file("/Applications/A & B.app/Contents/MacOS/kontho")).unwrap();
        assert!(std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(&f).status().unwrap().success());
        let _ = std::fs::remove_file(f);
    }
}
