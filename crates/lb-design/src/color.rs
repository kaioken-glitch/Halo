//! sRGB colour math and WCAG contrast.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// 0xRRGGBB
    pub const fn hex(v: u32) -> Self {
        Self {
            r: ((v >> 16) & 0xFF) as u8,
            g: ((v >> 8) & 0xFF) as u8,
            b: (v & 0xFF) as u8,
        }
    }

    /// WCAG relative luminance, 0..1.
    pub fn luminance(self) -> f32 {
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    fn max_min(self) -> (f32, f32) {
        let v = [self.r as f32, self.g as f32, self.b as f32];
        let max = v.iter().cloned().fold(0.0, f32::max);
        let min = v.iter().cloned().fold(255.0, f32::min);
        (max / 255.0, min / 255.0)
    }

    /// HSV saturation, 0..1.
    pub fn saturation(self) -> f32 {
        let (max, min) = self.max_min();
        if max <= 0.0 {
            0.0
        } else {
            (max - min) / max
        }
    }

    /// HSL lightness, 0..1.
    pub fn lightness(self) -> f32 {
        let (max, min) = self.max_min();
        (max + min) * 0.5
    }

    /// Linear-in-sRGB mix; t = 0 gives self, t = 1 gives other.
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb::new(m(self.r, other.r), m(self.g, other.g), m(self.b, other.b))
    }
}

/// WCAG contrast ratio, 1..21.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Nudge `fg` toward white (dark bg) or black (light bg) until it reaches `min` contrast on `bg`.
pub fn ensure_contrast(fg: Rgb, bg: Rgb, min: f32) -> Rgb {
    if contrast_ratio(fg, bg) >= min {
        return fg;
    }
    let target = if bg.luminance() < 0.5 {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    for i in 1..=20 {
        let c = fg.mix(target, i as f32 / 20.0);
        if contrast_ratio(c, bg) >= min {
            return c;
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_white_is_21() {
        let r = contrast_ratio(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((r - 21.0).abs() < 0.01, "{r}");
    }

    #[test]
    fn ensure_contrast_reaches_target() {
        let bg = Rgb::hex(0xFFFFFF);
        let fg = ensure_contrast(Rgb::hex(0x14B8A6), bg, 4.5);
        assert!(contrast_ratio(fg, bg) >= 4.5);
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(Rgb::hex(0x14B8A6), Rgb::new(0x14, 0xB8, 0xA6));
    }
}
