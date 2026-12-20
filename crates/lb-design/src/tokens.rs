//! Semantic tokens, spacing, radii, type scale, materials.
//! Default accent: Liquid Bars green. Change `ACCENT_*` to retheme.
//! Dark values come straight from the web app's `index.css`.

use crate::color::Rgb;

pub const GRID: f32 = 4.0;
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const GUTTER: f32 = 20.0;
    pub const GUTTER_L: f32 = 24.0;
    pub const SECTION: f32 = 32.0;
}

pub mod radius {
    pub const CHIP: f32 = 6.0;
    pub const CONTROL: f32 = 10.0;
    pub const CARD: f32 = 14.0;
    pub const SHEET: f32 = 22.0;
    /// Superellipse exponent for continuous corners.
    pub const SQUIRCLE_N: f32 = 5.0;
    /// Visual extent multiplier so a squircle corner reads like a circular arc of the same radius.
    pub const CORNER_EXTENT: f32 = 1.5;
}

// ---- Accent: Liquid Bars green ----
pub const ACCENT_LIGHT: Rgb = Rgb::hex(0x1DB954); // fills
pub const ACCENT_DARK: Rgb = Rgb::hex(0x1DB954);
pub const ACCENT_BRIGHT: Rgb = Rgb::hex(0x23E065); // hover / active highlights
pub const ACCENT_TEXT_LIGHT: Rgb = Rgb::hex(0x0F7A37); // green as text on light (AA)
pub const ON_ACCENT: Rgb = Rgb::hex(0x04140A); // near-black on green

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub rgb: Rgb,
    pub a: f32,
}

const fn rgba(v: u32, a: f32) -> Rgba {
    Rgba {
        rgb: Rgb::hex(v),
        a,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub background: Rgb,
    pub label: Rgb,
    pub secondary_label: Rgb,
    pub tertiary_label: Rgb,
    pub separator: Rgba,
    /// Hover / pressed fill (LB `--s2`).
    pub fill: Rgba,
    /// Resting card / chip surface (LB `--s1`).
    pub surface: Rgba,
    /// Floating sidebar panel.
    pub panel: Rgba,
    pub selection: Rgba,
    pub accent: Rgb,
    pub accent_bright: Rgb,
    pub accent_text: Rgb,
    pub on_accent: Rgb,
}

impl Tokens {
    pub const fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self {
                background: Rgb::hex(0xF5F7F8),
                label: Rgb::hex(0x0B0F12),
                secondary_label: Rgb::hex(0x4A5560),
                tertiary_label: Rgb::hex(0x5F6B75),
                separator: rgba(0x0B0F12, 0.10),
                fill: rgba(0x0B0F12, 0.06),
                surface: rgba(0x0B0F12, 0.03),
                panel: rgba(0xFFFFFF, 0.75),
                selection: rgba(0x1DB954, 0.16),
                accent: ACCENT_LIGHT,
                accent_bright: ACCENT_BRIGHT,
                accent_text: ACCENT_TEXT_LIGHT,
                on_accent: ON_ACCENT,
            },
            Theme::Dark => Self {
                background: Rgb::hex(0x07080A),
                label: Rgb::hex(0xFFFFFF),
                // LB uses white at 55% / 28%. Pre-mixed over the background;
                // tertiary is lifted a little because 28% fails WCAG AA.
                secondary_label: Rgb::hex(0x8F9091),
                tertiary_label: Rgb::hex(0x777C80),
                separator: rgba(0xFFFFFF, 0.08),
                fill: rgba(0xFFFFFF, 0.07),
                surface: rgba(0xFFFFFF, 0.04),
                panel: rgba(0x061E13, 0.80),
                selection: rgba(0x1DB954, 0.14),
                accent: ACCENT_DARK,
                accent_bright: ACCENT_BRIGHT,
                accent_text: ACCENT_DARK,
                on_accent: ON_ACCENT,
            },
        }
    }
}

// ---- Type scale: Syne (display) + DM Sans (body) ----
#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    /// Tracking in em (e.g. -0.02). iced 0.14 has no letter-spacing yet; kept for later.
    pub tracking: f32,
    pub line_height: f32,
}

const fn ts(size: f32, weight: u16, tracking: f32, line_height: f32) -> TextStyle {
    TextStyle {
        size,
        weight,
        tracking,
        line_height,
    }
}

pub mod text {
    use super::{ts, TextStyle};
    // Display (Syne)
    pub const LARGE_TITLE: TextStyle = ts(52.0, 800, -0.04, 54.0);
    pub const TITLE_1: TextStyle = ts(34.0, 800, -0.035, 38.0);
    pub const TITLE_2: TextStyle = ts(22.0, 800, -0.03, 26.0);
    pub const TITLE_3: TextStyle = ts(17.0, 700, -0.02, 22.0);
    // Body (DM Sans)
    pub const EYEBROW: TextStyle = ts(10.0, 600, 0.16, 12.0);
    pub const BODY: TextStyle = ts(13.0, 500, 0.0, 18.0);
    pub const CALLOUT: TextStyle = ts(12.0, 500, 0.0, 16.0);
    pub const CAPTION: TextStyle = ts(11.0, 400, 0.0, 14.0); // use tnum for times
}

// ---- Materials ----
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Thin,
    Regular,
    Thick,
    Chrome,
}

#[derive(Clone, Copy, Debug)]
pub struct MaterialSpec {
    /// Blur radius in logical px.
    pub blur: f32,
    pub saturation: f32,
    /// Tint alpha over the blurred backdrop.
    pub tint_alpha: f32,
    /// 1px inner highlight alpha.
    pub highlight: f32,
}

impl Material {
    pub const fn spec(self, theme: Theme) -> MaterialSpec {
        let dark = matches!(theme, Theme::Dark);
        match self {
            Material::Thin => MaterialSpec {
                blur: 16.0,
                saturation: 1.6,
                tint_alpha: if dark { 0.20 } else { 0.28 },
                highlight: if dark { 0.10 } else { 0.50 },
            },
            Material::Regular => MaterialSpec {
                blur: 28.0,
                saturation: 1.6,
                tint_alpha: if dark { 0.30 } else { 0.40 },
                highlight: if dark { 0.12 } else { 0.55 },
            },
            Material::Thick => MaterialSpec {
                blur: 40.0,
                saturation: 1.5,
                tint_alpha: if dark { 0.46 } else { 0.58 },
                highlight: if dark { 0.14 } else { 0.60 },
            },
            Material::Chrome => MaterialSpec {
                blur: 32.0,
                saturation: 1.8,
                tint_alpha: if dark { 0.38 } else { 0.48 },
                highlight: if dark { 0.16 } else { 0.65 },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::contrast_ratio;

    #[test]
    fn text_tokens_meet_aa_on_background() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme);
            for (name, c) in [
                ("label", t.label),
                ("secondary", t.secondary_label),
                ("tertiary", t.tertiary_label),
                ("accent_text", t.accent_text),
            ] {
                let r = contrast_ratio(c, t.background);
                assert!(r >= 4.5, "{theme:?} {name}: {r:.2}");
            }
        }
    }

    #[test]
    fn on_accent_meets_aa() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme);
            let r = contrast_ratio(t.on_accent, t.accent);
            assert!(r >= 4.5, "{theme:?}: {r:.2}");
        }
    }

    #[test]
    fn materials_get_stronger() {
        let s = |m: Material| m.spec(Theme::Light).tint_alpha;
        assert!(s(Material::Thin) < s(Material::Regular));
        assert!(s(Material::Regular) < s(Material::Thick));
    }
}
