//! Pictures of what is being presented during a meeting: one whenever the screen settles on something new.
use crate::clip::{shrink, Pic};
use crate::store::{e, Res};
use std::path::Path;

/// Decides which frames are worth keeping. A frame counts once it has stood still for one step and differs from the last kept.
#[derive(Default)]
pub struct Picker { last: Vec<f32>, kept: Vec<f32> }
fn look(p: &Pic) -> Vec<f32> { let s = shrink(p, 48, 27); s.rgba.chunks_exact(4).map(|c| c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11).collect() }
fn changed(a: &[f32], b: &[f32]) -> f32 { if a.len() != b.len() { return 1.0; } a.iter().zip(b).filter(|(x, y)| (**x - **y).abs() > 14.0).count() as f32 / a.len() as f32 }
impl Picker {
    pub fn keep(&mut self, p: &Pic) -> bool {
        let now = look(p);
        let still = changed(&now, &self.last) < 0.04;
        self.last = now;
        if still && changed(&self.last, &self.kept) > 0.12 { self.kept = self.last.clone(); true } else { false }
    }
}
pub fn save(p: &Pic, to: &Path) -> Res<()> {
    let s = shrink(p, 1920, 1200);
    let rgb: Vec<u8> = s.rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
    jpeg_encoder::Encoder::new_file(to, 80).map_err(e)?.encode(&rgb, s.w as u16, s.h as u16, jpeg_encoder::ColorType::Rgb).map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A page with a filled box, standing in for a slide.
    pub fn page(x0: usize, x1: usize) -> Pic { Pic { w: 480, h: 270, rgba: (0..480 * 270).flat_map(|i| if (x0..x1).contains(&(i % 480)) { [20, 40, 90, 255] } else { [250, 250, 250, 255] }).collect() } }
    #[test] fn keeps_each_slide_once() {
        let mut k = Picker::default();
        let (a, b, small) = (page(0, 200), page(250, 480), page(0, 206));
        assert_eq!([&a, &a, &a, &small, &small, &b, &b, &a, &a].map(|p| k.keep(p)), [false, true, false, false, false, false, true, false, true]);
    }
}
