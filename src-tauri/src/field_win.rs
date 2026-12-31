//! Reading the focused text box of another app, through UI Automation.
use super::{Around, MAX};
use windows::core::Interface;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;

pub type Ui = IUIAutomation;
pub type Field = IUIAutomationElement;
pub fn open() -> Option<Ui> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ui = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_ALL).ok()?;
        // An app that hangs must not hang dictation with it.
        if let Ok(u) = ui.cast::<IUIAutomation2>() { let _ = u.SetConnectionTimeout(400); let _ = u.SetTransactionTimeout(400); }
        Some(ui)
    }
}
pub fn focused(ui: &Ui) -> Option<Field> { unsafe { ask_focused(ui) } }
pub fn text(el: &Field) -> Option<String> { unsafe { ask_text(el) } }
pub fn around(el: &Field) -> Option<Around> { unsafe { ask_around(el) } }

unsafe fn ask_focused(ui: &IUIAutomation) -> Option<IUIAutomationElement> { let el = ui.GetFocusedElement().ok()?; if el.CurrentIsPassword().ok()?.as_bool() { None } else { Some(el) } }
unsafe fn ask_text(el: &IUIAutomationElement) -> Option<String> {
    if let Ok(t) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) { if let Ok(s) = t.DocumentRange().and_then(|r| r.GetText(MAX)) { return Some(s.to_string().replace('\r', "\n")); } }
    el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?.CurrentValue().ok().map(|s| s.to_string().chars().take(MAX as usize).collect())
}
unsafe fn ask_around(el: &IUIAutomationElement) -> Option<Around> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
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
