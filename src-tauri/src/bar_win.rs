//! The Windows part of the voice bar: text and shapes with Direct2D, and the see-through window.
use super::{Ev, Rect, Rgb, Screen, SIZE};
use crate::store::Res;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::core::{w, Interface};
use windows::Win32::Foundation::{SIZE as CSIZE, *};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::{DirectWrite::*, Dwm::DwmFlush, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Gdi::*};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

/// Text that is ready to draw: `w` with the space at its end, `ink` without
pub struct Words { l: IDWriteTextLayout, pub w: f32, pub ink: f32, pub h: f32 }

/// What the waves are drawn with: one colour, or a gradient
pub struct Dye(ID2D1Brush);

/// A picture in memory, 0xAARRGGBB with the colours already multiplied by the opacity. Positions are in css pixels.
pub struct Canvas {
    pub size: (i32, i32), pub scale: f32,
    dc: HDC, bmp: HBITMAP, bits: *mut u32, target: ID2D1DCRenderTarget, brush: ID2D1SolidColorBrush, brush2: ID2D1SolidColorBrush, stroke: ID2D1StrokeStyle,
    dw: IDWriteFactory, fonts: Option<IDWriteFontCollection>,
}
impl Drop for Canvas { fn drop(&mut self) { unsafe { let _ = DeleteDC(self.dc); let _ = DeleteObject(self.bmp.into()); } } }

/// Kontho's own typeface, unpacked in memory. Without it (old Windows) the bar uses Segoe UI.
unsafe fn figtree(dw: &IDWriteFactory) -> windows::core::Result<IDWriteFontCollection> {
    let f: IDWriteFactory5 = dw.cast()?;
    let s = f.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, super::WOFF.as_ptr() as _, super::WOFF.len() as u32)?;
    let (n, mut p, mut ctx) = (s.GetFileSize()?, std::ptr::null_mut(), std::ptr::null_mut());
    s.ReadFileFragment(&mut p, 0, n, &mut ctx)?;
    let data = std::slice::from_raw_parts(p as *const u8, n as usize).to_vec();
    s.ReleaseFileFragment(ctx);
    let l = f.CreateInMemoryFontFileLoader()?;
    f.RegisterFontFileLoader(&l)?;
    let file = l.CreateInMemoryFontFileReference(&f, data.as_ptr() as _, n as u32, None)?; // copies the data
    let b = f.CreateFontSetBuilder()?;
    b.AddFontFile(&file)?;
    f.CreateFontCollectionFromFontSet(&b.CreateFontSet()?)?.cast()
}

fn pt(x: f32, y: f32) -> Vector2 { Vector2 { X: x, Y: y } }
fn ink(b: &ID2D1SolidColorBrush, c: Rgb, a: f32) { unsafe { b.SetColor(&D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a }) } }
impl Canvas {
    pub fn new(scale: f32) -> Res<Canvas> { unsafe { Self::make(scale) }.map_err(|x| format!("The voice bar could not be drawn: {x}")) }
    unsafe fn make(scale: f32) -> windows::core::Result<Canvas> {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, usage: D2D1_RENDER_TARGET_USAGE_NONE, minLevel: D2D1_FEATURE_LEVEL_DEFAULT })?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        let brush2 = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        let stroke = d2d.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, dashStyle: D2D1_DASH_STYLE_SOLID, dashOffset: 0.0 }, None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fonts = figtree(&dw).ok();
        let mut c = Canvas { size: (0, 0), scale: 0.0, dc: CreateCompatibleDC(None), bmp: HBITMAP::default(), bits: std::ptr::null_mut(), target, brush, brush2, stroke, dw, fonts };
        c.fit(scale)?;
        Ok(c)
    }
    /// Does nothing if the scale is the same.
    pub fn resize(&mut self, scale: f32) { unsafe { let _ = self.fit(scale); } }
    unsafe fn fit(&mut self, scale: f32) -> windows::core::Result<()> {
        if self.scale == scale { return Ok(()) }
        let (w, h) = ((SIZE.0 * scale) as i32, (SIZE.1 * scale) as i32);
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        SelectObject(self.dc, bmp.into());
        if !self.bmp.is_invalid() { let _ = DeleteObject(self.bmp.into()); }
        (self.bmp, self.bits, self.size, self.scale) = (bmp, bits as *mut u32, (w, h), scale);
        self.target.BindDC(self.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
        self.target.SetDpi(96.0 * scale, 96.0 * scale);
        Ok(())
    }
    /// The picture itself. It lives as long as the canvas keeps its size.
    pub unsafe fn pixels(&self) -> &'static mut [u32] { let _ = GdiFlush(); std::slice::from_raw_parts_mut(self.bits, (self.size.0 * self.size.1) as usize) }
    pub fn words(&self, t: &str, size: f32, bold: bool, max: f32) -> Option<Words> {
        unsafe {
            let family = if self.fonts.is_some() { w!("Figtree Light") } else { w!("Segoe UI") };
            let f = self.dw.CreateTextFormat(family, self.fonts.as_ref(), if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_MEDIUM }, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en")).ok()?;
            let l = self.dw.CreateTextLayout(&t.encode_utf16().collect::<Vec<_>>(), &f, max, 9000.0).ok()?;
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, (size * 1.48).round(), (size * 1.1).round());
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m).ok()?;
            Some(Words { l, w: m.widthIncludingTrailingWhitespace, ink: m.width, h: m.height })
        }
    }
    /// Everything between `begin` and `end` stays inside this box: left, top, right, bottom.
    pub fn begin(&self, [left, top, right, bottom]: [f32; 4]) { unsafe { self.target.BeginDraw(); self.target.PushAxisAlignedClip(&D2D_RECT_F { left, top, right, bottom }, D2D1_ANTIALIAS_MODE_ALIASED); } }
    pub fn end(&self) { unsafe { self.target.PopAxisAlignedClip(); let _ = self.target.EndDraw(None, None); let _ = GdiFlush(); } }
    pub fn pill(&self, [x, y, w, h]: [f32; 4], r: f32, c: Rgb, a: f32) {
        ink(&self.brush, c, a);
        unsafe { self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &self.brush) }
    }
    /// The colour for `pills` and `trace`, to be used at once: the middle one, or with `flow` (left, wide) all three from left to right and back again, for ever.
    pub fn dye(&self, c: [Rgb; 3], a: f32, flow: Option<(f32, f32)>) -> Dye {
        let flowing = |(l, wide): (f32, f32)| -> windows::core::Result<ID2D1Brush> {
            let v = [0, 1, 2].map(|i| D2D1_GRADIENT_STOP { position: i as f32 / 2.0, color: D2D1_COLOR_F { r: c[i][0], g: c[i][1], b: c[i][2], a } });
            unsafe { self.target.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(l, 0.0), endPoint: pt(l + wide, 0.0) }, None, &self.target.CreateGradientStopCollection(&v, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_MIRROR)?)?.cast() }
        };
        if let Some(Ok(b)) = flow.map(flowing) { return Dye(b) }
        ink(&self.brush, c[1], a);
        Dye(self.brush.clone().into())
    }
    /// Boxes with round ends
    pub fn pills(&self, all: &[[f32; 4]], d: &Dye) {
        for &[x, y, w, h] in all { let r = w.min(h) / 2.0; unsafe { self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &d.0) } }
    }
    pub fn trace(&self, p: &[(f32, f32)], d: &Dye, wide: f32) { for q in p.windows(2) { unsafe { self.target.DrawLine(pt(q[0].0, q[0].1), pt(q[1].0, q[1].1), &d.0, wide, &self.stroke) } } }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Rgb, a: f32) { ink(&self.brush, c, a); unsafe { self.target.FillEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: r, radiusY: r }, &self.brush) } }
    pub fn lines(&self, p: &[(f32, f32)], c: Rgb, a: f32, wide: f32) { ink(&self.brush, c, a); for q in p.windows(2) { unsafe { self.target.DrawLine(pt(q[0].0, q[0].1), pt(q[1].0, q[1].1), &self.brush, wide, &self.stroke) } } }
    /// Text with its top left corner here. `fresh`: from this letter (UTF-16) on it is drawn with an opacity of its own.
    pub fn text(&self, t: &Words, x: f32, y: f32, c: Rgb, a: f32, fresh: Option<(u32, f32)>) {
        ink(&self.brush, c, a);
        unsafe {
            if let Some((from, b)) = fresh {
                ink(&self.brush2, c, b);
                let _ = t.l.SetDrawingEffect(None, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX });
                if a != b { let _ = t.l.SetDrawingEffect(&self.brush2, DWRITE_TEXT_RANGE { startPosition: from, length: u32::MAX - from }); }
            }
            self.target.DrawTextLayout(pt(x, y), &t.l, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }
}
/// Has the user asked for less movement?
pub fn less_motion() -> bool { let mut a = 1i32; unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut a as *mut i32 as _), Default::default()); } a == 0 }

// ---- the window
thread_local! { static EVENTS: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) }; }
unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ev = |e| EVENTS.with(|q| q.borrow_mut().push_back(e));
    let at = || ((lp.0 & 0xffff) as i16 as f32, (lp.0 >> 16 & 0xffff) as i16 as f32);
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize), // clicking the bar must not take the cursor out of the document
        WM_LBUTTONDOWN => { SetCapture(h); ev(Ev::Down(at().0, at().1)) }
        WM_LBUTTONUP => { let _ = ReleaseCapture(); ev(Ev::Up(at().0, at().1)) }
        WM_MOUSEMOVE => if wp.0 & 1 != 0 { ev(Ev::Pull(at().0, at().1)) },
        WM_RBUTTONUP => ev(Ev::Menu),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => ev(Ev::Moved),
        WM_SETCURSOR => { let _ = SetCursor(LoadCursorW(None, IDC_HAND).ok()); return LRESULT(1) }
        WM_CLOSE => return LRESULT(0),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

/// The uppermost real window on this screen: does it cover all of it?
pub fn filled(at: (i32, i32)) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    unsafe {
        let m = MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() { return false }
        let (s, mut next, mut n) = (i.rcMonitor, GetTopWindow(None), 0);
        while let Ok(h) = next {
            n += 1;
            if n > 2000 { break }
            next = GetWindow(h, GW_HWNDNEXT);
            let (style, ex) = (GetWindowLongPtrW(h, GWL_STYLE) as u32, GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            // small helpers and see-through layers of other programs, this bar among them, lie on top of everything
            if style & WS_VISIBLE.0 == 0 || style & WS_MINIMIZE.0 != 0 || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 { continue }
            let (mut r, mut cloaked) = (RECT::default(), 0u32);
            if GetWindowRect(h, &mut r).is_err() || r.right.min(s.right) - r.left.max(s.left) < 60 || r.bottom.min(s.bottom) - r.top.max(s.top) < 60 { continue }
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4); // on another desktop, or asleep
            if cloaked != 0 { continue }
            let mut c = [0u16; 64];
            let len = GetClassNameW(h, &mut c) as usize;
            let class = String::from_utf16_lossy(&c[..len]);
            if matches!(class.as_str(), "Progman" | "WorkerW") { return false } // the desktop
            if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") { continue }
            if r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom { return style & WS_CAPTION.0 != WS_CAPTION.0 || style & WS_MAXIMIZE.0 == 0 }
            if ex & WS_EX_TOPMOST.0 == 0 { return false } // a small window that stays on top, like a picture in a picture, does not end the film below it
        }
        false
    }
}

/// Wakes the bar from another thread.
#[derive(Clone)]
pub struct Bell(isize);
impl Bell { pub fn id(&self) -> isize { self.0 } pub fn ring(&self) { unsafe { let _ = PostMessageW(Some(HWND(self.0 as _)), WM_APP, WPARAM(0), LPARAM(0)); } } }
pub struct Ready;
/// What has to happen before the thread of the bar starts: nothing on Windows
pub fn prepare() -> Res<Ready> { Ok(Ready) }

/// A small see-through window that lies over everything and never takes the focus. It belongs to the thread that opened it.
pub struct Window(HWND);
impl Window {
    pub fn open(_: Ready) -> Res<Window> {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let class = w!("KonthoBar");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class, w!("Kontho bar"), WS_POPUP, 0, 0, 1, 1, None, None, None, None).map(Window).map_err(|x| x.to_string())
        }
    }
    pub fn bell(&self) -> Bell { Bell(self.0 .0 as isize) }
    /// What has happened to the window since the last time. None: it is over.
    pub fn events(&self) -> Option<VecDeque<Ev>> {
        let mut m = MSG::default();
        unsafe { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { if m.message == WM_QUIT { return None } DispatchMessageW(&m); } }
        Some(EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut())))
    }
    pub fn to_top(&self) { unsafe { let _ = SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
    /// Do clicks go through it?
    pub fn through(&self, on: bool) {
        unsafe {
            let s = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, if on { s | WS_EX_TRANSPARENT.0 as isize } else { s & !(WS_EX_TRANSPARENT.0 as isize) });
        }
    }
    pub fn show(&self, on: bool) { unsafe { let _ = ShowWindow(self.0, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }); } }
    /// Waits until the next picture is due, in step with the screen, at up to 144 pictures a second.
    pub fn next_frame(&self, last: Instant) {
        let t = Instant::now();
        loop { if unsafe { DwmFlush() }.is_err() || t.elapsed() < Duration::from_micros(300) { std::thread::sleep(Duration::from_millis(12)); } if last.elapsed() > Duration::from_micros(6_300) { break } }
    }
    /// Waits for one picture of the screen.
    pub fn beat(&self) { if unsafe { DwmFlush() }.is_err() { std::thread::sleep(Duration::from_millis(12)) } }
    /// Shows a menu at the mouse and waits for the answer. The app that was in front gets the keyboard back afterwards.
    pub fn menu(&self, items: &[&str]) -> Option<usize> {
        unsafe {
            let m = CreatePopupMenu().ok()?;
            for (i, t) in items.iter().enumerate() { let _ = AppendMenuW(m, MF_STRING, i + 1, &windows::core::HSTRING::from(*t)); }
            let (c, front, real) = (crate::win::cursor(), GetForegroundWindow(), crate::win::dry().is_none());
            if real { let _ = SetForegroundWindow(self.0); } // else a click elsewhere would not close it
            let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | TPM_CENTERALIGN, c.0, c.1, None, self.0, None).0;
            let _ = DestroyMenu(m);
            if real && !front.is_invalid() { let _ = SetForegroundWindow(front); }
            (n as usize).checked_sub(1)
        }
    }
    /// Sleeps until something happens, or this many milliseconds.
    pub fn rest(&self, ms: u32) { unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE); } }
    /// The screen that has this point; if none has it the nearest, or else the main one
    pub fn screen(&self, at: (i32, i32), nearest: bool) -> Option<Screen> {
        unsafe {
            let m = MonitorFromPoint(POINT { x: at.0, y: at.1 }, if nearest { MONITOR_DEFAULTTONEAREST } else { MONITOR_DEFAULTTOPRIMARY });
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(m, &mut i).as_bool() { return None }
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let (s, r) = (dx as f32 / 96.0, i.rcWork);
            Some(Screen { work: Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, scale: s, unit: s })
        }
    }
    /// Does something fill the whole screen that has this point? A window that is only large leaves the taskbar free, or keeps its title bar.
    pub fn covered(&self, at: (i32, i32)) -> bool {
        if crate::win::dry().is_some() { return std::env::var_os("KONTHO_FAKE_FILM").is_some_and(|p| std::path::Path::new(&p).exists()) } // not what the user is watching
        filled(at)
    }
    /// Puts the picture on the screen. `dirty`: only this part of it has changed.
    pub fn push(&self, c: &Canvas, at: (i32, i32), dirty: Option<Rect>) {
        unsafe {
            let _ = GdiFlush();
            let (size, zero, to) = (CSIZE { cx: c.size.0, cy: c.size.1 }, POINT::default(), POINT { x: at.0, y: at.1 });
            let dirty = dirty.map(|r| RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom });
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let i = UPDATELAYEREDWINDOWINFO { cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32, hdcDst: HDC::default(), pptDst: &to, psize: &size, hdcSrc: c.dc, pptSrc: &zero, crKey: COLORREF(0), pblend: &blend, dwFlags: ULW_ALPHA, prcDirty: dirty.as_ref().map_or(std::ptr::null(), |r| r) };
            let _ = UpdateLayeredWindowIndirect(self.0, &i);
        }
    }
}
