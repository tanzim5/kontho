//! The voice bar. Kontho draws it itself, pixel by pixel, so it needs no browser and no graphics chip: one small see-through
//! window, one thread, and a clock that stops when nothing moves.
use crate::store::Res;
use serde_json::Value;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(not(target_os = "macos"))] #[path = "bar_win.rs"] mod os;
#[cfg(target_os = "macos")] #[path = "bar_mac.rs"] mod os;
use os::{Canvas, Window, Words};

/// The size of the window in css pixels, and how far the pill stays from its edges (room for the light around it).
const SIZE: (f32, f32) = (560.0, 200.0);
const PAD: f32 = 18.0;
/// Kontho's own typeface
static WOFF: &[u8] = include_bytes!("../../ui/fonts/figtree-latin-wght-normal.woff2");

type Rgb = [f32; 3];
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
/// The usable part of a screen, how many dots of a picture make one css pixel, and how many units of the screen's coordinates do
pub struct Screen { pub work: Rect, pub scale: f32, pub unit: f32 }

// ---- colour, worked out in OKLCH so that every hue is equally bright. The settings page does the same in color.js.
fn rgb(l: f32, c0: f32, h: f32) -> Rgb {
    let (mut c, h) = (c0, h.to_radians());
    loop {
        let (a, b) = (c * h.cos(), c * h.sin());
        let (x, y, z) = ((l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3), (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3), (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3));
        let o = [4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z, -1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z, -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z];
        if c <= 0.0 || o.iter().all(|v| (-0.002..1.002).contains(v)) { return o.map(|v| { let v = v.clamp(0.0, 1.0); if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }) }
        c -= 0.004;
    }
}
/// "#rrggbb" to (strength, hue)
fn hue(hex: &str) -> (f32, f32) {
    let p = |i: usize| { let v = hex.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).unwrap_or(128) as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    let (r, g, b) = (p(1), p(3), p(5));
    let (l, m, s) = ((0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt(), (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt(), (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt());
    let (a, b) = (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s);
    (a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}
/// The colours of the bar as three stops from left to right, each (strength, hue). One colour fills all three; between two, the middle is worked out.
fn stops(color: &str, accent: &str) -> [(f32, f32); 3] {
    let v: Vec<_> = color.split(',').filter(|c| c.len() == 7 && c.starts_with('#')).map(hue).take(3).collect();
    match v[..] {
        [a] => [a; 3],
        [a, b] => {
            let (x, y) = ((a.0 * a.1.to_radians().cos() + b.0 * b.1.to_radians().cos()) / 2.0, (a.0 * a.1.to_radians().sin() + b.0 * b.1.to_radians().sin()) / 2.0);
            [a, (x.hypot(y), y.atan2(x).to_degrees().rem_euclid(360.0)), b]
        }
        [a, b, c] => [a, b, c],
        _ => [hue(theme(accent)); 3],
    }
}
/// Between which of the three stops 0..1 along the bar falls.
#[inline(always)] fn along(x: f32) -> (usize, f32) { let x = x.clamp(0.0, 1.0) * 2.0; let k = (x as usize).min(1); (k, x - k as f32) }
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t] }
/// The light in one colour, from the resting pill (0) to its palest (1). Like real light, the pale end leans to yellow or to cyan.
const STEPS: usize = 96;
fn light(c: f32, h: f32) -> [Rgb; STEPS] {
    let near = |to: f32| (to - h + 540.0).rem_euclid(360.0) - 180.0;
    let (k, y, z) = ((c / 0.14).min(1.0), near(95.0), near(205.0));
    let to = if y.abs() < z.abs() { y } else { z };
    let lean = to.signum() * (to.abs() * 0.5).min(36.0);
    let stops = [(0.0, 0.315, 0.07, 0.0), (0.28, 0.5, 0.105, 0.05), (0.55, 0.72, 0.1, 0.15), (0.8, 0.88, 0.06, 0.35), (1.0, 0.965, 0.025, 0.5)];
    std::array::from_fn(|i| {
        let t = i as f32 / (STEPS - 1) as f32;
        let j = stops.iter().rposition(|s| s.0 <= t).unwrap().min(3);
        let (a, b) = (stops[j], stops[j + 1]);
        let f = (t - a.0) / (b.0 - a.0);
        let v = |p: f32, q: f32| p + (q - p) * f;
        rgb(v(a.1, b.1), v(a.2, b.2) * k, h + lean * v(a.3, b.3))
    })
}
pub fn theme(name: &str) -> &'static str {
    match name { "forest" => "#1f9d63", "plum" => "#8b5cf6", "rose" => "#e8467c", "paper" => "#c4593a", "graphite" => "#8a8f98", _ => "#2f6bff" }
}

// ---- how loud the voice is
/// Loudness of the low, middle and high part of the voice since the last frame, 0..1, written by the microphone thread.
static HEARD: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// Microphones differ by a factor of a hundred. This follows how loud the speaker gets and how loud the room is, and maps
/// what lies in between to 0..1, so that a quiet microphone moves the bar as much as a loud one.
pub struct Ear { lo: [f32; 2], floor: f32, top: f32 }
static TOP: AtomicU32 = AtomicU32::new(0);
impl Default for Ear {
    fn default() -> Self { let t = f32::from_bits(TOP.load(Relaxed)); Ear { lo: [0.0; 2], floor: -60.0, top: if t < -5.0 { t } else { -36.0 } } } // the last level is a good first guess
}
impl Ear {
    /// 16 kHz sound in, [all, low, middle, high] out
    pub fn hear(&mut self, x: &[f32]) -> [f32; 4] {
        if x.is_empty() { return [0.0; 4] }
        let mut e = [0f32; 4];
        for &s in x {
            self.lo[0] += 0.13 * (s - self.lo[0]); self.lo[1] += 0.47 * (s - self.lo[1]); // about 350 and 1600 Hz
            let v = [s, self.lo[0], (self.lo[1] - self.lo[0]) * 1.6, (s - self.lo[1]) * 3.2]; // speech has less of the high parts
            for i in 0..4 { e[i] += v[i] * v[i] }
        }
        let secs = x.len() as f32 / 16000.0;
        let db = e.map(|e| 10.0 * (e / x.len() as f32 + 1e-10).log10());
        self.floor = if db[0] < self.floor { db[0].max(-75.0) } else { (self.floor + 4.0 * secs).min(-24.0) };
        self.top = if db[0] > self.top { self.top + (db[0] - self.top) * (1.0 - (-secs / 0.05).exp()) } else { (self.top - 1.2 * secs).max((self.floor + 16.0).max(-46.0)) };
        TOP.store(self.top.to_bits(), Relaxed);
        let low = (self.top - 24.0).max(self.floor + 6.0);
        db.map(|d| ((d - low) / (self.top - low).max(8.0)).clamp(0.0, 1.0))
    }
}
pub fn heard(v: [f32; 4]) { for (a, x) in HEARD.iter().zip(v) { let _ = a.try_update(Relaxed, Relaxed, |o| (f32::from_bits(o) < x).then(|| x.to_bits())); } }

// ---- motion
#[derive(Default, Clone, Copy)]
struct Spring { x: f32, v: f32 }
impl Spring {
    fn go(&mut self, to: f32, k: f32, c: f32, dt: f32) { let mut left = dt; while left > 0.0 { let s = left.min(0.006); self.v += ((to - self.x) * k - self.v * c) * s; self.x += self.v * s; left -= s; } }
    fn still(&self, to: f32, eps: f32) -> bool { (self.x - to).abs() < eps && self.v.abs() < eps * 12.0 }
}
fn ease(x: &mut f32, to: f32, secs: f32, dt: f32) -> bool { *x += (to - *x) * (1.0 - (-dt / secs).exp()); if (*x - to).abs() < 0.003 { *x = to; false } else { true } }

#[derive(Clone, Copy, PartialEq, Debug)]
enum State { Idle, Listening, Thinking, Done, Error, Ask }
#[derive(Clone, PartialEq, Default, Debug)]
/// `quiet`: out of sight while something fills the whole screen, like a film
/// `travel`: what was said wanders off to the left, instead of rising and falling in its place
pub struct Look { pub glow: bool, pub travel: bool, pub color: String, pub accent: String, pub place: String, pub show: bool, pub quiet: bool, pub keys: Vec<String> }

/// Where the bar sits, as parts of the usable screen: "bottom", "left", "right", or wherever it was dropped: "at:0.25,0.8".
fn spot(place: &str) -> (f32, f32) {
    let free = || { let (x, y) = place.strip_prefix("at:")?.split_once(',')?; let f = |v: &str| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0)); Some((f(x)?, f(y)?)) };
    match place { "left" => (0.0, 0.5), "right" => (1.0, 0.5), _ => free().unwrap_or((0.5, 1.0)) }
}

const BARS: usize = 27;
/// The distance from one wave to the next
const STEP: f32 = 3.9;
/// The time one wave stands for, and how thick it is: a silent one is just a dot
const BEAT: f32 = 0.072;
const DOT: f32 = 1.7;
/// In place: how soon the next wave, one step further out, follows
const RIPPLE: f32 = 0.03;
/// Half the height that is kept free for the pill, and how far that stays from the edge of the screen
const HALF: f32 = 18.0;
const EDGE: f32 = 12.0;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit { Go, Cancel, Finish, No, Yes, Body }

/// Everything the bar shows, and the pictures of it. Knows nothing about windows, so tests can look at it.
struct Painter {
    look: Look, c: Canvas,
    /// The middle of the pill in the window; and whether the window hangs below the pill, because there is no room above it
    cx: f32, below: bool,
    state: State, command: bool, hands: bool, meeting: bool, hover: bool, over: Option<Hit>, still: bool,
    text: String, yes: String, fresh: u32, serial: i32, age: f32,
    w: Spring, h: Spring, say: Spring, lines: Spring, wide: Spring, hint: f32, knobs: f32, ask: f32, tick: f32, wave: f32,
    /// How high every wave stands, and how loud it was just before, the newest first
    bars: [Spring; BARS + 1], past: [f32; BARS + 1], acc: f32, level: f32, loud: f32,
    voice: f32, blobs: [Spring; 5], band: [f32; 3], think: f32, pulse: f32, t: f32,
    pal: [[Rgb; STEPS]; 3], goal: [[Rgb; STEPS]; 3], inks: [Rgb; 3], inks_goal: [Rgb; 3], ink: Rgb, many: bool, flow: f32,
    grid: Vec<f32>, tide: Vec<f32>, kept: Vec<u32>, kept_as: [i32; 6], layout: Option<Words>, hints: Vec<(Words, bool)>, labels: Option<[Words; 2]>, was: Rect,
    #[cfg(test)] spent: [f64; 3],
}

impl Painter {
    fn new(scale: f32) -> Res<Painter> {
        let pal = light(0.2, 262.0);
        let mut p = Painter {
            look: Look::default(), c: Canvas::new(scale)?, cx: SIZE.0 / 2.0, below: false, state: State::Idle, command: false, hands: false, meeting: false, hover: false, over: None, still: false,
            text: String::new(), yes: String::new(), fresh: 0, serial: 0, age: 1.0, w: Spring { x: 40.0, v: 0.0 }, h: Spring { x: 8.0, v: 0.0 }, say: Spring::default(), lines: Spring::default(), wide: Spring::default(), hint: 0.0, knobs: 0.0, ask: 0.0, tick: 0.0, wave: 0.0,
            bars: [Spring::default(); BARS + 1], past: [0.0; BARS + 1], acc: 0.0, level: 0.0, loud: 0.0, voice: 0.0, blobs: [Spring::default(); 5], band: [0.0; 3], think: 0.0, pulse: 0.0, t: 0.0,
            pal: [pal; 3], goal: [pal; 3], inks: [[0.7, 0.8, 1.0]; 3], inks_goal: [[0.7, 0.8, 1.0]; 3], ink: [0.7, 0.8, 1.0], many: false, flow: 0.0, grid: vec![], tide: vec![], kept: vec![], kept_as: [0; 6], layout: None, hints: vec![], labels: None, was: Rect::default(),
            #[cfg(test)] spent: [0.0; 3],
        };
        p.anew();
        Ok(p)
    }
    fn resize(&mut self, scale: f32) { if self.c.scale != scale { self.c.resize(scale); self.anew() } }
    /// The canvas is new: nothing of the last picture is left.
    fn anew(&mut self) {
        let (w, h) = self.c.size;
        (self.kept, self.kept_as) = (vec![0; (w * h) as usize], [0; 6]);
        self.was = Rect { left: 0, top: 0, right: w, bottom: h };
    }

    // ---- what to show
    fn set_look(&mut self, l: Look) {
        if l.travel != self.look.travel { (self.past, self.acc) = ([0.0; BARS + 1], 0.0); }
        self.look = l;
        self.still = os::less_motion();
        let mut v: Vec<(&str, bool)> = vec![("Hold", false)];
        v.extend(self.look.keys.iter().map(|k| (k.as_str(), true)));
        v.push(("or click", false));
        self.hints = v.iter().filter_map(|(t, key)| self.c.words(t, if *key { 11.0 } else { 12.5 }, *key, 300.0).map(|l| (l, *key))).collect();
        self.paint_with();
    }
    fn paint_with(&mut self) {
        let mut c = stops(&self.look.color, &self.look.accent);
        let many = c[0] != c[1] || c[1] != c[2];
        let told = self.command && matches!(self.state, State::Listening | State::Thinking);
        self.inks_goal = c.map(|(c, h)| if many { rgb(0.74, c.min(0.2), h) } else { rgb(0.83, c.min(0.11), h) });
        if self.state == State::Error { c = [(0.2, 25.0); 3]; }
        else if told { let x = if (c[1].1 - 295.0).abs() < 25.0 { (0.14, 172.0) } else { (0.2, 295.0) }; c = [x; 3]; self.inks_goal = [rgb(0.86, 0.09, x.1); 3]; }
        self.goal = c.map(|(c, h)| light(c, h));
        if !self.look.glow { // the waves live on dark glass, with only a breath of the colour in it
            let (k, h) = c[1];
            let b = if told || self.state == State::Error { rgb(0.4, 0.14, h) } else { rgb(0.225, 0.018_f32.min(k), h) };
            for g in &mut self.goal { g[0] = b; }
        }
        self.many |= many; // until the last of the old colours has gone
    }
    fn set(&mut self, s: State) { self.state = s; if s != State::Listening { self.past = [0.0; BARS + 1]; } if s == State::Done { self.pulse = 1.0; self.tick = 0.0; } self.paint_with(); }
    fn tell(&mut self, t: &str) {
        if t.is_empty() { self.text.clear(); return } // keeps the words while the bubble fades
        // Only the end of a long dictation is shown. The cut moves in big steps, so that lines don't rewrap all the time.
        let n = t.chars().count();
        let from = if n > 700 { (n - 350) / 350 * 350 } else { 0 };
        let mut t: String = t.chars().skip(from).collect();
        if from > 0 { if let Some(i) = t.find(' ') { t.drain(..=i); } }
        if t == self.text { return }
        let (a, b): (Vec<u16>, Vec<u16>) = (self.text.encode_utf16().collect(), t.encode_utf16().collect());
        let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        // new words fade in; the ones that were there stay as they are
        self.fresh = b[..same].iter().rposition(|c| *c == 32).map_or(0, |i| i as u32);
        self.age = 0.0; self.serial = (self.serial + 1000) % 1_000_000;
        if let Some(l) = self.c.words(&t, 13.5, false, 470.0) {
            let (w, h) = (l.w.min(470.0) + 31.0, l.h.min(80.0) + 19.0);
            if self.say.x < 0.05 { self.wide = Spring { x: w, v: 0.0 }; self.lines = Spring { x: h, v: 0.0 }; }
            self.layout = Some(l);
        }
        self.text = t;
    }
    fn goal_size(&self) -> (f32, f32) {
        let g = self.look.glow;
        match self.state {
            State::Idle if self.hover => (self.hints.iter().map(|h| h.0.w + if h.1 { 12.0 } else { 0.0 } + 7.0).sum::<f32>() + 29.0, 36.0),
            State::Idle => (40.0, 8.0),
            State::Listening => (if self.hands { 188.0 } else if g { 136.0 } else { 130.0 }, 38.0),
            State::Thinking => (if g { 112.0 } else { 122.0 }, 34.0),
            State::Done => (56.0, 34.0),
            State::Error => (40.0, 13.0),
            State::Ask => (self.labels.as_ref().map_or(252.0, |l| l[0].w + l[1].w + 78.0).max(220.0), 40.0),
        }
    }
    /// The pill in css pixels: x, y, w, h
    fn pill(&self) -> [f32; 4] {
        let (w, h) = (self.w.x.max(8.0), self.h.x.max(6.0));
        [self.beside(w), if self.below { PAD } else { SIZE.1 - PAD - h }, w, h]
    }
    /// Where something this wide starts: around the middle of the pill, but inside the window, and so on the screen.
    fn beside(&self, w: f32) -> f32 { (self.cx - w / 2.0).min(SIZE.0 - PAD - w).max(PAD) }
    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let [px, py, w, h] = self.pill();
        if x < px - 4.0 || y < py - 6.0 || x > px + w + 4.0 || y > py + h + 6.0 { return None }
        match self.state {
            State::Idle => Some(Hit::Go),
            State::Listening if self.hands && x < px + 44.0 => Some(Hit::Cancel),
            State::Listening if self.hands && x > px + w - 44.0 => Some(Hit::Finish),
            State::Ask => { let l = self.labels.as_ref()?; Some(if x < px + 6.0 + l[0].w + 30.0 { Hit::No } else { Hit::Yes }) }
            _ => Some(Hit::Body),
        }
    }

    // ---- time
    /// Moves everything on by `dt` seconds. False once there is nothing left to move.
    fn step(&mut self, dt: f32, ear: [f32; 4]) -> bool {
        use State::*;
        let dt = dt.min(0.05);
        let (talk, think) = (self.state == Listening, self.state == Thinking);
        let mut busy = talk || think;
        self.t += dt;
        let (w, h) = self.goal_size();
        if self.still { self.w = Spring { x: w, v: 0.0 }; self.h = Spring { x: h, v: 0.0 }; }
        self.w.go(w, 560.0, 36.0, dt); self.h.go(h, 560.0, 39.0, dt);
        busy |= !self.w.still(w, 0.1) || !self.h.still(h, 0.1);
        let on = !self.text.is_empty() as u8 as f32;
        self.say.go(on, 560.0, if on > 0.0 { 40.0 } else { 44.0 }, dt); busy |= !self.say.still(on, 0.004);
        if let (Some(l), true) = (&self.layout, on > 0.0) {
            let (w, h) = (l.ink.min(470.0) + 31.0, l.h.min(80.0) + 19.0);
            self.wide.go(w, 340.0, 34.0, dt); self.lines.go(h, 340.0, 34.0, dt);
            busy |= !self.wide.still(w, 0.2) || !self.lines.still(h, 0.2) || self.age < 1.0;
        }
        self.age = (self.age + dt / 0.22).min(1.0);
        busy |= ease(&mut self.hint, (self.state == Idle && self.hover) as u8 as f32, 0.07, dt);
        busy |= ease(&mut self.knobs, (talk && self.hands) as u8 as f32, 0.07, dt);
        busy |= ease(&mut self.ask, (self.state == Ask) as u8 as f32, 0.07, dt);
        busy |= ease(&mut self.tick, (self.state == Done) as u8 as f32, 0.09, dt);
        busy |= ease(&mut self.wave, matches!(self.state, Listening | Thinking) as u8 as f32, 0.04, dt);
        busy |= ease(&mut self.think, think as u8 as f32, 0.25, dt);
        busy |= ease(&mut self.pulse, 0.0, 0.28, dt);
        let k = 1.0 - (-dt / 0.12).exp();
        for (p, g) in self.pal.iter_mut().flatten().zip(self.goal.iter().flatten()) { *p = mix(*p, *g, k); busy |= (0..3).any(|j| (p[j] - g[j]).abs() > 0.004); }
        for (p, g) in self.inks.iter_mut().zip(self.inks_goal) { *p = mix(*p, g, k); busy |= (0..3).any(|j| (p[j] - g[j]).abs() > 0.004); }
        self.ink = self.inks[1];
        if !busy { self.pal = self.goal; self.inks = self.inks_goal; self.many = self.inks[0] != self.inks[1] || self.inks[1] != self.inks[2]; }
        if (talk || think) && !self.still { self.flow = (self.flow + dt * (0.07 + 0.28 * self.voice)).rem_euclid(2.0); }
        // the voice: quick to rise, slow to fall
        let ear = if talk { ear } else { [0.0; 4] };
        self.level = self.level.max(ear[0]);
        let up = self.level > self.loud;
        ease(&mut self.loud, self.level, if up { 0.03 } else { 0.11 }, dt);
        self.level *= (-dt / 0.06).exp();
        let to = if talk { (self.loud * 1.35).min(1.0) } else { 0.0 };
        let secs = if to > self.voice { 0.05 } else if talk { 0.42 } else { 0.14 };
        busy |= ease(&mut self.voice, to, secs, dt);
        for i in 0..3 { let e = ear[i + 1]; let secs = if e > self.band[i] { 0.03 } else { 0.16 }; ease(&mut self.band[i], e, secs, dt); }
        for (i, b) in self.blobs.iter_mut().enumerate() {
            let band = [1, 0, 2, 0, 1][i];
            let sway = 0.62 + 0.38 * (self.t * [1.3, 1.9, 1.1, 1.6, 1.45][i] + i as f32 * 1.7).sin();
            let to = if talk { self.band[band] * sway } else { 0.0 };
            b.go(to, if to > b.x { 150.0 } else { 46.0 }, if to > b.x { 19.0 } else { 11.5 }, dt);
            busy |= !b.still(to, 0.004);
        }
        // The waves are a line of dots. In place, loudness runs from the middle to both ends, and every wave has a strength of its
        // own that changes slowly. Travelling, what is being said grows at the right end, keeps its height and wanders to the left.
        let travel = self.look.travel;
        if talk && !travel {
            self.acc += dt;
            while self.acc >= RIPPLE { self.acc -= RIPPLE; self.past.copy_within(0..BARS, 1); self.past[0] = self.level; }
        } else if talk {
            self.acc += dt;
            while self.acc >= BEAT { self.acc -= BEAT; self.past.copy_within(0..BARS, 1); self.past[0] = 0.0; self.bars.copy_within(0..BARS, 1); self.bars[0] = Spring::default(); }
            self.past[0] += (self.level - self.past[0]) * (1.0 - (-dt / 0.035).exp());
        }
        for i in 0..=BARS {
            let d = (i as f32 - (BARS - 1) as f32 / 2.0).abs();
            let to = if talk && !travel {
                let (j, f) = ((d / 1.6) as usize, (d / 1.6).fract());
                let s = self.past[j] + (self.past[j + 1] - self.past[j]) * f;
                let own = 0.62 + 0.38 * (i as f32 * 2.4 + if self.still { 0.0 } else { self.t * 2.6 }).sin();
                DOT + ((s - 0.06).max(0.0) / 0.94).powf(1.3) * 17.0 * own * (0.3 + 0.7 * (d / (BARS as f32 / 2.0 + 1.0) * std::f32::consts::FRAC_PI_2).cos())
            } else if talk {
                DOT + ((self.past[i] - 0.06).max(0.0) / 0.94).powf(1.6) * 16.5
            } else if think { if self.still { 4.0 } else { DOT + (self.t * 4.6 + i as f32 * 0.34).sin().max(0.0).powi(3) * 6.0 } } else { 0.0 };
            self.bars[i].go(to, 300.0, 34.0, dt);
            busy |= !self.bars[i].still(to, 0.06);
        }
        busy
    }

    // ---- pixels
    /// Draws the bar and returns the part of the picture that changed.
    fn draw(&mut self) -> Rect {
        let (sc, (bw, bh)) = (self.c.scale, self.c.size);
        let [px, py, pw, ph] = self.pill();
        let halo = (self.voice * self.look.glow as u8 as f32).max(self.think * 0.4).max(self.pulse * 0.5) * self.look.glow as u8 as f32;
        let m = if halo > 0.01 { 32.0 } else { 14.0 };
        let mut now = Rect { left: ((px - m) * sc) as i32, top: ((py - m) * sc) as i32, right: ((px + pw + m) * sc) as i32 + 1, bottom: if self.below { ((py + ph + m) * sc) as i32 + 1 } else { bh } };
        if self.meeting { now.right = now.right.max(((px + pw + 24.0) * sc) as i32); }
        let sa = self.say.x.clamp(0.0, 1.0);
        let bub = (sa > 0.004 && self.layout.is_some()).then(|| {
            let (w, h) = (self.wide.x, self.lines.x);
            let slide = (1.0 - self.say.x) * 9.0;
            [self.beside(w), if self.below { py + ph + 11.0 - slide } else { py - 11.0 - h + slide }, w, h]
        });
        if let Some([x, y, w, h]) = bub { now = Rect { left: now.left.min(((x - 18.0) * sc) as i32), top: now.top.min(((y - 16.0) * sc) as i32), right: now.right.max(((x + w + 18.0) * sc) as i32 + 1), bottom: now.bottom.max(((y + h + 18.0) * sc) as i32 + 1) }; }
        now = Rect { left: now.left.max(0), top: now.top.max(0), right: now.right.min(bw), bottom: now.bottom.min(bh) };
        let r = Rect { left: now.left.min(self.was.left), top: now.top.min(self.was.top), right: now.right.max(self.was.right), bottom: now.bottom.max(self.was.bottom) };
        self.was = now;
        let px_ = unsafe { self.c.pixels() };
        // The bubble changes only when words arrive: draw it once, keep it, and put it back for every picture in between.
        let key = bub.map_or([0; 6], |b| [(b[0] * sc * 4.0) as i32, (b[1] * sc * 4.0) as i32, (b[2] * sc * 4.0) as i32, (b[3] * sc * 4.0) as i32, (sa * 400.0) as i32, (self.age * 200.0) as i32 + self.serial]);
        let span = |y: i32| (y * bw + r.left) as usize..(y * bw + r.right) as usize;
        if key != self.kept_as {
            for y in r.top..r.bottom { px_[span(y)].fill(0); }
            if let Some(b) = bub { bubble(px_, bw, now, b.map(|v| v * sc), 16.0 * sc, sc, sa); self.speech(b, sa); }
            for y in r.top..r.bottom { self.kept[span(y)].copy_from_slice(&px_[span(y)]); }
            self.kept_as = key;
        } else { for y in r.top..r.bottom { px_[span(y)].copy_from_slice(&self.kept[span(y)]); } }
        #[cfg(test)] let t0 = Instant::now();
        self.glass(px_, bw, now, [px, py, pw, ph].map(|v| v * sc), halo);
        #[cfg(test)] let t1 = Instant::now();
        self.ink_layer([px, py, pw, ph]);
        #[cfg(test)] { self.spent[0] += (t1 - t0).as_secs_f64(); self.spent[1] += t1.elapsed().as_secs_f64(); }
        r
    }
    /// The pill itself, with the light in it and around it.
    fn glass(&mut self, out: &mut [u32], stride: i32, r: Rect, [x, y, w, h]: [f32; 4], halo: f32) {
        #[cfg(test)] let t00 = Instant::now();
        let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        let sc = self.c.scale;
        let lit = self.look.glow && (self.voice > 0.004 || self.think > 0.004 || self.pulse > 0.004 || self.state == State::Error);
        // The light has no sharp edges, so it is worked out for one point in nine and spread in between.
        let cell = (3.0 * sc / 1.5).round().max(2.0);
        let (gw, gh) = ((w / cell) as usize + 3, (h / cell) as usize + 3);
        if lit {
            self.grid.resize(gw * gh, 0.0);
            let (t, e) = (self.t, self.voice);
            for j in 0..gh {
                let v = 1.0 - (j as f32 * cell) / h; // 0 at the bottom, 1 at the top
                for i in 0..gw {
                    let a0 = (i as f32 * cell - hw) / hw;
                    let a = a0 + 0.07 * (v * 2.6 + t * 0.8).sin() + 0.045 * (a0 * 3.7 - t * 1.05).sin();
                    let d = -sdf(i as f32 * cell - hw, j as f32 * cell - hh, hw, hh) / h; // how deep inside
                    let low = 1.0 - smooth(0.0, 1.05, v);
                    // it seeps in from the rim, most of all from below
                    let mut l = e * 0.66 * (-d.max(0.0) / (0.13 + 0.17 * low)).exp() * (0.42 + 0.58 * low);
                    // and rises where the voice pushes it up
                    let mut lift = 0.0;
                    for (k, b) in self.blobs.iter().enumerate() {
                        let at = [-0.66, -0.3, 0.03, 0.36, 0.7][k] + 0.13 * (t * [0.7, 0.53, 0.61, 0.47, 0.66][k] + k as f32 * 2.0).sin();
                        let q = (a - at) / [0.3, 0.36, 0.3, 0.36, 0.28][k];
                        lift += b.x.max(0.0) * (-q * q).exp();
                    }
                    let top = 0.04 + 0.74 * (1.0 - (-lift * 1.0).exp());
                    let body = 0.93 * (1.0 - (-lift * 2.2).exp()) / (1.0 + ((v - top) / (0.135 + 0.05 * lift.min(1.2))).exp());
                    l = 1.0 - (1.0 - l) * (1.0 - body);
                    // thinking: one soft glow walks from side to side; done: a single breath
                    let q = (a - 0.72 * (t * 2.6).sin()) / 0.42;
                    l = 1.0 - (1.0 - l) * (1.0 - self.think * 0.62 * (-q * q).exp() * (-v * 1.1).exp()) * (1.0 - self.pulse * 0.6 * (-v * 0.9).exp());
                    if self.state == State::Error { l = l.max(0.42) }
                    self.grid[j * gw + i] = l;
                }
            }
        }
        #[cfg(test)] { self.spent[2] += t00.elapsed().as_secs_f64(); }
        let idle = self.state == State::Idle && !self.hover;
        let edge = if idle { 0.44 } else if self.look.glow { 0.13 } else { 0.17 };
        let flat = { let mut p = 0; over(&mut p, self.pal[1][0], 1.0, 0.0); p };
        // Several colours lie in the glass like ink in water: where each point falls between them bends and drifts with the time and the voice.
        let many = self.many && self.look.glow;
        if many {
            self.tide.resize(gw * gh, 0.0);
            let (t, pi) = (self.t, std::f32::consts::PI);
            for j in 0..gh { for i in 0..gw {
                let (a, v) = ((i as f32 * cell - hw) / hw, 1.0 - (j as f32 * cell) / h);
                let m = 0.5 + 0.46 * a + 0.17 * (v * 2.3 + a * 1.4 + t * 0.9).sin() + 0.1 * (a * 3.1 - v * 1.6 - t * 1.3).sin() + self.flow;
                self.tide[j * gw + i] = 0.5 - 0.5 * (m * pi).cos(); // turns around gently at both ends, so it can drift for ever
            } }
        }
        let reach = 0.30 * 42.0 * sc;
        let edge_out = PAD * sc; // the window ends here
        let around: Vec<(f32, f32)> = (0..(34.0 * sc * 2.0) as usize + 2).map(|i| {
            let o = i as f32 / 2.0;
            let fade = 1.0 - smooth(0.45, 1.0, o / edge_out.max(18.0 * sc).min(32.0 * sc));
            (halo * 0.36 * (-o / reach).exp() * fade, 0.2 * (-o / (4.5 * sc)).exp() * fade)
        }).collect();
        for yy in r.top.max((cy - hh - 33.0 * sc) as i32)..r.bottom {
            let fy = yy as f32 + 0.5 - cy;
            let row = &mut out[(yy * stride) as usize..((yy + 1) * stride) as usize];
            let low = 0.55 + 0.45 * smooth(-1.4, 1.2, fy / hh);
            let far = if halo > 0.004 { 32.0 } else { 14.0 } * sc;
            for xx in r.left.max((cx - hw - far) as i32)..r.right.min((cx + hw + far) as i32 + 1) {
                let fx = xx as f32 + 0.5 - cx;
                let d = sdf(fx, fy, hw, hh);
                if d > far { continue }
                if !lit && !many && d < -2.0 * sc { row[xx as usize] = flat; continue }
                let (gx, gy) = (((fx + hw) / cell).clamp(0.0, (gw - 2) as f32), ((fy + hh) / cell).clamp(0.0, (gh - 2) as f32));
                let (i, j) = (gx as usize, gy as usize);
                let (u, v) = (gx - i as f32, gy - j as f32);
                let read = |g: &[f32]| (g[j * gw + i] * (1.0 - u) + g[j * gw + i + 1] * u) * (1.0 - v) + (g[(j + 1) * gw + i] * (1.0 - u) + g[(j + 1) * gw + i + 1] * u) * v;
                let (stop, part) = if many { along(read(&self.tide)) } else { (0, 0.0) };
                let of = |q: f32| { // the colour of this place at brightness q
                    let q = q.clamp(0.0, 1.0) * (STEPS - 1) as f32; let n = (q as usize).min(STEPS - 2);
                    let one = |p: &[Rgb; STEPS]| mix(p[n], p[n + 1], q - n as f32);
                    if part > 0.0 { mix(one(&self.pal[stop]), one(&self.pal[stop + 1]), part) } else { one(&self.pal[stop]) }
                };
                let inside = (0.5 - d).clamp(0.0, 1.0);
                let (mut c, mut a) = ([0f32; 3], 0f32);
                if inside < 1.0 {
                    let o = d.max(0.0) * 2.0; let i = o as usize; let (p, q, f) = (around[i], around[i + 1], o - i as f32);
                    let g = (p.0 + (q.0 - p.0) * f) * low;
                    let s = p.1 + (q.1 - p.1) * f; // a trace of shadow, so that it stands out on white too
                    a = g + s * (1.0 - g);
                    if g > 0.001 { c = of(0.62).map(|v| v * g); }
                }
                if inside > 0.0 {
                    let mut p = of(if lit { read(&self.grid) } else { 0.0 });
                    let line = (1.0 - (d + 0.6 * sc).abs() / (0.75 * sc)).max(0.0) * edge * (1.0 - 0.35 * smooth(-1.0, 1.0, fy / hh)); // a thin edge, like glass
                    p = mix(p, [1.0; 3], line);
                    a = inside + a * (1.0 - inside);
                    for k in 0..3 { c[k] = p[k] * inside + c[k] * (1.0 - inside) }
                }
                if a > 0.0 { let n = grain(xx, yy); over(&mut row[xx as usize], c, a, n) }
            }
        }
        if self.meeting { // a small red light while notes are being taken
            let (dx, dy, rad) = (cx + hw + 10.0 * sc, cy, 4.0 * sc);
            for yy in (dy - rad - 1.0) as i32..(dy + rad + 2.0) as i32 { for xx in (dx - rad - 1.0) as i32..(dx + rad + 2.0) as i32 {
                let a = (rad + 0.5 - (xx as f32 + 0.5 - dx).hypot(yy as f32 + 0.5 - dy)).clamp(0.0, 1.0);
                if a > 0.0 && xx >= 0 && xx < stride && (yy * stride + xx) < out.len() as i32 { over(&mut out[(yy * stride + xx) as usize], [0.88 * a, 0.3 * a, 0.22 * a], a, 0.0) }
            } }
        }
    }
    fn speech(&self, [x, y, w, h]: [f32; 4], a: f32) {
        let Some(l) = &self.layout else { return };
        self.c.begin([x, y + 7.0, x + w, y + h - 6.0]);
        self.c.text(l, x + 15.5, y + h - 9.5 - l.h, [0.96, 0.965, 0.98], a, Some((self.fresh, a * (0.15 + 0.85 * self.age)))); // the newest line is always in view
        self.c.end();
    }
    /// Waves and signs in the pill.
    fn ink_layer(&self, [x, y, w, h]: [f32; 4]) {
        let (t, cx, cy) = (&self.c, x + w / 2.0, y + h / 2.0);
        let white = [0.96f32, 0.965, 0.98];
        t.begin([x, y, x + w, y + h]);
        // Everything in the colour of the bar: plain, or a gradient `wide` pixels wide that flows along while someone speaks.
        let dye = |c: [Rgb; 3], a: f32, wide: f32| t.dye(c, a, self.many.then(|| (cx - wide / 2.0 - self.flow * wide, wide)));
        if self.state == State::Idle && self.hint < 1.0 && !self.look.glow { t.pills(&[[cx - 9.5, cy - 1.0, 19.0, 2.0]], &dye(self.inks, 1.0 - self.hint, 19.0)); }
        if !self.look.glow {
            let mut waves = Vec::with_capacity(BARS + 1);
            for (i, b) in self.bars.iter().enumerate() {
                if !self.look.travel && i == BARS { continue }
                let p = i as f32 + if self.still || !self.look.travel { 1.0 - 0.5 * self.still as u8 as f32 * self.look.travel as u8 as f32 } else { self.acc / BEAT };
                let end = if self.look.travel { (p / 1.5).min(((BARS + 1) as f32 - p) / 4.0).clamp(0.0, 1.0) } else { 1.0 }; // travelling, they come and go at the ends without a jump
                let (bx, hh, bw) = (cx + ((BARS + 1) as f32 / 2.0 - p) * STEP, b.x.min(h - 10.0) * end, DOT * end.sqrt());
                if hh > 0.2 { waves.push([bx - bw / 2.0, cy - hh / 2.0, bw, hh]); }
            }
            t.pills(&waves, &dye(self.inks, 1.0, BARS as f32 * STEP));
        }
        if self.hint > 0.01 {
            let total: f32 = self.hints.iter().map(|h| h.0.w + if h.1 { 12.0 } else { 0.0 } + 7.0).sum::<f32>() - 7.0;
            let mut at = cx - total / 2.0;
            for (l, key) in &self.hints {
                if *key { t.pill([at, cy - 10.0, l.w + 12.0, 20.0], 5.5, [1.0; 3], 0.15 * self.hint); at += 6.0; }
                t.text(l, at, cy - if *key { 8.0 } else { 9.5 }, white, self.hint, None);
                at += l.w + if *key { 13.0 } else { 7.0 };
            }
        }
        if self.knobs > 0.01 {
            let (k, r, dark) = (self.knobs, 14.5, [0.09f32, 0.1, 0.13]);
            let (a, b) = (x + 21.0, x + w - 21.0);
            let hot = |h: Hit| self.over == Some(h);
            t.dot(a, cy, r, if self.look.glow { [0.03, 0.04, 0.08] } else { [1.0; 3] }, k * if self.look.glow { if hot(Hit::Cancel) { 0.6 } else { 0.36 } } else if hot(Hit::Cancel) { 0.22 } else { 0.11 });
            t.lines(&[(a - 4.0, cy - 4.0), (a + 4.0, cy + 4.0)], white, k, 1.7); t.lines(&[(a + 4.0, cy - 4.0), (a - 4.0, cy + 4.0)], white, k, 1.7);
            t.dot(b, cy, r, if hot(Hit::Finish) { [1.0; 3] } else { mix(self.ink, [1.0; 3], if self.look.glow { 0.55 } else { 0.1 }) }, k);
            t.lines(&[(b - 4.8, cy + 0.6), (b - 1.6, cy + 3.8), (b + 5.0, cy - 3.8)], dark, k, 1.9);
        }
        if self.tick > 0.01 { // the tick draws itself, in the colour of the bar
            let (a, b, e) = ((cx - 6.6, cy + 0.4), (cx - 2.0, cy + 5.0), (cx + 7.2, cy - 5.2));
            let (f, g) = ((self.tick / 0.35).min(1.0), ((self.tick - 0.35) / 0.65).clamp(0.0, 1.0));
            let c = if self.look.glow { self.inks.map(|c| mix(c, [1.0; 3], 0.6)) } else { self.inks };
            let mut p = vec![a, (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)];
            if g > 0.0 { p.push((b.0 + (e.0 - b.0) * g, b.1 + (e.1 - b.1) * g)); }
            t.trace(&p, &dye(c, if self.state == State::Done { 1.0 } else { self.tick }, 26.0), 2.3);
        }
        if let (true, Some(l)) = (self.ask > 0.01, &self.labels) {
            let (a, inner) = (self.ask, w - 13.0);
            let left = (l[0].w + 30.0).min(inner * 0.6);
            for (i, (bx, bw, hit)) in [(x + 4.0, left, Hit::No), (x + 9.0 + left, inner - left, Hit::Yes)].into_iter().enumerate() {
                let hot = self.over == Some(hit);
                let (c, o) = if i == 0 { ([1.0; 3], a * if hot { 0.2 } else { 0.11 }) } else { (if hot { [1.0; 3] } else { mix(self.ink, [1.0; 3], 0.15) }, a) };
                t.pill([bx, y + 4.0, bw, h - 8.0], (h - 8.0) / 2.0, c, o);
                t.text(&l[i], bx + (bw - l[i].w) / 2.0, cy - 9.5, if i == 0 { white } else { [0.09, 0.1, 0.13] }, a, None);
            }
        }
        t.end();
    }
}
/// Distance to the edge of a pill with half sizes hw, hh; negative inside.
#[inline(always)] fn sdf(x: f32, y: f32, hw: f32, hh: f32) -> f32 { let q = (x.abs() - (hw - hh)).max(0.0); (q * q + y * y).sqrt() - hh }
#[inline(always)] fn smooth(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
/// A fixed pattern of tiny differences: without it, soft light shows steps on a screen.
#[inline(always)] fn grain(x: i32, y: i32) -> f32 { let v = 52.982_92 * (0.067_110_56 * x as f32 + 0.005_837_15 * y as f32).fract(); v.fract() - 0.5 }
/// Puts a colour (already multiplied by its opacity) over a pixel.
#[inline(always)] fn over(p: &mut u32, c: Rgb, a: f32, n: f32) {
    let k = 1.0 - a;
    let ch = |s: u32| ((*p >> s) & 255) as f32 * k;
    let al = (a * 255.0 + ch(24) + 0.5).min(255.0);
    let q = |v: f32, s: u32| (v * 255.0 + ch(s) + 0.5 + n).clamp(0.0, al) as u32;
    *p = (al as u32) << 24 | q(c[0], 16) << 16 | q(c[1], 8) << 8 | q(c[2], 0);
}
/// The bubble with words above the pill.
fn bubble(out: &mut [u32], stride: i32, r: Rect, [x, y, w, h]: [f32; 4], rad: f32, sc: f32, a: f32) {
    let (cx, cy, rad) = (x + w / 2.0, y + h / 2.0, rad.min(h / 2.0));
    let (hx, hy) = (w / 2.0 - rad, h / 2.0 - rad);
    for yy in r.top..r.bottom.min((y + h + 14.0 * sc) as i32) {
        let fy = yy as f32 + 0.5 - cy;
        for xx in r.left..r.right {
            let fx = xx as f32 + 0.5 - cx;
            let d = { let (p, q) = (fx.abs() - hx, fy.abs() - hy); p.max(0.0).hypot(q.max(0.0)) + p.max(q).min(0.0) - rad };
            if d > 14.0 * sc { continue }
            let i = (0.5 - d).clamp(0.0, 1.0) * 0.95;
            let s = 0.17 * (-d.max(0.0) / (4.5 * sc)).exp() * (1.0 - i) * smooth(14.0 * sc, 6.0 * sc, d);
            over(&mut out[(yy * stride + xx) as usize], [0.1 * i * a, 0.106 * i * a, 0.128 * i * a], (i + s) * a, 0.0);
        }
    }
}

// ---- the window
enum Cmd { Say(Value, Instant), Look(Look), At((i32, i32)), Demo }
#[derive(Clone)]
pub struct Bar { tx: mpsc::Sender<Cmd>, bell: os::Bell }
/// The mouse, with the place in the window: pressed, let go, pulled along while pressed, the other button; or the screens have changed
pub enum Ev { Down(f32, f32), Up(f32, f32), Pull(f32, f32), Menu, #[cfg(target_os = "macos")] Chosen(usize), Moved }

impl Bar {
    /// Starts the bar on a thread of its own. `act` is called for clicks, with "handsFree", "stop", "cancel", "offerYes", "offerNo",
    /// "place:at:0.25,0.8" (or "place:bottom") after a drag, and "snooze", "pasteLast" or "open" from its menu.
    pub fn start(look: Look, act: impl Fn(&str) + Send + 'static) -> Res<Bar> {
        let ((tx, rx), (up, ready)) = (mpsc::channel(), mpsc::channel());
        let ready_window = os::prepare()?;
        std::thread::Builder::new().name("bar".into()).spawn(move || {
            match Window::open(ready_window).and_then(|h| Ok((h, Painter::new(1.0)?))) {
                Ok((h, p)) => { let _ = up.send(Ok(h.bell())); Live { drawn: 0, asked: None, h, p, look, at: (i32::MIN, 0), unit: 1.0, follow: Instant::now(), hide: None, film: false, shown: false, through: true, press: None, grab: None, pulled: false, demo: None, act: Box::new(act) }.run(rx) }
                Err(x) => { let _ = up.send(Err(x)); }
            }
        }).map_err(crate::store::e)?;
        let bell = ready.recv().map_err(crate::store::e)??;
        if crate::win::dry().is_some() { println!("[bar window] {}", bell.id()); }
        Ok(Bar { tx, bell })
    }
    fn send(&self, c: Cmd) { let _ = self.tx.send(c); self.bell.ring(); }
    /// {"state": "idle" | "listening" | "partial" | "thinking" | "done" | "error" | "ask" | "meeting", …}
    pub fn say(&self, v: Value) { if crate::win::dry().is_some() { println!("[bar] {v}"); } self.send(Cmd::Say(v, Instant::now())) }
    pub fn look(&self, l: Look) { self.send(Cmd::Look(l)) }
    /// Go to the screen that has this point.
    pub fn go(&self, at: (i32, i32)) { self.send(Cmd::At(at)) }
    /// Move as if someone were speaking, to try out a look.
    pub fn demo(&self) { self.send(Cmd::Demo) }
}

struct Live { drawn: u32, /** when the message came that the next picture answers */ asked: Option<Instant>, h: Window, p: Painter, look: Look, at: (i32, i32), unit: f32, follow: Instant, hide: Option<Instant>, film: bool, shown: bool, through: bool, press: Option<Hit>, grab: Option<((i32, i32), (i32, i32))>, pulled: bool, demo: Option<Instant>, act: Box<dyn Fn(&str)> }
impl Live {
    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        self.p.set_look(self.look.clone());
        self.place(crate::win::cursor());
        let (mut last, mut moving, mut tops) = (Instant::now(), true, 0u32);
        loop {
            let Some(events) = self.h.events() else { return };
            let mut fresh = moving;
            loop { match rx.try_recv() {
                Ok(c) => { fresh = true; self.take(c) }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return,
            } }
            for e in events { fresh |= self.event(e) }
            if self.hide.is_some_and(|t| t <= Instant::now()) { self.hide = None; fresh = true; if self.p.state == State::Ask { (self.act)("offerNo") } self.p.set(State::Idle); self.p.tell(""); if crate::win::dry().is_some() { println!("[bar] {{\"state\":\"idle\"}}"); } }
            if self.demo.is_some_and(|t| t.elapsed().as_secs_f32() > 4.2) { self.demo = None; fresh = true; self.p.set(State::Idle); }
            let near = self.cursor(&mut fresh);
            if self.follow.elapsed() > Duration::from_millis(1500) {
                self.follow = Instant::now();
                if self.p.state == State::Idle && self.grab.is_none() { self.place(crate::win::cursor()); tops += 1; if tops % 8 == 0 { self.h.to_top(); } } // others that want to be on top may have covered it
                if self.grab.is_none() { fresh |= self.look_around(); }
            }
            if fresh {
                let now = Instant::now();
                let dt = if moving { (now - last).as_secs_f32() } else { 1.0 / 60.0 };
                last = now;
                let mut ear = [0f32; 4];
                for (e, a) in ear.iter_mut().zip(&HEARD) { *e = f32::from_bits(a.swap(0, Relaxed)); }
                if let Some(t) = self.demo { ear = pretend(t.elapsed().as_secs_f32()); }
                moving = self.p.step(dt, ear);
                self.show();
                if moving { self.h.next_frame(last); continue; }
            }
            let mut wait = if near { 50 } else { 160 };
            if let Some(t) = self.hide { wait = wait.min(t.saturating_duration_since(Instant::now()).as_millis() as u32 + 1); }
            self.h.rest(wait);
        }
    }
    fn take(&mut self, c: Cmd) {
        if crate::win::dry().is_some() { println!("[drawn] {}", std::mem::take(&mut self.drawn)); }
        let p = &mut self.p;
        match c {
            Cmd::Look(l) => { if l.place != p.look.place { self.at.0 = i32::MIN; } self.p.set_look(l); self.place(crate::win::cursor()); self.look_around(); }
            Cmd::At(a) => if self.grab.is_none() { self.place(a) },
            Cmd::Demo => if p.state == State::Idle || self.demo.is_some() { p.command = false; p.hands = false; p.set(State::Listening); self.demo = Some(Instant::now()); },
            Cmd::Say(v, at) => {
                self.asked = Some(at);
                let text = v["text"].as_str().unwrap_or("").to_string();
                let s = match v["state"].as_str().unwrap_or("") {
                    "meeting" => { p.meeting = v["on"] == true; return }
                    "partial" => { if p.state == State::Listening { p.tell(&text) } return }
                    "listening" => State::Listening, "thinking" => State::Thinking, "done" => State::Done, "error" => State::Error,
                    "ask" => { if matches!(p.state, State::Listening | State::Thinking) && self.demo.is_none() { return } State::Ask } // never interrupt someone who is speaking
                    _ => State::Idle,
                };
                self.demo = None;
                self.hide = match s {
                    State::Done | State::Error => Some(Duration::from_millis(if text.is_empty() { 750 } else { (1000 + text.chars().count() as u64 * 45).max(3200) })),
                    State::Ask => Some(Duration::from_secs(25)),
                    _ => None,
                }.map(|d| Instant::now() + d);
                if s == State::Listening {
                    p.command = v["mode"] == "command"; p.hands = v["mode"] == "handsFree";
                    if p.state != State::Listening { p.tell(if p.command { "Say what to do with the selected text" } else { "" }) }
                } else { p.tell(&text) }
                if s == State::Ask {
                    p.yes = v["yes"].as_str().unwrap_or("Yes").into();
                    p.labels = p.c.words("Not now", 13.0, true, 300.0).zip(p.c.words(&p.yes, 13.0, true, 300.0)).map(|(a, b)| [a, b]);
                }
                p.set(s);
            }
        }
    }
    fn event(&mut self, e: Ev) -> bool {
        let s = self.unit;
        match e {
            Ev::Down(x, y) => { self.press = self.p.hit(x / s, y / s); self.grab = self.press.map(|_| (self.mouse(x, y), self.at)); self.pulled = false; }
            Ev::Pull(x, y) => {
                let (Some((from, at)), c) = (self.grab, self.mouse(x, y)) else { return false };
                let (dx, dy) = (c.0 - from.0, c.1 - from.1);
                if !self.pulled && ((dx * dx + dy * dy) as f32) < (7.0 * s).powi(2) { return false }
                self.pulled = true; self.press = None;
                self.at = (at.0 + dx, at.1 + dy);
                self.h.push(&self.p.c, self.at, None);
                return false;
            }
            Ev::Menu => {
                if self.p.state != State::Idle { return false }
                let all = ["Paste last transcript", "Hide for 1 hour", "Open Kontho", "Back to the bottom"];
                if let Some(n) = self.h.menu(&all[..if self.p.look.place == "bottom" { 3 } else { 4 }]) { self.choose(n) }
            }
            #[cfg(target_os = "macos")] Ev::Chosen(n) => self.choose(n),
            Ev::Up(x, y) => {
                self.grab = None;
                if std::mem::take(&mut self.pulled) { self.drop(); return true }
                let h = self.p.hit(x / s, y / s);
                if h.is_none() || h != self.press.take() { return false }
                match h.unwrap() {
                    Hit::Go => (self.act)("handsFree"), Hit::Cancel => (self.act)("cancel"), Hit::Finish => (self.act)("stop"), Hit::Body => {}
                    x => { (self.act)(if x == Hit::Yes { "offerYes" } else { "offerNo" }); self.hide = None; if self.p.state == State::Ask { self.p.set(State::Idle); self.p.tell(""); } if crate::win::dry().is_some() { println!("[bar] {{\"state\":\"idle\"}}"); } }
                }
            }
            Ev::Moved => { self.at.0 = i32::MIN; self.place(crate::win::cursor()); }
        }
        true
    }
    /// Where the mouse is now. Tests have no mouse, only the place their message names.
    fn mouse(&self, x: f32, y: f32) -> (i32, i32) { if crate::win::dry().is_some() { (self.at.0 + x as i32, self.at.1 + y as i32) } else { crate::win::cursor() } }
    /// Let go after a drag: the bar stays where it is. Only what would leave the screen glides back in, and close to its old home at the bottom it settles there.
    fn drop(&mut self) {
        let (s, from, [x, y, w, h]) = (self.unit, self.at, self.p.pill());
        let y = if self.p.below { y } else { y + h }; // this edge of the pill stays put when it changes its size
        let mut c = (from.0 + ((x + w / 2.0) * s) as i32, from.1 + ((y + if self.p.below { HALF } else { -HALF }) * s) as i32);
        let Some(Screen { work: r, unit, .. }) = self.h.screen(c, true) else { return };
        c = (c.0.clamp(r.left, r.right - 1), c.1.clamp(r.top, r.bottom - 1));
        let (wide, high) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let home = ((c.0 - r.left) as f32 - wide / 2.0).abs() < 28.0 * unit && ((r.bottom - c.1) as f32) < (EDGE + HALF + 40.0) * unit;
        let to = if home { "bottom".to_string() } else { format!("at:{:.4},{:.4}", (c.0 - r.left) as f32 / wide, (c.1 - r.top) as f32 / high) };
        self.p.look.place = to.clone();
        if let Some((end, unit, scale)) = self.aim(c) {
            self.unit = unit;
            self.p.resize(scale);
            let [x2, y2, w2, h2] = self.p.pill();
            let y2 = if self.p.below { y2 } else { y2 + h2 };
            // the window may now lie differently around the pill; the pill itself starts from where it was
            let from = (from.0 + ((x + w / 2.0 - x2 - w2 / 2.0) * s) as i32, from.1 + ((y - y2) * s) as i32);
            self.p.draw();
            if unit == s && (from.0 - end.0).abs().max((from.1 - end.1).abs()) > 2 { for k in 0..=14 {
                let t = 1.0 - (1.0 - k as f32 / 14.0).powi(3);
                self.at = (from.0 + ((end.0 - from.0) as f32 * t) as i32, from.1 + ((end.1 - from.1) as f32 * t) as i32);
                self.h.push(&self.p.c, self.at, None);
                self.h.beat();
            } }
            self.at = end;
            self.h.push(&self.p.c, self.at, None);
        }
        (self.act)(&format!("place:{to}"));
    }
    /// What was chosen in the menu of a right click
    fn choose(&self, n: usize) { if let Some(what) = ["pasteLast", "snooze", "open", "place:bottom"].get(n) { (self.act)(what) } }
    /// The window is larger than what it shows: clicks go through it, except on the pill. Returns whether the mouse is close.
    fn cursor(&mut self, fresh: &mut bool) -> bool {
        let c = crate::win::cursor();
        let (x, y) = ((c.0 - self.at.0) as f32 / self.unit, (c.1 - self.at.1) as f32 / self.unit);
        let hit = if self.shown { self.p.hit(x, y) } else { None };
        let on = hit.is_some();
        let on_it = on || cfg!(target_os = "macos") && self.grab.is_some(); // a Mac must not lose the bar while it is pulled along
        if on_it == self.through { self.through = !on_it; self.h.through(!on_it); }
        if self.p.hover != on || self.p.over != hit { self.p.hover = on; self.p.over = hit; *fresh = true; }
        x > -200.0 && x < SIZE.0 + 200.0 && y > -200.0
    }
    /// Works out where the window belongs on the screen that has this point, and how the pill lies in it. The window never
    /// sticks out to the left or right, where another screen may be; near the top it hangs below the pill instead of standing above it.
    fn aim(&mut self, at: (i32, i32)) -> Option<((i32, i32), f32, f32)> {
        let Screen { work: r, scale, unit: s } = self.h.screen(at, false)?;
        let (to, cx, below) = lay([r.left, r.top, r.right, r.bottom].map(|v| v as f32), s, spot(&self.p.look.place));
        (self.p.cx, self.p.below) = (cx, below);
        Some((to, s, scale))
    }
    fn place(&mut self, at: (i32, i32)) {
        let old = (self.p.cx, self.p.below);
        let Some((to, s, scale)) = self.aim(at) else { return };
        if to == self.at && scale == self.p.c.scale && old == (self.p.cx, self.p.below) { return }
        (self.at, self.unit) = (to, s);
        self.p.resize(scale);
        self.p.draw();
        self.h.push(&self.p.c, self.at, None);
    }
    /// Does a film, a game or a presentation fill the screen that the bar is on? Returns whether that has changed.
    fn look_around(&mut self) -> bool {
        let [x, y, w, h] = self.p.pill();
        let film = self.p.look.quiet && self.p.look.show && self.h.covered((self.at.0 + ((x + w / 2.0) * self.unit) as i32, self.at.1 + ((y + h / 2.0) * self.unit) as i32));
        std::mem::replace(&mut self.film, film) != film
    }
    fn show(&mut self) {
        let want = (self.p.look.show && !self.film) || self.p.state != State::Idle || self.p.say.x > 0.02;
        self.drawn += 1;
        if want || self.shown { let r = self.p.draw(); self.h.push(&self.p.c, self.at, Some(r)); }
        if let (Some(t), true) = (self.asked.take(), crate::win::dry().is_some()) { println!("[pill] {:.1} ms", t.elapsed().as_secs_f64() * 1000.0); }
        if want != self.shown { self.shown = want; self.h.show(want); }
    }
}

/// Where the window goes for a pill at this spot of a screen (left, top, right, bottom; `s` units to a css pixel), the middle of
/// the pill in it, and whether the window hangs below the pill.
fn lay([l, t, r, b]: [f32; 4], s: f32, (fx, fy): (f32, f32)) -> ((i32, i32), f32, bool) {
    let (x, free) = (l + fx * (r - l), (EDGE + HALF) * s);
    let y = (t + fy * (b - t)).min(b - free).max(t + free);
    let left = (x - SIZE.0 * s / 2.0).min(r - SIZE.0 * s).max(l);
    let below = y - HALF * s - t < 118.0 * s; // the words need this much
    let top = if below { y - (HALF + PAD) * s } else { y + (HALF + PAD - SIZE.1) * s };
    ((left as i32, top as i32), (x - left) / s, below)
}

/// A made-up voice: syllables of their own strength, and words with pauses between them.
fn pretend(t: f32) -> [f32; 4] {
    if !(0.35..3.6).contains(&t) { return [0.0; 4] }
    const SAID: [f32; 16] = [0.55, 0.95, 0.4, 0.0, 0.7, 1.0, 0.6, 0.3, 0.0, 0.0, 0.85, 0.5, 0.75, 0.35, 0.0, 0.6];
    let x = (t - 0.35) * 5.0;
    let s = SAID[x as usize % 16] * (x.fract() * std::f32::consts::PI).sin().max(0.0).sqrt();
    [s, s * (0.75 + 0.25 * (t * 3.1).sin()), s * (0.7 + 0.3 * (t * 4.3 + 1.0).sin()), s * (0.5 + 0.5 * (t * 5.7 + 2.0).sin())]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn look(glow: bool, color: &str) -> Look { Look { glow, travel: false, color: color.into(), accent: "ocean".into(), place: "bottom".into(), show: true, quiet: true, keys: vec!["Ctrl".into(), "Win".into()] } }
    #[test] fn a_quiet_microphone_moves_the_bar_like_a_loud_one() {
        let voice = |gain: f32| -> Vec<f32> { (0..48000).map(|i| { let t = i as f32 / 16000.0; gain * (t * 1300.0).sin() * (t * 9.0).sin().max(0.0) }).collect() };
        let top = |x: &[f32]| { let mut e = Ear { lo: [0.0; 2], floor: -60.0, top: -36.0 }; x.chunks(160).map(|c| e.hear(c)[0]).skip(100).fold(0f32, f32::max) };
        for g in [0.012, 0.05, 0.5] { assert!(top(&voice(g)) > 0.85, "{g}: {}", top(&voice(g))) }
        let hiss: Vec<f32> = (0..64000).map(|i| ((i * 7919 % 1000) as f32 / 500.0 - 1.0) * 0.002).collect(); // an empty room
        assert!(top(&hiss[32000..]) < 0.25, "{}", top(&hiss[32000..]));
    }
    #[test] fn colours() {
        let (c, h) = hue("#2f6bff"); assert!((h - 262.0).abs() < 4.0 && c > 0.18);
        for t in ["ocean", "forest", "plum", "rose", "paper", "graphite"] { let (c, h) = hue(theme(t)); let l = light(c, h); assert!(l[STEPS - 1].iter().sum::<f32>() > 2.5 && l[0].iter().sum::<f32>() < 1.2); }
        let one = stops("#19c8a6", "ocean"); assert!(one[0] == one[1] && one[1] == one[2]);
        assert_eq!(stops("", "rose")[0], hue("#e8467c")); assert_eq!(stops("nonsense,#12", "rose")[2], hue("#e8467c"));
        let two = stops("#00c6ff,#7a5cff", "ocean"); assert!(two[0].1 < two[1].1 && two[1].1 < two[2].1, "{two:?}");
        assert_eq!(stops("#ff5f8f,#a05bff,#3fa9ff", "ocean")[1], hue("#a05bff"));
        assert_eq!((along(0.0), along(0.25), along(0.75), along(1.0)), ((0, 0.0), (0, 0.5), (1, 0.5), (1, 1.0)));
    }
    #[test] fn the_bar_goes_anywhere_and_stays_on_the_screen() {
        for (screen, s) in [([0.0, 0.0, 1920.0, 1032.0], 1.0), ([-2560.0, 200.0, 0.0, 1592.0], 1.5), ([0.0, 0.0, 1280.0, 672.0], 1.25)] { for i in 0..=20 { for j in 0..=20 {
            let (fx, fy) = (i as f32 / 20.0, j as f32 / 20.0);
            let (at, cx, below) = lay(screen, s, (fx, fy));
            let mut p = Painter::new(1.0).unwrap(); p.set_look(look(false, "")); (p.cx, p.below) = (cx, below);
            p.hands = true; p.set(State::Listening); p.tell("So the plan for tomorrow is simple: we meet at ten, then decide what to build first and who takes it, and after that we all go home.");
            for _ in 0..90 { p.step(0.016, [0.0; 4]); }
            let ([x, y, w, h], m, n) = (p.pill(), p.wide.x, p.lines.x);
            let bub = [p.beside(m), if below { y + h + 11.0 } else { y - 11.0 - n }, m, n];
            for [x, y, w, h] in [[x, y, w, h], bub] { // pill and words, on the screen
                let q = [at.0 as f32 + x * s, at.1 as f32 + y * s, at.0 as f32 + (x + w) * s, at.1 as f32 + (y + h) * s];
                assert!(q[0] >= screen[0] && q[1] >= screen[1] - 1.0 && q[2] <= screen[2] + 1.0 && q[3] <= screen[3] + 1.0, "{screen:?} {fx},{fy}: {q:?}");
            }
            let mid = at.0 as f32 + (x + w / 2.0) * s; // and where it was asked to be, unless the edge is too close
            assert!((mid - (screen[0] + fx * (screen[2] - screen[0]))).abs() < 2.0 || fx < 0.15 || fx > 0.85, "{fx}: {mid}");
        } } }
        assert_eq!((spot("bottom"), spot("left"), spot("at:0.25,0.8"), spot("at:nan,1"), spot("at:7,-1"), spot("?")), ((0.5, 1.0), (0.0, 0.5), (0.25, 0.8), (0.5, 1.0), (1.0, 0.0), (0.5, 1.0)));
    }
    #[test] fn comes_to_rest() {
        for (glow, color) in [(false, ""), (true, ""), (false, "#00c6ff,#7a5cff"), (true, "#ff5f8f,#a05bff,#3fa9ff")] {
            let mut p = Painter::new(1.5).unwrap(); p.set_look(look(glow, color));
            for _ in 0..400 { p.step(0.016, [0.0; 4]); }
            assert!(!p.step(0.016, [0.0; 4]), "glow {glow}: still moving at rest");
            p.hands = true; p.set(State::Listening); p.tell("Hello there"); for i in 0..200 { assert!(p.step(0.016, pretend(i as f32 * 0.016))); p.draw(); }
            assert_eq!(p.hit(SIZE.0 / 2.0 - p.w.x / 2.0 + 20.0, SIZE.1 - PAD - 20.0), Some(Hit::Cancel)); assert_eq!(p.hit(SIZE.0 / 2.0 + p.w.x / 2.0 - 20.0, SIZE.1 - PAD - 20.0), Some(Hit::Finish)); assert_eq!(p.hit(10.0, 10.0), None);
            p.set(State::Done); p.tell(""); for _ in 0..60 { p.step(0.016, [0.0; 4]); } p.set(State::Idle);
            let mut n = 0; while p.step(0.016, [0.0; 4]) { n += 1; assert!(n < 200, "glow {glow}: does not settle"); }
        }
    }
    /// The moving pictures of the README, made by the bar itself.   KONTHO_OUT=dir cargo test bar_film --profile quick -- --ignored
    #[test] #[ignore] fn bar_film() {
        let out = std::path::PathBuf::from(std::env::var("KONTHO_OUT").unwrap());
        let words = ["So", "the", "plan", "for", "tomorrow", "is", "simple.", "We", "meet", "at", "ten,", "then", "decide", "what", "to", "build", "first."];
        let film = |name: &str, glow: bool, color: &str, talk: bool| {
            let mut p = Painter::new(2.0).unwrap(); p.set_look(look(glow, color));
            for _ in 0..90 { p.step(0.0167, [0.0; 4]); }
            for f in 0..(if talk { 210 } else { 126 }) {
                let t = f as f32 / 30.0 - if talk { 0.4 } else { 0.0 };
                if talk {
                    if f == 12 { p.hands = true; p.set(State::Listening); }
                    if (0.7..5.0).contains(&t) { p.tell(&words[..(((t - 0.7) / 0.24) as usize + 1).min(words.len())].join(" ")); }
                    if f == 168 { p.set(State::Thinking); p.tell(""); }
                    if f == 180 { p.set(State::Done); }
                    if f == 196 { p.set(State::Idle); }
                } else if f == 0 { p.set(State::Listening); }
                for k in 0..2 { let v = t + k as f32 / 60.0; p.step(1.0 / 60.0, if talk { if v < 4.9 { pretend(0.35 + v.max(0.0) % 3.2) } else { [0.0; 4] } } else { pretend(v) }); }
                p.was = Rect { left: 0, top: 0, right: p.c.size.0, bottom: p.c.size.1 }; p.draw();
                let b: Vec<u8> = unsafe { p.c.pixels() }.iter().flat_map(|v| v.to_le_bytes()).collect();
                std::fs::write(out.join(format!("{name}-{f:03}.bgra")), b).unwrap();
            }
        };
        std::thread::scope(|s| { let film = &film; s.spawn(move || film("wave", false, "#ff5f8f,#a05bff,#3fa9ff", true)); for (n, g, c) in [("a", false, "#2ee6a6,#2fb8ff,#8b5cf6"), ("b", false, "#ffb03a,#ff4f86,#8b5cf6"), ("c", true, ""), ("d", true, "#ff5f8f,#a05bff,#3fa9ff")] { s.spawn(move || film(n, g, c, false)); } });
    }
    /// The check for full screen, with real windows that nobody can see: they are fully transparent and there for a moment.
    #[cfg(windows)] #[test] #[ignore] fn films_are_noticed() {
        use windows::{core::w, Win32::{Foundation::*, UI::{HiDpi::*, WindowsAndMessaging::*}}};
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let with = |style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, (w, h): (i32, i32)| {
                let x = CreateWindowExW(ex | WS_EX_LAYERED | WS_EX_TOPMOST, w!("STATIC"), w!(""), style, 0, 0, w, h, None, None, None, None).unwrap();
                SetLayeredWindowAttributes(x, COLORREF(0), 0, LWA_ALPHA).unwrap();
                let _ = ShowWindow(x, SW_SHOWNOACTIVATE);
                std::thread::sleep(Duration::from_millis(60));
                let r = os::filled((w / 2, h / 2));
                DestroyWindow(x).unwrap();
                r
            };
            let none = WINDOW_EX_STYLE(0);
            let before = os::filled((w / 2, h / 2));
            println!("now: {before}");
            assert!(with(WS_POPUP, none, (w, h)), "a film was not noticed");
            assert_eq!(with(WS_POPUP, none, (w, h - 48)), before, "a large window that leaves the taskbar free");
            assert_eq!(with(WS_POPUP, WS_EX_TOOLWINDOW, (w, h)), before, "a see-through helper");
            assert_eq!(with(WS_POPUP, WS_EX_NOACTIVATE, (w, h)), before, "a layer of another program");
            assert!(!with(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, none, (w, h)), "a maximised window while the taskbar hides itself");
        }
    }
    /// Pictures of every state.   KONTHO_OUT=dir cargo test bar_pictures --profile quick -- --ignored --nocapture
    #[test] #[ignore] fn bar_pictures() {
        let out = std::path::PathBuf::from(std::env::var("KONTHO_OUT").unwrap());
        let save = |p: &mut Painter, name: &str| { p.was = Rect { left: 0, top: 0, right: p.c.size.0, bottom: p.c.size.1 }; p.draw(); let b: Vec<u8> = unsafe { p.c.pixels() }.iter().flat_map(|v| v.to_le_bytes()).collect(); std::fs::write(out.join(format!("{name}_{}x{}.bgra", p.c.size.0, p.c.size.1)), b).unwrap(); };
        for (g, name) in [(false, "wave"), (true, "glow")] { for (ci, c) in ["", "#19c8a6", "#ff5f8f,#a05bff,#3fa9ff", "#00c6ff,#7a5cff"].iter().enumerate() {
            let mut p = Painter::new(2.0).unwrap(); p.set_look(look(g, c));
            let run = |p: &mut Painter, secs: f32, from: f32| { let n = (secs / 0.016) as usize; for i in 0..n { p.step(0.016, if from < 0.0 { [0.0; 4] } else { pretend(from + i as f32 * 0.016) }); } };
            run(&mut p, 1.0, -1.0); save(&mut p, &format!("{name}{ci}-0idle"));
            p.set(State::Listening); run(&mut p, 0.8, -1.0); save(&mut p, &format!("{name}{ci}-1quiet"));
            for k in 0..6 { run(&mut p, 0.41, 0.4 + k as f32 * 0.41); if ci == 0 || k == 3 || k == 1 { save(&mut p, &format!("{name}{ci}-2talk{k}")); } }
            if ci > 0 { continue }
            p.hands = true; p.tell("So the plan for tomorrow is simple: we meet at ten, আগে কথা বলব, then decide what to build first and who takes it."); run(&mut p, 0.9, 0.7); save(&mut p, &format!("{name}{ci}-3words"));
            p.hands = false; p.tell(""); p.set(State::Thinking); run(&mut p, 0.9, -1.0); save(&mut p, &format!("{name}{ci}-4think"));
            p.set(State::Done); run(&mut p, 0.5, -1.0); save(&mut p, &format!("{name}{ci}-5done"));
            p.set(State::Idle); p.hover = true; run(&mut p, 0.9, -1.0); save(&mut p, &format!("{name}{ci}-6hover")); p.hover = false;
            p.set(State::Error); p.tell("I didn’t catch anything."); run(&mut p, 0.9, -1.0); save(&mut p, &format!("{name}{ci}-7error"));
            p.labels = p.c.words("Not now", 13.0, true, 300.0).zip(p.c.words("Take notes", 13.0, true, 300.0)).map(|(a, b)| [a, b]); p.set(State::Ask); p.tell("“Weekly sync” is starting. Take notes?"); run(&mut p, 0.9, -1.0); save(&mut p, &format!("{name}{ci}-8ask"));
            p.command = true; p.set(State::Listening); p.tell("Say what to do with the selected text"); run(&mut p, 1.2, 0.5); save(&mut p, &format!("{name}{ci}-9command"));
        } }
        // what one picture costs
        for c in ["", "#ff5f8f,#a05bff,#3fa9ff"] { for g in [false, true] { for sc in [1.0, 1.5, 2.0] {
            let mut p = Painter::new(sc).unwrap(); p.set_look(look(g, c)); p.hands = true; p.set(State::Listening); p.tell("So the plan for tomorrow is simple: we meet at ten, then decide what to build first and who takes it.");
            for i in 0..60 { p.step(0.016, pretend(0.4 + i as f32 * 0.016)); p.draw(); }
            p.spent = [0.0; 3]; let t = Instant::now(); for i in 0..200 { p.step(0.016, pretend(0.4 + i as f32 * 0.016)); p.draw(); }
            println!("glow {g} colours {} scale {sc}: {:.2} ms a picture, of which glass {:.2}, signs {:.2}, grid {:.2}", c.split(',').count(), t.elapsed().as_secs_f64() * 5.0, p.spent[0] * 5.0, p.spent[1] * 5.0, p.spent[2] * 5.0);
        } } }
    }
}
