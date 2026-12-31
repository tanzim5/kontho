//! Reading the focused text box of another app, through the accessibility interface of a Mac.
use super::{Around, MAX};
use crate::win::ax;
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::*;
use std::ptr::NonNull;

pub struct Ui;
pub type Field = CFRetained<AXUIElement>;
pub fn open() -> Option<Ui> { Some(Ui) }

/// The box with the cursor. Never a password box.
pub fn focused(_: &Ui) -> Option<Field> {
    if !crate::win::allowed() { return None }
    let app = ax::app(crate::win::front().hwnd as i32, 0.4); // an app that hangs must not hang dictation with it
    let el = match ax::element(&app, "AXFocusedUIElement") {
        Ok(e) => e,
        // Apps made of web pages (VS Code, Slack) stay silent until somebody asks for this. The next time they answer.
        Err(AXError::NoValue | AXError::AttributeUnsupported | AXError::APIDisabled | AXError::CannotComplete) => { unsafe { app.set_attribute_value(&CFString::from_static_str("AXManualAccessibility"), CFBoolean::new(true).as_ref()); } return None }
        Err(_) => return None,
    };
    unsafe { el.set_messaging_timeout(0.4); }
    (ax::string(&el, "AXSubrole").as_deref() != Some("AXSecureTextField")).then_some(el)
}
fn number(el: &AXUIElement, name: &'static str) -> Option<isize> { ax::get(el, name).ok()?.downcast_ref::<CFNumber>()?.as_isize() }
fn part(el: &AXUIElement, from: isize, len: isize) -> Option<String> {
    if len <= 0 { return Some(String::new()) }
    let r = CFRange { location: from, length: len };
    let mut v: *const CFType = std::ptr::null();
    unsafe {
        let r = AXValue::new(AXValueType::CFRange, NonNull::from(&r).cast())?;
        if el.copy_parameterized_attribute_value(&CFString::from_static_str("AXStringForRange"), r.as_ref(), NonNull::from(&mut v)) != AXError::Success { return None }
        Some(CFRetained::from_raw(NonNull::new(v as *mut CFType)?).downcast_ref::<CFString>()?.to_string())
    }
}
pub fn text(el: &Field) -> Option<String> { ax::string(el, "AXValue").map(|t| t.chars().take(MAX as usize).collect()) }
pub fn around(el: &Field) -> Option<Around> {
    let sel: CFRange = ax::get(el, "AXSelectedTextRange").ok().and_then(|v| ax::value(&v, AXValueType::CFRange, CFRange { location: 0, length: 0 }))?;
    let (from, to) = (sel.location.max(0), sel.location.max(0) + sel.length.max(0));
    if let Some(n) = number(el, "AXNumberOfCharacters") {
        let a = (from - 80).max(0);
        if let (Some(before), Some(after)) = (part(el, a, from - a), part(el, to, (n - to).min(40))) { return Some(Around { before, after }) }
    }
    slices(&ax::string(el, "AXValue")?, from as usize, to as usize)
}
/// The same, cut out of the whole text. A Mac counts in UTF-16.
fn slices(t: &str, from: usize, to: usize) -> Option<Around> {
    let u: Vec<u16> = t.encode_utf16().collect();
    let s = |a: usize, b: usize| String::from_utf16_lossy(u.get(a..b).unwrap_or(&[])).trim_matches('\u{fffd}').to_string();
    (from <= to && to <= u.len()).then(|| Around { before: s(from.saturating_sub(80), from), after: s(to, (to + 40).min(u.len())) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn cuts_the_text_at_the_cursor() {
        assert_eq!(slices("Dear Sam, thanks for", 9, 9), Some(Around { before: "Dear Sam,".into(), after: " thanks for".into() }));
        assert_eq!(slices("আমি ভালো", 4, 8), Some(Around { before: "আমি ".into(), after: String::new() }));
        assert_eq!(slices("ab", 1, 5), None);
    }
}
