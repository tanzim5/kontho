//! The text box Kontho types into, through Windows' accessibility interface: what stands around the cursor, and whether the
//! user corrected what was typed. Only that one box is read, only in memory, and never a password box.
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;

const MAX: i32 = 20_000;
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Around { pub before: String, pub after: String }

enum Job { Around(Sender<Option<Around>>), Watch(String, Box<dyn FnOnce(String, String) + Send>) }
static Q: OnceLock<Sender<Job>> = OnceLock::new();
/// Goes up with every dictation, which ends watching the previous one.
static TURN: AtomicU64 = AtomicU64::new(0);

fn queue() -> &'static Sender<Job> {
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_ALL) else { return };
            // An app that hangs must not hang dictation with it.
            if let Ok(u) = ui.cast::<IUIAutomation2>() { let _ = u.SetConnectionTimeout(400); let _ = u.SetTransactionTimeout(400); }
            for j in rx {
                match j {
                    Job::Around(tx) => { let _ = tx.send(focused(&ui).and_then(|f| around(&f))); }
                    Job::Watch(typed, f) => if let Some((a, b)) = watch(&ui, &typed) { f(a, b) },
                }
            }
        });
        tx
    })
}
/// Look at the focused text box. The answer arrives on the channel, or never if the app does not cooperate.
pub fn look() -> Receiver<Option<Around>> {
    TURN.fetch_add(1, SeqCst);
    let (tx, rx) = channel();
    if crate::win::dry().is_some() { let _ = tx.send(std::env::var("KONTHO_BEFORE").ok().map(|before| Around { before, after: String::new() })); } else { let _ = queue().send(Job::Around(tx)); }
    rx
}
/// See whether the user corrects `typed` in the next half minute; `f` gets the box's text before and after.
pub fn learn_from(typed: String, f: impl FnOnce(String, String) + Send + 'static) { if crate::win::dry().is_none() { let _ = queue().send(Job::Watch(typed, Box::new(f))); } }

unsafe fn focused(ui: &IUIAutomation) -> Option<IUIAutomationElement> { let el = ui.GetFocusedElement().ok()?; if el.CurrentIsPassword().ok()?.as_bool() { None } else { Some(el) } }
unsafe fn text(el: &IUIAutomationElement) -> Option<String> {
    if let Ok(t) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) { if let Ok(s) = t.DocumentRange().and_then(|r| r.GetText(MAX)) { return Some(s.to_string().replace('\r', "\n")); } }
    el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?.CurrentValue().ok().map(|s| s.to_string().chars().take(MAX as usize).collect())
}
unsafe fn around(el: &IUIAutomationElement) -> Option<Around> {
    let t = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
    let sel = t.GetSelection().ok()?.GetElement(0).ok()?;
    let side = |start: bool| -> Option<String> {
        let r = sel.Clone().ok()?;
        if start { r.MoveEndpointByRange(TextPatternRangeEndpoint_End, &sel, TextPatternRangeEndpoint_Start).ok()?; r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -80).ok()?; }
        else { r.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &sel, TextPatternRangeEndpoint_End).ok()?; r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 40).ok()?; }
        Some(r.GetText(200).ok()?.to_string().replace('\r', "\n"))
    };
    Some(Around { before: side(true)?, after: side(false)? })
}
unsafe fn watch(ui: &IUIAutomation, typed: &str) -> Option<(String, String)> {
    let turn = TURN.load(SeqCst);
    let el = focused(ui)?;
    std::thread::sleep(Duration::from_millis(250));
    let first = text(&el)?;
    if !squash(&first).contains(&squash(typed)) { return None; } // some apps do not show their text; nothing to learn there
    let (t0, mut last) = (Instant::now(), first.clone());
    while t0.elapsed() < Duration::from_secs(30) {
        for _ in 0..10 { if TURN.load(SeqCst) != turn { break } std::thread::sleep(Duration::from_millis(120)); }
        if TURN.load(SeqCst) != turn { break }
        match text(&el) { Some(t) if !t.trim().is_empty() => last = t, _ => break } // sent or closed: the last state is what counts
    }
    (last != first).then_some((first, last))
}
fn squash(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{core::w, Win32::{Foundation::*, UI::{Controls::EM_SETSEL, WindowsAndMessaging::*}}};
    /// Reads a real Windows text box that this test creates; it is never shown and nothing gets the focus.
    #[test] fn reads_a_real_text_box() {
        unsafe {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!("Dear Sam, thanks for"), WS_OVERLAPPED, 0, 0, 300, 100, None, None, None, None).unwrap();
                SendMessageW(h, EM_SETSEL, Some(WPARAM(9)), Some(LPARAM(9)));
                tx.send(h.0 as isize).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
            });
            let h = HWND(rx.recv().unwrap() as _);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_ALL).unwrap();
            let el = ui.ElementFromHandle(h).unwrap();
            assert_eq!(text(&el).unwrap(), "Dear Sam, thanks for");
            if let Some(a) = around(&el) { assert_eq!(a, Around { before: "Dear Sam,".into(), after: " thanks for".into() }) } else { println!("this control has no text pattern") }
        }
    }
}
