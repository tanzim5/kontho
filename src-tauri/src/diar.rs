//! Who is speaking: a voice fingerprint per sentence (CAM++ from WeSpeaker, run in plain Rust), and grouping of alike ones.
use crate::store::{e, Res};
use std::path::Path;
use tract_onnx::prelude::*;

pub const FILE: (&str, &str, u64, &str) = ("speakers.onnx", "https://huggingface.co/Wespeaker/wespeaker-voxceleb-campplus-LM/resolve/main/voxceleb_CAM%2B%2B_LM.onnx", 29_292_449, "1068e4ac3a76bb9c769e6816ef30bf89363f6e966f1d938210cb8ed4038f8e93");
const FRAMES: usize = 300; // three seconds
const BINS: usize = 80;
/// Two sentences with a similarity above this are the same voice.
const SAME: f32 = 0.42;

type Plan = std::sync::Arc<TypedRunnableModel>;
pub struct Voices { plan: Plan, bank: Vec<(usize, Vec<f32>)> }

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
    pub fn load(p: &Path) -> Res<Voices> {
        let plan = tract_onnx::onnx().model_for_path(p).and_then(|m| m.with_input_fact(0, f32::fact([1, FRAMES, BINS]).into())).and_then(|m| m.into_optimized()).and_then(|m| m.into_runnable()).map_err(|x| format!("The speaker model could not be loaded: {x}"))?;
        let bank = (0..BINS).map(|b| {
            let (lo, hi) = (mel(20.0), mel(8000.0));
            let d = (hi - lo) / (BINS + 1) as f32;
            let (l, c, r) = (lo + b as f32 * d, lo + (b + 1) as f32 * d, lo + (b + 2) as f32 * d);
            let w: Vec<(usize, f32)> = (0..256).filter_map(|i| { let m = mel(i as f32 * 31.25); (m > l && m < r).then(|| (i, if m <= c { (m - l) / (c - l) } else { (r - m) / (r - c) })) }).collect();
            (w.first().map_or(0, |x| x.0), w.into_iter().map(|x| x.1).collect())
        }).collect();
        Ok(Voices { plan, bank })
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
        let need = 400 + (FRAMES - 1) * 160;
        let x: Vec<f32> = x.iter().copied().cycle().take(x.len().max(need)).collect(); // short ones are repeated
        // up to three windows spread over the sentence
        let k = (x.len() / need).clamp(1, 3);
        let mut sum = vec![0f32; 512];
        for i in 0..k {
            let at = if k == 1 { (x.len() - need) / 2 } else { (x.len() - need) * i / (k - 1) };
            let t = Tensor::from_shape(&[1, FRAMES, BINS], &self.features(&x[at..at + need])).map_err(e)?;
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
/// The final answer, with everything known: join the most alike groups until none are alike. Numbered in order of appearance.
pub fn group(v: &[(Vec<f32>, f32)]) -> Vec<usize> {
    let mut g: Vec<(Vec<usize>, Vec<f32>)> = v.iter().enumerate().map(|(i, (x, d))| (vec![i], x.iter().map(|a| a * d.min(6.0)).collect())).collect();
    let cos = |a: &[f32], b: &[f32]| alike(a, b) / (alike(a, a) * alike(b, b)).sqrt().max(1e-9);
    loop {
        let mut best = (SAME, 0, 0);
        for i in 0..g.len() { for j in i + 1..g.len() { let s = cos(&g[i].1, &g[j].1); if s > best.0 { best = (s, i, j) } } }
        if best.2 == 0 { break }
        let (m, x) = g.remove(best.2);
        g[best.1].0.extend(m);
        g[best.1].1.iter_mut().zip(x).for_each(|(a, b)| *a += b);
    }
    // One stray half-second is not a person: give tiny groups to the closest big one.
    let total = |m: &[usize]| m.iter().map(|i| v[*i].1).sum::<f32>();
    while g.len() > 1 {
        let Some(i) = (0..g.len()).filter(|i| total(&g[*i].0) < 2.0).min_by(|a, b| total(&g[*a].0).total_cmp(&total(&g[*b].0))) else { break };
        let (m, x) = g.remove(i);
        let j = (0..g.len()).max_by(|a, b| cos(&g[*a].1, &x).total_cmp(&cos(&g[*b].1, &x))).unwrap();
        g[j].0.extend(m);
    }
    g.sort_by_key(|x| *x.0.iter().min().unwrap());
    let mut o = vec![0; v.len()];
    for (n, (m, _)) in g.iter().enumerate() { for i in m { o[*i] = n } }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn groups_alike_voices() {
        let v = |a: f32, b: f32| { let l = (a * a + b * b).sqrt(); (vec![a / l, b / l, 0.0], 4.0) };
        assert_eq!(group(&[v(1.0, 0.1), v(0.1, 1.0), v(1.0, 0.2), v(0.0, 1.0)]), [0, 1, 0, 1]);
        assert_eq!(group(&[v(1.0, 0.1), (vec![0.0, 0.0, 1.0], 0.8), v(1.0, 0.0)]), [0, 0, 0]);
        assert_eq!(group(&[]), Vec::<usize>::new());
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
        println!("{:?}", group(&v));
    }
}
