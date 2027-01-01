//! The Mac part of the voice bar: text and shapes with Core Text and Core Graphics, and a see-through panel that shows them.
//! The bar has a thread of its own, but windows belong to the main thread of a Mac. So pictures are made here and handed over;
//! only the newest one counts.
use super::{Ev, Rect, Rgb, Screen, SIZE};
use crate::store::Res;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::*;
use objc2_core_graphics::*;
use objc2_core_text::*;
use objc2_foundation::{NSRect, NSString};
use objc2_quartz_core::{CALayer, CATransaction};
use parking_lot::Mutex;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::null;
use std::thread::Thread;
use std::time::{Duration, Instant};

/// Text that is ready to draw: `w` with the space at its end, `ink` without
pub struct Words { lines: Vec<CFRetained<CTLine>>, high: f64, base: f64, pub w: f32, pub ink: f32, pub h: f32 }

/// What the waves are drawn with: one colour, or a gradient with the place where it starts and the width of the three colours
pub struct Dye { c: Rgb, a: f32, flow: Option<(CFRetained<CGGradient>, f32, f32)> }

/// A picture in memory, 0xAARRGGBB with the colours already multiplied by the opacity. Positions are in css pixels.
pub struct Canvas { pub size: (i32, i32), pub scale: f32, bits: Vec<u32>, c: CFRetained<CGContext>, font: Option<CFRetained<CTFontDescriptor>> }

fn rect(x: f32, y: f32, w: f32, h: f32) -> CGRect { CGRect::new(CGPoint::new(x as f64, y as f64), CGSize::new(w as f64, h as f64)) }
fn context(bits: &mut Vec<u32>, scale: f32) -> Res<((i32, i32), CFRetained<CGContext>)> {
    let (w, h) = ((SIZE.0 * scale) as usize, (SIZE.1 * scale) as usize);
    *bits = vec![0; w * h];
    let space = CGColorSpace::new_device_rgb();
    let c = unsafe { CGBitmapContextCreate(bits.as_mut_ptr() as _, w, h, 8, w * 4, space.as_deref(), PIXELS) }.ok_or("The voice bar could not be drawn.")?;
    let g = Some(&*c);
    CGContext::translate_ctm(g, 0.0, h as f64);
    CGContext::scale_ctm(g, scale as f64, -scale as f64); // from the top left corner, like everything else
    CGContext::set_text_matrix(g, CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 });
    CGContext::set_should_smooth_fonts(g, false); // smoothing makes light text on a dark ground fat
    CGContext::set_allows_font_subpixel_positioning(g, true);
    CGContext::set_should_subpixel_position_fonts(g, true);
    CGContext::set_line_cap(g, CGLineCap::Round);
    Ok(((w as i32, h as i32), c))
}
const PIXELS: u32 = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;

impl Canvas {
    pub fn new(scale: f32) -> Res<Canvas> {
        let mut bits = vec![];
        let (size, c) = context(&mut bits, scale)?;
        Ok(Canvas { size, scale, bits, c, font: unsafe { CTFontManagerCreateFontDescriptorFromData(&CFData::from_static_bytes(super::WOFF)) } })
    }
    /// Does nothing if the scale is the same.
    pub fn resize(&mut self, scale: f32) {
        if self.scale == scale { return }
        let mut bits = vec![];
        if let Ok((size, c)) = context(&mut bits, scale) { (self.size, self.scale, self.c, self.bits) = (size, scale, c, bits); }
    }
    /// The picture itself. It lives as long as the canvas keeps its size.
    pub unsafe fn pixels(&self) -> &'static mut [u32] { std::slice::from_raw_parts_mut(self.bits.as_ptr() as *mut u32, self.bits.len()) }
    fn face(&self, size: f32, bold: bool) -> CFRetained<CTFont> {
        let weight = if bold { 600.0 } else { 500.0 };
        unsafe {
            if let Some(d) = &self.font {
                let d = d.copy_with_variation(&CFNumber::new_i32(0x7767_6874), weight); // 'wght'
                return CTFont::with_font_descriptor(&d, size as f64, null());
            }
            CTFont::new_ui_font_for_language(if bold { CTFontUIFontType::EmphasizedSystem } else { CTFontUIFontType::System }, size as f64, None).unwrap_or_else(|| CTFont::with_name(&CFString::from_static_str("Helvetica Neue"), size as f64, null()))
        }
    }
    pub fn words(&self, t: &str, size: f32, bold: bool, max: f32) -> Option<Words> {
        unsafe {
            let font = self.face(size, bold);
            let keys = [kCTFontAttributeName, kCTForegroundColorFromContextAttributeName];
            let with = CFDictionary::<CFString, CFType>::from_slices(&keys, &[font.as_ref(), CFBoolean::new(true).as_ref()]);
            let s = CFAttributedString::new(None, Some(&CFString::from_str(t)), Some(with.as_opaque()))?;
            let (set, n) = (CTTypesetter::with_attributed_string(&s), s.length());
            let (high, base) = ((size * 1.48).round() as f64, (size * 1.1).round() as f64);
            let mut o = Words { lines: vec![], high, base, w: 0.0, ink: 0.0, h: 0.0 };
            let mut at = 0;
            while at < n {
                let k = set.suggest_line_break(at, max as f64).max(1);
                let l = set.line(CFRange::new(at, k));
                let w = l.typographic_bounds(null::<f64>() as _, null::<f64>() as _, null::<f64>() as _);
                o.w = o.w.max(w as f32); o.ink = o.ink.max((w - l.trailing_whitespace_width()) as f32);
                o.lines.push(l);
                at += k;
            }
            o.h = o.lines.len().max(1) as f32 * high as f32;
            Some(o)
        }
    }
    /// Everything between `begin` and `end` stays inside this box: left, top, right, bottom.
    pub fn begin(&self, b: [f32; 4]) {
        let [l, t, r, b] = b.map(|v| (v * self.scale).round() / self.scale); // whole dots, or the edge would be soft
        CGContext::save_g_state(Some(&self.c));
        CGContext::clip_to_rect(Some(&self.c), rect(l, t, r - l, b - t));
    }
    pub fn end(&self) { CGContext::restore_g_state(Some(&self.c)); }
    fn ink(&self, c: Rgb, a: f32) { CGContext::set_rgb_fill_color(Some(&self.c), c[0] as f64, c[1] as f64, c[2] as f64, a as f64); }
    pub fn pill(&self, [x, y, w, h]: [f32; 4], r: f32, c: Rgb, a: f32) {
        if w <= 0.0 || h <= 0.0 { return }
        self.ink(c, a);
        let r = (r as f64).min(w as f64 / 2.0).min(h as f64 / 2.0).max(0.0); // more than half is an error that ends the program
        CGContext::add_path(Some(&self.c), Some(&*unsafe { CGPath::with_rounded_rect(rect(x, y, w, h), r, r, null()) }));
        CGContext::fill_path(Some(&self.c));
    }
    /// The colour for `pills` and `trace`: the middle one, or with `flow` (left, wide) all three from left to right and back again, for ever.
    pub fn dye(&self, c: [Rgb; 3], a: f32, flow: Option<(f32, f32)>) -> Dye {
        let flow = flow.and_then(|(l, wide)| {
            // There, back and there again: the gradient never starts more than two widths to the left of what is drawn.
            let (v, at) = ([0, 1, 2, 1, 0, 1, 2].map(|i: usize| [c[i][0], c[i][1], c[i][2], a].map(|v| v as f64)), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(|v| v / 6.0));
            Some((unsafe { CGGradient::with_color_components(CGColorSpace::new_device_rgb().as_deref(), v.as_ptr() as _, at.as_ptr(), 7) }?, l, wide))
        });
        Dye { c: c[1], a, flow }
    }
    /// Fills what has been outlined.
    fn fill(&self, d: &Dye) {
        let g = Some(&*self.c);
        let Some((colours, l, wide)) = &d.flow else { self.ink(d.c, d.a); return CGContext::fill_path(g) };
        CGContext::save_g_state(g);
        CGContext::clip(g);
        CGContext::draw_linear_gradient(g, Some(colours), CGPoint::new(*l as f64, 0.0), CGPoint::new((l + 3.0 * wide) as f64, 0.0), CGGradientDrawingOptions::DrawsBeforeStartLocation | CGGradientDrawingOptions::DrawsAfterEndLocation);
        CGContext::restore_g_state(g);
    }
    /// Boxes with round ends
    pub fn pills(&self, all: &[[f32; 4]], d: &Dye) {
        let all = all.iter().filter(|b| b[2] > 0.0 && b[3] > 0.0);
        if all.clone().next().is_none() { return }
        CGContext::begin_path(Some(&self.c));
        for &[x, y, w, h] in all { let r = w.min(h) as f64 / 2.0; CGContext::add_path(Some(&self.c), Some(&*unsafe { CGPath::with_rounded_rect(rect(x, y, w, h), r, r, null()) })); }
        self.fill(d);
    }
    pub fn trace(&self, p: &[(f32, f32)], d: &Dye, wide: f32) {
        let g = Some(&*self.c);
        CGContext::begin_path(g);
        for (i, q) in p.iter().enumerate() { if i == 0 { CGContext::move_to_point(g, q.0 as f64, q.1 as f64) } else { CGContext::add_line_to_point(g, q.0 as f64, q.1 as f64) } }
        CGContext::set_line_width(g, wide as f64);
        CGContext::set_line_join(g, CGLineJoin::Round);
        CGContext::replace_path_with_stroked_path(g);
        self.fill(d);
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Rgb, a: f32) { self.ink(c, a); CGContext::fill_ellipse_in_rect(Some(&self.c), rect(x - r, y - r, r * 2.0, r * 2.0)); }
    pub fn lines(&self, p: &[(f32, f32)], c: Rgb, a: f32, wide: f32) {
        let g = Some(&*self.c);
        CGContext::set_rgb_stroke_color(g, c[0] as f64, c[1] as f64, c[2] as f64, a as f64);
        CGContext::set_line_width(g, wide as f64);
        for q in p.windows(2) {
            CGContext::begin_path(g);
            CGContext::move_to_point(g, q[0].0 as f64, q[0].1 as f64);
            CGContext::add_line_to_point(g, q[1].0 as f64, q[1].1 as f64);
            CGContext::stroke_path(g);
        }
    }
    /// Text with its top left corner here. `fresh`: from this letter (UTF-16) on it is drawn with an opacity of its own.
    pub fn text(&self, t: &Words, x: f32, y: f32, c: Rgb, a: f32, fresh: Option<(u32, f32)>) {
        let g = Some(&*self.c);
        for (i, l) in t.lines.iter().enumerate() {
            let top = y as f64 + i as f64 * t.high;
            let draw = |a: f32, part: Option<(f64, f64)>| {
                if part.is_some() { CGContext::save_g_state(g); }
                if let Some((from, to)) = part { CGContext::clip_to_rect(g, CGRect::new(CGPoint::new(x as f64 + from, top - 4.0), CGSize::new(to - from, t.high + 8.0))); }
                self.ink(c, a);
                CGContext::set_text_position(g, x as f64, top + t.base);
                unsafe { l.draw(&self.c) }
                if part.is_some() { CGContext::restore_g_state(g); }
            };
            match fresh.filter(|f| f.1 != a) {
                None => draw(a, None),
                Some((from, b)) => {
                    let r = unsafe { l.string_range() };
                    if from as isize <= r.location { draw(b, None) } else if from as isize >= r.location + r.length { draw(a, None) } else {
                        let at = unsafe { l.offset_for_string_index(from as isize, std::ptr::null_mut()) };
                        draw(a, Some((-20.0, at))); draw(b, Some((at, 2000.0)));
                    }
                }
            }
        }
    }
}
/// Has the user asked for less movement?
pub fn less_motion() -> bool { autoreleasepool(|_| NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()) }

// ---- the window
/// What the main thread and the thread of the bar tell each other
struct Desk { events: VecDeque<Ev>, bar: Option<Thread>, screens: Vec<Place>, picture: Option<Picture>, looking: bool, film: bool }
static DESK: Mutex<Desk> = Mutex::new(Desk { events: VecDeque::new(), bar: None, screens: vec![], picture: None, looking: false, film: false });
/// A screen: all of it, the part without menu bar and Dock (left, top, right, bottom), and dots per point
#[derive(Clone, Copy, PartialEq)]
struct Place { all: [i32; 4], work: [i32; 4], scale: f32 }
/// `part`: where it belongs in the window, in points from the bottom left
struct Picture { image: CFRetained<CGImage>, part: CGRect, at: (i32, i32) }
unsafe impl Send for Picture {} // a finished picture never changes
thread_local! { static PANEL: RefCell<Option<(Retained<NSPanel>, Retained<CALayer>)>> = const { RefCell::new(None) }; }

fn tell(e: Ev) { let mut d = DESK.lock(); d.events.push_back(e); if let Some(t) = &d.bar { t.unpark() } }
define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "KonthoBarView"]
    struct BarView;
    impl BarView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            if e.modifierFlags().contains(NSEventModifierFlags::Control) { return tell(Ev::Menu) } // the same as the other button
            let p = e.locationInWindow(); tell(Ev::Down(p.x as f32, SIZE.1 - p.y as f32))
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) { let p = e.locationInWindow(); tell(Ev::Up(p.x as f32, SIZE.1 - p.y as f32)) }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) { let p = e.locationInWindow(); tell(Ev::Pull(p.x as f32, SIZE.1 - p.y as f32)) }
        #[unsafe(method(rightMouseDown:))]
        fn right_down(&self, _: &NSEvent) { tell(Ev::Menu) }
        #[unsafe(method(pick:))]
        fn pick(&self, i: &NSMenuItem) { tell(Ev::Chosen(i.tag() as usize)) }
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool { true }
        #[unsafe(method(resetCursorRects))]
        fn cursor_rects(&self) { self.addCursorRect_cursor(self.bounds(), &NSCursor::pointingHandCursor()) }
    }
);

fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) { dispatch2::DispatchQueue::main().exec_async(move || if let Some(m) = MainThreadMarker::new() { autoreleasepool(|_| f(m)) }) }
fn with_panel(f: impl FnOnce(&NSPanel, &CALayer) + Send + 'static) { on_main(move |_| PANEL.with_borrow(|p| if let Some((p, l)) = p { f(p, l) })) }
/// The height of the screen with the menu bar. A Mac counts from its bottom, Kontho from the top.
fn high(m: MainThreadMarker) -> f64 { NSScreen::screens(m).firstObject().map_or(0.0, |s| s.frame().size.height) }
fn look_at_screens(m: MainThreadMarker) {
    let h = high(m);
    let flip = |r: NSRect| [r.origin.x, h - r.origin.y - r.size.height, r.origin.x + r.size.width, h - r.origin.y].map(|v| v.round() as i32);
    let now: Vec<Place> = NSScreen::screens(m).iter().map(|s| Place { all: flip(s.frame()), work: flip(s.visibleFrame()), scale: s.backingScaleFactor() as f32 }).collect();
    let film = NSApplication::sharedApplication(m).currentSystemPresentationOptions().contains(NSApplicationPresentationOptions::FullScreen);
    let mut d = DESK.lock();
    d.looking = false;
    d.film = film;
    if d.screens != now { let first = d.screens.is_empty(); d.screens = now; drop(d); if !first { tell(Ev::Moved) } }
}
fn make(m: MainThreadMarker) {
    look_at_screens(m);
    let frame = rect(0.0, 0.0, SIZE.0, SIZE.1);
    let p = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(m), frame, NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
    unsafe { p.setReleasedWhenClosed(false); }
    p.setLevel(NSStatusWindowLevel);
    p.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
    p.setHidesOnDeactivate(false);
    p.setCanHide(false);
    p.setHasShadow(false);
    p.setOpaque(false);
    p.setMovable(false);
    p.setAnimationBehavior(NSWindowAnimationBehavior::None);
    p.setBackgroundColor(Some(&NSColor::clearColor()));
    p.setIgnoresMouseEvents(true);
    let v: Retained<BarView> = unsafe { msg_send![BarView::alloc(m), initWithFrame: frame] };
    v.setWantsLayer(true);
    p.setContentView(Some(&v));
    let l = CALayer::new();
    if let Some(root) = v.layer() { root.addSublayer(&l); }
    PANEL.set(Some((p, l)));
}

/// Wakes the bar from another thread.
#[derive(Clone)]
pub struct Bell(Thread);
impl Bell { pub fn ring(&self) { self.0.unpark() } pub fn id(&self) -> isize { 0 } }
pub struct Ready;
/// What has to happen before the thread of the bar starts: its window
pub fn prepare() -> Res<Ready> {
    if let Some(m) = MainThreadMarker::new() { make(m) } else { dispatch2::DispatchQueue::main().exec_sync(|| if let Some(m) = MainThreadMarker::new() { make(m) }) }
    Ok(Ready)
}

/// A small see-through panel that lies over everything and never takes the focus.
pub struct Window { at: Cell<(i32, i32)> }
impl Window {
    pub fn open(_: Ready) -> Res<Window> {
        crate::win::urgent();
        DESK.lock().bar = Some(std::thread::current());
        Ok(Window { at: Cell::new((i32::MIN, 0)) })
    }
    pub fn bell(&self) -> Bell { Bell(std::thread::current()) }
    /// What has happened to the window since the last time. None: it is over.
    pub fn events(&self) -> Option<VecDeque<Ev>> { Some(std::mem::take(&mut DESK.lock().events)) }
    pub fn to_top(&self) { with_panel(|p, _| if p.isVisible() { p.orderFrontRegardless() }) }
    /// Do clicks go through it?
    pub fn through(&self, on: bool) { with_panel(move |p, _| p.setIgnoresMouseEvents(on)) }
    pub fn show(&self, on: bool) { with_panel(move |p, _| if on { p.orderFrontRegardless() } else { p.orderOut(None) }) }
    /// Waits until the next picture is due: 60 a second.
    pub fn next_frame(&self, last: Instant) { std::thread::sleep(Duration::from_micros(16_600).saturating_sub(last.elapsed())) }
    /// Waits for one picture of the screen.
    pub fn beat(&self) { std::thread::sleep(Duration::from_millis(16)) }
    /// Shows a menu at the mouse. The answer comes later, as an event.
    pub fn menu(&self, items: &[&str]) -> Option<usize> {
        let items: Vec<String> = items.iter().map(|t| t.to_string()).collect();
        let open = block2::RcBlock::new(move || if let Some(m) = MainThreadMarker::new() { autoreleasepool(|_| {
            let Some(v) = PANEL.with_borrow(|p| p.as_ref().and_then(|p| p.0.contentView())) else { return };
            let menu = NSMenu::new(m);
            for (n, t) in items.iter().enumerate() {
                let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(m), &NSString::from_str(t), Some(sel!(pick:)), &NSString::new()) };
                unsafe { i.setTarget(Some(&v)) };
                i.setTag(n as isize);
                menu.addItem(&i);
            }
            let (at, size) = (NSEvent::mouseLocation(), menu.size());
            menu.popUpMenuPositioningItem_atLocation_inView(None, CGPoint::new(at.x - size.width / 2.0, at.y + size.height), None); // above the mouse
        }) });
        // Not through the main queue: that would stand still for as long as the menu is open.
        if let Some(l) = CFRunLoop::main() { unsafe { l.perform_block(kCFRunLoopDefaultMode.map(|k| k.as_ref()), Some(&open)) }; l.wake_up(); }
        None
    }
    /// Sleeps until something happens, or this many milliseconds.
    pub fn rest(&self, ms: u32) { std::thread::park_timeout(Duration::from_millis(ms as u64)) }
    /// The screen that has this point; if none has it the nearest, or else the main one. The main thread is asked to have another look, for the next time: the Dock may have moved.
    pub fn screen(&self, at: (i32, i32), nearest: bool) -> Option<Screen> {
        let mut d = DESK.lock();
        if !d.looking { d.looking = true; on_main(look_at_screens); }
        let far = |s: &Place| ((s.all[0] - at.0).max(at.0 - s.all[2] + 1).max(0), (s.all[1] - at.1).max(at.1 - s.all[3] + 1).max(0));
        let s = d.screens.iter().find(|s| far(s) == (0, 0)).or(if nearest { d.screens.iter().min_by_key(|s| { let (x, y) = far(s); x as i64 * x as i64 + y as i64 * y as i64 }) } else { d.screens.first() })?;
        Some(Screen { work: Rect { left: s.work[0], top: s.work[1], right: s.work[2], bottom: s.work[3] }, scale: s.scale, unit: 1.0 })
    }
    /// Is an app using the full screen? The answer comes with the last look at the screens.
    pub fn covered(&self, _: (i32, i32)) -> bool {
        if crate::win::dry().is_some() { return std::env::var_os("KONTHO_FAKE_FILM").is_some_and(|p| std::path::Path::new(&p).exists()) }
        DESK.lock().film
    }
    /// Puts the picture on the screen. `dirty`: only this part of it has changed; the rest of it is empty.
    pub fn push(&self, c: &Canvas, at: (i32, i32), dirty: Option<Rect>) {
        let (bw, bh) = c.size;
        let r = dirty.unwrap_or(Rect { left: 0, top: 0, right: bw, bottom: bh });
        let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
        if w == 0 || h == 0 { return }
        let mut b = Vec::with_capacity(w * h * 4);
        for y in r.top..r.bottom { let row = &c.bits[(y * bw + r.left) as usize..(y * bw + r.right) as usize]; b.extend_from_slice(unsafe { std::slice::from_raw_parts(row.as_ptr() as *const u8, w * 4) }) }
        let from = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&b)));
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
        let Some(image) = (unsafe { CGImage::new(w, h, 8, 32, w * 4, space.as_deref(), CGBitmapInfo(PIXELS), from.as_deref(), null(), false, CGColorRenderingIntent::RenderingIntentDefault) }) else { return };
        let k = 1.0 / c.scale;
        let part = rect(r.left as f32 * k, (bh - r.bottom) as f32 * k, w as f32 * k, h as f32 * k);
        let moved = self.at.replace(at) != at;
        if DESK.lock().picture.replace(Picture { image, part, at }).is_some() && !moved { return } // the main thread is still on its way for the last one
        on_main(|m| {
            let Some(Picture { image, part, at }) = DESK.lock().picture.take() else { return };
            PANEL.with_borrow(|p| if let Some((p, l)) = p {
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                l.setFrame(part);
                unsafe { l.setContents(Some(&*(&*image as *const CGImage as *const AnyObject))) };
                CATransaction::commit();
                p.setFrameOrigin(CGPoint::new(at.0 as f64, high(m) - at.1 as f64 - SIZE.1 as f64));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Kontho's own typeface comes as WOFF2, which not every version of macOS may read.
    #[test] fn has_its_own_typeface() {
        let c = Canvas::new(1.0).unwrap();
        let name = |f: &CTFont| unsafe { f.family_name().to_string() };
        assert!(name(&c.face(13.0, false)).starts_with("Figtree"), "{}", name(&c.face(13.0, false)));
        let w = |t: &str, bold| c.words(t, 13.0, bold, 300.0).unwrap().w;
        assert!(w("Not now, thank you", true) > w("Not now, thank you", false)); // the weight is really used
    }
    #[test] fn breaks_lines_and_draws_other_scripts() {
        let c = Canvas::new(2.0).unwrap();
        let w = c.words("So the plan for tomorrow is simple: we meet at ten, আগে কথা বলব, then decide what to build first and who takes it.", 13.5, false, 470.0).unwrap();
        assert_eq!((w.lines.len(), w.h), (2, 40.0));
        c.begin([0.0, 0.0, SIZE.0, SIZE.1]); c.text(&w, 20.0, 20.0, [1.0; 3], 1.0, Some((30, 0.4))); c.end();
        assert!(unsafe { c.pixels() }.iter().filter(|p| **p >> 24 > 100).count() > 1000);
    }
}
