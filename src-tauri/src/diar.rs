//! Who is speaking: a voice fingerprint per sentence (CAM++ from WeSpeaker, run in plain Rust), and grouping of alike ones.
use crate::store::{e, Res};
use std::path::Path;
use tract_onnx::prelude::*;

pub const FILE: (&str, &str, u64, &str) = ("speakers.onnx", "https://huggingface.co/Wespeaker/wespeaker-voxceleb-campplus-LM/resolve/main/voxceleb_CAM%2B%2B_LM.onnx", 29_292_449, "1068e4ac3a76bb9c769e6816ef30bf89363f6e966f1d938210cb8ed4038f8e93");
const FRAMES: usize = 300; // three seconds
/// For a whole recording: the voice is looked at two seconds at a time, and again every three quarters of a second.
pub const WINDOW: usize = 32_240;
pub const STEP: usize = 12_000;
const SHORT: usize = 1 + (WINDOW - 400) / 160;
const BINS: usize = 80;
/// Two sentences with a similarity above this are the same voice.
const SAME: f32 = 0.42;
/// Two groups whose sentences are on average this alike are the same person (measured on joined-up talks, clean and in an echoing room).
const ONE: f32 = 0.45;
/// Less than this many seconds in a whole meeting is a stray sound or a misjudged word, not a person.
const LITTLE: f32 = 4.0;

type Plan = std::sync::Arc<TypedRunnableModel>;
pub struct Voices { plan: Plan, frames: usize, bank: Vec<(usize, Vec<f32>)> }

fn mel(f: f32) -> f32 { 1127.0 * (1.0 + f / 700.0).ln() }
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n { let mut b = n >> 1; while j & b != 0 { j ^= b; b >>= 1 } j |= b; if i < j { re.swap(i, j); im.swap(i, j) } }
    let mut len = 2;
    while len <= n {
        let a = -std::f32::consts::TAU / len as f32;
        for k in 0..len / 2 {
            let (s, c) = (a * k as f32).sin_cos();
            for i in (k..n).step_by(len) { let m = i + len / 2; let (r, x) = (re[m] * c - im[m] * s, re[m] * s + im[m] * c); re[m] = re[i] - r; im[m] = im[i] - x; re[i] += r; im[i] += x }
        }
        len <<= 1;
    }
}

impl Voices {
    pub fn load(p: &Path) -> Res<Voices> { Self::with(p, FRAMES) }
    /// For `WINDOW`s of a whole recording
    pub fn short(p: &Path) -> Res<Voices> { Self::with(p, SHORT) }
    fn with(p: &Path, frames: usize) -> Res<Voices> {
        let plan = tract_onnx::onnx().model_for_path(p).and_then(|m| m.with_input_fact(0, f32::fact([1, frames, BINS]).into())).and_then(|m| m.into_optimized()).and_then(|m| m.into_runnable()).map_err(|x| format!("The speaker model could not be loaded: {x}"))?;
        let bank = (0..BINS).map(|b| {
            let (lo, hi) = (mel(20.0), mel(8000.0));
            let d = (hi - lo) / (BINS + 1) as f32;
            let (l, c, r) = (lo + b as f32 * d, lo + (b + 1) as f32 * d, lo + (b + 2) as f32 * d);
            let w: Vec<(usize, f32)> = (0..256).filter_map(|i| { let m = mel(i as f32 * 31.25); (m > l && m < r).then(|| (i, if m <= c { (m - l) / (c - l) } else { (r - m) / (r - c) })) }).collect();
            (w.first().map_or(0, |x| x.0), w.into_iter().map(|x| x.1).collect())
        }).collect();
        Ok(Voices { plan, frames, bank })
    }
    /// Kaldi-style log-mel features with a Hamming window, each band centred on zero: what the model was trained on.
    fn features(&self, x: &[f32]) -> Vec<f32> {
        let n = (x.len() - 400) / 160 + 1;
        let mut o = Vec::with_capacity(n * BINS);
        for i in 0..n {
            let mut w: Vec<f32> = x[i * 160..i * 160 + 400].iter().map(|v| v * 32768.0).collect();
            let m = w.iter().sum::<f32>() / 400.0;
            w.iter_mut().for_each(|v| *v -= m);
            for j in (1..400).rev() { w[j] -= 0.97 * w[j - 1] }
            w[0] *= 0.03;
            for (j, v) in w.iter_mut().enumerate() { *v *= 0.54 - 0.46 * (std::f32::consts::TAU * j as f32 / 399.0).cos() }
            w.resize(512, 0.0);
            let mut im = vec![0.0; 512];
            fft(&mut w, &mut im);
            for (a, k) in &self.bank { o.push(k.iter().enumerate().map(|(j, k)| k * (w[a + j] * w[a + j] + im[a + j] * im[a + j])).sum::<f32>().max(f32::EPSILON).ln()) }
        }
        for b in 0..BINS { let m = (0..n).map(|i| o[i * BINS + b]).sum::<f32>() / n as f32; for i in 0..n { o[i * BINS + b] -= m } }
        o
    }
    /// The fingerprint of a stretch of speech (16 kHz), of length one. None if it is too short to tell.
    pub fn print(&self, x: &[f32]) -> Res<Option<Vec<f32>>> {
        if x.len() < 12_000 { return Ok(None); }
        let need = 400 + (self.frames - 1) * 160;
        let x: Vec<f32> = x.iter().copied().cycle().take(x.len().max(need)).collect(); // short ones are repeated
        // up to three windows spread over the sentence
        let k = (x.len() / need).clamp(1, 3);
        let mut sum = vec![0f32; 512];
        for i in 0..k {
            let at = if k == 1 { (x.len() - need) / 2 } else { (x.len() - need) * i / (k - 1) };
            let t = Tensor::from_shape(&[1, self.frames, BINS], &self.features(&x[at..at + need])).map_err(e)?;
            let r = self.plan.run(tvec!(t.into())).map_err(e)?;
            let v: Vec<f32> = r[0].to_plain_array_view::<f32>().map_err(e)?.iter().copied().collect();
            let l = v.iter().map(|a| a * a).sum::<f32>().sqrt().max(1e-6);
            sum.iter_mut().zip(&v).for_each(|(s, a)| *s += a / l);
        }
        let l = sum.iter().map(|a| a * a).sum::<f32>().sqrt().max(1e-6);
        sum.iter_mut().for_each(|a| *a /= l);
        Ok(Some(sum))
    }
}
pub fn alike(a: &[f32], b: &[f32]) -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

/// A first guess while the meeting runs: the closest known voice, or a new one.
#[derive(Default)]
pub struct Live { mean: Vec<Vec<f32>> }
impl Live {
    pub fn put(&mut self, v: &[f32]) -> usize {
        let best = self.mean.iter().enumerate().map(|(i, m)| (i, alike(m, v) / alike(m, m).sqrt().max(1e-6))).max_by(|a, b| a.1.total_cmp(&b.1));
        let i = match best { Some((i, s)) if s > SAME => i, _ => { self.mean.push(vec![0.0; v.len()]); self.mean.len() - 1 } };
        self.mean[i].iter_mut().zip(v).for_each(|(m, x)| *m += x);
        i
    }
}
/// The same as `alike`, in a form the processor can do sixteen numbers at a time.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 16];
    for (x, y) in a.chunks_exact(16).zip(b.chunks_exact(16)) { for i in 0..16 { s[i] += x[i] * y[i] } }
    s.iter().sum::<f32>() + alike(&a[a.len() / 16 * 16..], &b[b.len() / 16 * 16..])
}
/// Its sentences, the sum of their fingerprints, and how much they weigh together
type Group = (Vec<usize>, Vec<f32>, f32);
fn cos(a: &[f32], b: &[f32]) -> f32 { dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9) }
/// How alike the sentences of one group are to those of the other, on average. (Comparing the averages themselves would
/// make any two large groups look alike.)
fn pair(a: &Group, b: &Group) -> f32 { dot(&a.1, &b.1) / (a.2 * b.2).max(1e-9) }
/// Joins the two most alike groups, again and again, until none are more alike than `same`, or only `keep` are left.
fn join_alike(g: Vec<Group>, same: f32, keep: usize) -> Vec<Group> {
    let n = g.len();
    let (mut g, mut left): (Vec<Option<Group>>, usize) = (g.into_iter().map(Some).collect(), n);
    // How alike each pair is, and for each group the best partner further down the list
    let mut m: Vec<Vec<f32>> = (0..n).map(|i| (0..n).map(|j| if j > i { pair(g[i].as_ref().unwrap(), g[j].as_ref().unwrap()) } else { f32::MIN }).collect()).collect();
    let top = |r: &[f32]| r.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or((0, f32::MIN), |(j, s)| (j, *s));
    let mut best: Vec<(usize, f32)> = m.iter().map(|r| top(r)).collect();
    while left > keep.max(1) {
        let Some((i, &(j, s))) = best.iter().enumerate().max_by(|a, b| a.1.1.total_cmp(&b.1.1)) else { break };
        if s <= same { break }
        let (ids, sum, weight) = g[j].take().unwrap();
        let x = g[i].as_mut().unwrap();
        x.0.extend(ids);
        x.1.iter_mut().zip(sum).for_each(|(a, b)| *a += b);
        x.2 += weight;
        left -= 1;
        m[j].fill(f32::MIN);
        best[j] = (0, f32::MIN);
        for k in 0..n {
            if k < j { m[k][j] = f32::MIN }
            if k != i { if let Some(o) = &g[k] { let s = pair(g[i].as_ref().unwrap(), o); m[k.min(i)][k.max(i)] = s; } }
        }
        for k in 0..n { if g[k].is_some() && (k == i || best[k].0 == i || best[k].0 == j || (k < i && m[k][i] > best[k].1)) { best[k] = top(&m[k]) } }
    }
    g.into_iter().flatten().collect()
}
/// The final answer, with everything known: join the most alike groups until none are alike. Numbered in order of appearance.
/// `people`: how many spoke, if the user knows.
pub fn group(v: &[(Vec<f32>, f32)], people: Option<usize>) -> Vec<usize> {
    let g = v.iter().enumerate().map(|(i, (x, d))| (vec![i], x.iter().map(|a| a * d.min(6.0)).collect(), d.min(6.0))).collect();
    // With a known number of people, be careful first and bold later: joining too much cannot be undone.
    let mut g = join_alike(g, if people.is_some() { ONE + 0.15 } else { ONE }, people.unwrap_or(1));
    // One stray half-second is not a person: give tiny groups to the closest big one.
    let total = |m: &[usize]| m.iter().map(|i| v[*i].1).sum::<f32>();
    while g.len() > people.unwrap_or(1) {
        let Some(i) = (0..g.len()).filter(|i| total(&g[*i].0) < LITTLE).min_by(|a, b| total(&g[*a].0).total_cmp(&total(&g[*b].0))) else { break };
        let (m, x, w) = g.remove(i);
        let j = (0..g.len()).max_by(|a, b| cos(&g[*a].1, &x).total_cmp(&cos(&g[*b].1, &x))).unwrap();
        g[j].0.extend(m);
        g[j].1.iter_mut().zip(x).for_each(|(a, b)| *a += b);
        g[j].2 += w;
    }
    if let Some(n) = people { g = join_alike(g, f32::MIN, n) }
    // Now that the voices are known, each sentence goes to the one it is most alike.
    let mut o = vec![0; v.len()];
    for _ in 0..3 {
        for (i, (x, _)) in v.iter().enumerate() { o[i] = (0..g.len()).max_by(|a, b| cos(&g[*a].1, x).total_cmp(&cos(&g[*b].1, x))).unwrap_or(0) }
        for (k, g) in g.iter_mut().enumerate() {
            if !o.contains(&k) { continue }
            g.1.fill(0.0);
            for (i, (x, d)) in v.iter().enumerate() { if o[i] == k { g.1.iter_mut().zip(x).for_each(|(a, b)| *a += b * d.min(6.0)) } }
        }
    }
    let mut order: Vec<usize> = vec![];
    for k in &o { if !order.contains(k) { order.push(*k) } }
    o.iter().map(|k| order.iter().position(|x| x == k).unwrap()).collect()
}

/// One look at a recording: from which second, how much of it is speech (0 to 1), and the voice.
pub struct Look { pub at: f32, pub speech: f32, pub print: Vec<f32> }
/// Who speaks when in a whole recording: a number for each look, in order of appearance.
pub fn turns(v: &[Look], people: Option<usize>) -> Vec<usize> {
    const ALIKE: f32 = 0.4; // on average, two looks at the same person
    const MOST: usize = 3000; // enough to get to know everybody
    let clear: Vec<usize> = (0..v.len()).filter(|i| v[*i].speech > 0.6).collect();
    if clear.is_empty() { return vec![0; v.len()] }
    let some: Vec<usize> = clear.iter().copied().step_by(clear.len().div_ceil(MOST)).collect();
    let g = join_alike(some.iter().enumerate().map(|(n, i)| (vec![n], v[*i].print.clone(), 1.0)).collect(), ALIKE, 1);
    // A laugh, a cough or two people at once make tiny groups of their own: those are nobody.
    let least = (some.len() / 100).clamp(4, 12);
    let most = g.iter().map(|g| g.0.len()).max().unwrap_or(0);
    let mut g: Vec<Group> = g.into_iter().filter(|g| g.0.len() >= least.min(most)).collect();
    if let Some(n) = people { g = join_alike(g, f32::MIN, n) }
    let unit = |mut x: Vec<f32>| { let l = dot(&x, &x).sqrt().max(1e-9); x.iter_mut().for_each(|a| *a /= l); x };
    let mut mean: Vec<Vec<f32>> = g.into_iter().map(|g| unit(g.1)).collect();
    for _ in 0..2 {
        let mut sum = vec![vec![0f32; v[0].print.len()]; mean.len()];
        for i in &clear {
            let k = (0..mean.len()).max_by(|a, b| dot(&mean[*a], &v[*i].print).total_cmp(&dot(&mean[*b], &v[*i].print))).unwrap();
            sum[k].iter_mut().zip(&v[*i].print).for_each(|(a, b)| *a += b);
        }
        for (m, s) in mean.iter_mut().zip(sum) { if s.iter().any(|x| *x != 0.0) { *m = unit(s) } }
    }
    // The most likely course of the whole talk, where a change of speaker needs a reason.
    const CHANGE: f32 = 0.3;
    let score = |i: usize| -> Vec<f32> { mean.iter().map(|m| dot(m, &v[i].print) * v[i].speech.max(0.05)).collect() };
    let (mut d, mut from) = (score(0), vec![]);
    for i in 1..v.len() {
        let (k, top) = d.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        from.push((0..d.len()).map(|j| if d[j] >= top - CHANGE { j } else { k }).collect::<Vec<_>>());
        d = d.iter().zip(score(i)).map(|(a, s)| a.max(top - CHANGE) + s).collect();
    }
    let mut o = vec![d.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |x| x.0)];
    for f in from.iter().rev() { o.push(f[*o.last().unwrap()]) }
    o.reverse();
    o
}
/// Gives each word its speaker. `at`: where each word is; `joint`: may the speaker change before this word (a pause, or the end of
/// a sentence)? Within a breath, a word or two in another voice is a blur at the edge, not a turn.
pub fn speakers(at: &[(f32, f32)], joint: &[bool], looks: &[Look], who: &[usize]) -> Vec<usize> {
    let half = WINDOW as f32 / 32_000.0;
    let mut o: Vec<usize> = at.iter().map(|(a, b)| {
        let t = (a + b) / 2.0 - half;
        let i = looks.partition_point(|l| l.at < t);
        let i = if i > 0 && (i == looks.len() || t - looks[i - 1].at < looks[i].at - t) { i - 1 } else { i };
        who.get(i).copied().unwrap_or(0)
    }).collect();
    let mut a = 0;
    while a < o.len() {
        let b = (a + 1..o.len()).find(|i| joint[*i]).unwrap_or(o.len());
        // the runs of this breath; the small ones go to their larger neighbour
        loop {
            let mut runs: Vec<(usize, usize)> = vec![];
            for i in a..b { if i == a || o[i] != o[i - 1] { runs.push((i, i + 1)) } else { runs.last_mut().unwrap().1 = i + 1 } }
            if runs.len() < 2 { break }
            let long = |r: &(usize, usize)| at[r.1 - 1].1 - at[r.0].0;
            let (k, r) = runs.iter().enumerate().min_by(|x, y| long(x.1).total_cmp(&long(y.1))).map(|(k, r)| (k, *r)).unwrap();
            if r.1 - r.0 > 2 && long(&r) > 1.2 { break }
            let to = match (k.checked_sub(1).map(|i| runs[i]), runs.get(k + 1)) { (Some(x), Some(y)) => if long(&x) >= long(y) { o[x.0] } else { o[y.0] }, (Some(x), None) => o[x.0], (None, Some(y)) => o[y.0], _ => break };
            o[r.0..r.1].fill(to);
        }
        a = b;
    }
    // Numbered in the order in which they are heard
    let mut order: Vec<usize> = vec![];
    for k in &o { if !order.contains(k) { order.push(*k) } }
    o.iter().map(|k| order.iter().position(|x| x == k).unwrap()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn groups_alike_voices() {
        let v = |a: f32, b: f32| { let l = (a * a + b * b).sqrt(); (vec![a / l, b / l, 0.0], 4.0) };
        assert_eq!(group(&[v(1.0, 0.1), v(0.1, 1.0), v(1.0, 0.2), v(0.0, 1.0)], None), [0, 1, 0, 1]);
        assert_eq!(group(&[v(1.0, 0.1), (vec![0.0, 0.0, 1.0], 0.8), v(1.0, 0.0)], None), [0, 0, 0]);
        assert_eq!(group(&[], None), Vec::<usize>::new());
        // Told how many there are
        let four = [v(1.0, 0.1), v(1.0, 0.9), v(0.1, 1.0), v(1.0, 0.15)];
        assert_eq!(group(&four, Some(2)).iter().max(), Some(&1));
        assert_eq!(group(&four, Some(1)), [0; 4]);
        assert_eq!(group(&four, Some(9)).len(), 4);
        let look = |i: usize, a: f32, b: f32| Look { at: i as f32 * 0.75, speech: 1.0, print: vec![a, b] };
        let talk: Vec<Look> = (0..40).map(|i| if i / 10 % 2 == 0 { look(i, 1.0, 0.0) } else { look(i, 0.0, 1.0) }).collect();
        let w = turns(&talk, None);
        assert!(w.iter().enumerate().all(|(i, k)| (*k == w[0]) == (i / 10 % 2 == 0)), "{w:?}");
        assert!(turns(&talk, Some(1)).iter().all(|k| *k == 0));
        let words: Vec<(f32, f32)> = (0..30).map(|i| (i as f32, i as f32 + 0.9)).collect();
        let s = speakers(&words, &[false; 30], &talk, &w);
        assert_eq!((s[0], s[10], s[20], s[29]), (0, 1, 0, 1));
        assert_eq!(s.windows(2).filter(|x| x[0] != x[1]).count(), 3);
        assert_eq!(speakers(&words[..2], &[false; 2], &[], &[]), [0, 0]);
        let mut l = Live::default();
        assert_eq!([v(1.0, 0.1), v(0.1, 1.0), v(1.0, 0.3)].map(|x| l.put(&x.0)), [0, 1, 0]);
    }
    /// KONTHO_VOICES=<model> KONTHO_CLIPS="a.wav;b.wav;..." cargo test voices_for_real -- --ignored --nocapture
    #[test] #[ignore] fn voices_for_real() {
        let m = Voices::load(std::env::var("KONTHO_VOICES").unwrap().as_ref()).unwrap();
        let names: Vec<String> = std::env::var("KONTHO_CLIPS").unwrap().split(';').map(Into::into).collect();
        let (mut v, mut who) = (vec![], vec![]);
        for n in &names {
            let x = crate::asr::read_wav(n.as_ref()).unwrap();
            for c in x.chunks(16_000 * 3).filter(|c| c.len() > 24_000) { let t = std::time::Instant::now(); v.push((m.print(c).unwrap().unwrap(), 3.0)); who.push(n.rsplit(['/', '\\']).next().unwrap()); if v.len() < 3 { println!("{:?} for one window", t.elapsed()) } }
        }
        for (i, a) in v.iter().enumerate() { println!("{:>10} {}", who[i], v.iter().map(|b| format!("{:5.2}", alike(&a.0, &b.0))).collect::<String>()) }
        println!("{:?}", group(&v, None));
    }
}
