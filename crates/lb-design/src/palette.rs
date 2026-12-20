//! Median-cut quantiser and per-artwork accent selection.

use crate::color::{ensure_contrast, Rgb};

#[derive(Clone, Copy, Debug)]
pub struct Swatch {
    pub color: Rgb,
    pub population: usize,
}

fn channel(c: Rgb, i: usize) -> u8 {
    match i {
        0 => c.r,
        1 => c.g,
        _ => c.b,
    }
}

/// (channel index, range) of the widest channel.
fn widest(px: &[Rgb]) -> (usize, u8) {
    let mut best = (0, 0u8);
    for ch in 0..3 {
        let (mut lo, mut hi) = (255u8, 0u8);
        for p in px {
            let v = channel(*p, ch);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if hi - lo > best.1 {
            best = (ch, hi - lo);
        }
    }
    best
}

/// Quantise to at most `k` swatches, sorted by population (descending).
pub fn quantize(pixels: &[Rgb], k: usize) -> Vec<Swatch> {
    if pixels.is_empty() || k == 0 {
        return Vec::new();
    }
    let mut boxes: Vec<Vec<Rgb>> = vec![pixels.to_vec()];
    while boxes.len() < k {
        // Pick the splittable box with the largest (population * range).
        let mut pick: Option<(usize, usize, usize)> = None; // (box, channel, score)
        for (i, b) in boxes.iter().enumerate() {
            if b.len() < 2 {
                continue;
            }
            let (ch, range) = widest(b);
            if range == 0 {
                continue;
            }
            let score = b.len() * range as usize;
            if pick.is_none_or(|p| score > p.2) {
                pick = Some((i, ch, score));
            }
        }
        let Some((i, ch, _)) = pick else { break };
        let mut b = std::mem::take(&mut boxes[i]);
        b.sort_unstable_by_key(|p| channel(*p, ch));
        // Cut at the largest colour gap in the middle half (ties: nearest the median),
        // so distinct clusters aren't blended. Falls back to the median.
        let len = b.len();
        let mid = len / 2;
        let lo = (len / 4).max(1);
        let hi = (len * 3 / 4).max(lo + 1).min(len);
        let cut = (lo..hi)
            .max_by_key(|&j| {
                let gap = channel(b[j], ch) - channel(b[j - 1], ch);
                (gap, std::cmp::Reverse(j.abs_diff(mid)))
            })
            .unwrap_or(mid);
        let upper = b.split_off(cut);
        boxes[i] = b;
        boxes.push(upper);
    }
    let mut out: Vec<Swatch> = boxes
        .into_iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let n = b.len();
            let sum = b.iter().fold([0usize; 3], |a, p| {
                [
                    a[0] + p.r as usize,
                    a[1] + p.g as usize,
                    a[2] + p.b as usize,
                ]
            });
            Swatch {
                color: Rgb::new((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8),
                population: n,
            }
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.population));
    out
}

/// Vibrancy: saturated, mid-lightness, reasonably common colours score highest.
pub fn vibrancy(s: &Swatch, total: usize) -> f32 {
    let sat = s.color.saturation();
    let l = s.color.lightness();
    let tone = (1.0 - (l - 0.55).abs() * 1.6).max(0.0);
    let share = (s.population as f32 / total.max(1) as f32).sqrt();
    sat * tone * share
}

/// Pick the most vibrant swatch and nudge it to `min_contrast` against `surface`
/// (the surface the accent will be used as text/icon on). None if the art is near-greyscale.
pub fn pick_accent(swatches: &[Swatch], surface: Rgb, min_contrast: f32) -> Option<Rgb> {
    let total: usize = swatches.iter().map(|s| s.population).sum();
    swatches
        .iter()
        .filter(|s| s.color.saturation() >= 0.25)
        .max_by(|a, b| {
            vibrancy(a, total)
                .partial_cmp(&vibrancy(b, total))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|s| ensure_contrast(s.color, surface, min_contrast))
}

/// The `n` most common colours, for mesh-gradient stops.
pub fn dominant(swatches: &[Swatch], n: usize) -> Vec<Rgb> {
    swatches.iter().take(n).map(|s| s.color).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::contrast_ratio;

    fn sample() -> Vec<Rgb> {
        let mut v = vec![Rgb::new(200, 30, 40); 60];
        v.extend(vec![Rgb::new(20, 40, 200); 40]);
        v
    }

    #[test]
    fn splits_two_clusters() {
        let s = quantize(&sample(), 2);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].population, 60);
        assert_eq!(s[0].color, Rgb::new(200, 30, 40));
    }

    #[test]
    fn empty_and_flat_inputs() {
        assert!(quantize(&[], 5).is_empty());
        let flat = vec![Rgb::new(10, 10, 10); 50];
        assert_eq!(quantize(&flat, 5).len(), 1);
    }

    #[test]
    fn accent_meets_contrast() {
        let bg = Rgb::hex(0x16191C);
        let a = pick_accent(&quantize(&sample(), 4), bg, 4.5).unwrap();
        assert!(contrast_ratio(a, bg) >= 4.5);
    }

    #[test]
    fn greyscale_has_no_accent() {
        let grey = vec![Rgb::new(120, 120, 120); 100];
        assert!(pick_accent(&quantize(&grey, 4), Rgb::hex(0x000000), 4.5).is_none());
    }
}
