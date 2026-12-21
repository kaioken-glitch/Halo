//! Cover-driven "lava lamp" background for the full-screen Now Playing view.
//!
//! - `extract_palette`: 3 vivid colours from a decoded cover (RGBA8).
//! - `LavaState`: cross-fades between palettes and advances the animation clock.
//! - `Lava`: a canvas program that draws soft drifting blobs.

use std::time::Instant;

use iced::mouse;
use iced::widget::canvas::{self, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Theme};

pub type Palette = [Color; 3];

/// Liquid Bars green, used when a cover is missing or grayscale.
pub fn default_palette() -> Palette {
    [
        Color::from_rgb(0.114, 0.725, 0.329),
        Color::from_rgb(0.05, 0.45, 0.33),
        Color::from_rgb(0.25, 0.82, 0.62),
    ]
}

// ───────────────────────────── colour helpers ─────────────────────────────

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_color(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::from_rgb(r + m, g + m, b + m)
}

fn hue_dist(a: f32, b: f32) -> f32 {
    let d = (a - b).abs() % 360.0;
    d.min(360.0 - d)
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgb(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
    )
}

// ───────────────────────────── palette extraction ─────────────────────────────

/// Pick up to 3 distinct, vivid hues from `rgba` (straight RGBA8, `w * h * 4` bytes).
/// Grayscale / near-black covers fall back to the brand green.
pub fn extract_palette(rgba: &[u8], w: u32, h: u32) -> Palette {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return default_palette();
    }

    // 12 hue buckets of 30 degrees; each remembers weighted hue / saturation / value.
    let mut wsum = [0f32; 12];
    let mut hs = [0f32; 12];
    let mut ss = [0f32; 12];
    let mut vs = [0f32; 12];

    let step = (w.max(h) / 64).max(1);
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let i = (y * w + x) * 4;
            let a = rgba[i + 3];
            if a >= 128 {
                let (hue, s, v) = rgb_to_hsv(
                    rgba[i] as f32 / 255.0,
                    rgba[i + 1] as f32 / 255.0,
                    rgba[i + 2] as f32 / 255.0,
                );
                // Skip near-black and near-gray pixels; they make muddy blobs.
                if v >= 0.15 && s >= 0.20 {
                    let weight = s * (0.35 + v);
                    let b = ((hue / 30.0) as usize).min(11);
                    wsum[b] += weight;
                    hs[b] += weight * hue;
                    ss[b] += weight * s;
                    vs[b] += weight * v;
                }
            }
            x += step;
        }
        y += step;
    }

    let total: f32 = wsum.iter().sum();
    if total < 0.5 {
        return default_palette();
    }

    let stat = |b: usize| (hs[b] / wsum[b], ss[b] / wsum[b], vs[b] / wsum[b]);
    let mut order: Vec<usize> = (0..12).filter(|&b| wsum[b] > 0.0).collect();
    order.sort_by(|a, b| {
        wsum[*b]
            .partial_cmp(&wsum[*a])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let primary = stat(order[0]);
    let mut picks = vec![primary];
    for &b in &order[1..] {
        if picks.len() == 3 || wsum[b] < total * 0.04 {
            break;
        }
        let s = stat(b);
        if picks.iter().all(|p| hue_dist(p.0, s.0) >= 40.0) {
            picks.push(s);
        }
    }
    // Not enough distinct hues: derive neighbours of the primary.
    while picks.len() < 3 {
        let dh = if picks.len() == 1 { 35.0 } else { -35.0 };
        picks.push((primary.0 + dh, primary.1, primary.2));
    }

    let fin = |(h, s, v): (f32, f32, f32)| {
        hsv_to_color(h, (s * 1.1).clamp(0.45, 0.95), v.clamp(0.55, 0.95))
    };
    [fin(picks[0]), fin(picks[1]), fin(picks[2])]
}

// ───────────────────────────── animation state ─────────────────────────────

const FADE_SECS: f32 = 0.9;

#[derive(Clone, Debug)]
pub struct LavaState {
    from: Palette,
    to: Palette,
    /// 0 = fully `from`, 1 = fully `to`.
    mix: f32,
    /// Animation clock in seconds; only advances while playing.
    pub phase: f32,
    last: Option<Instant>,
}

impl Default for LavaState {
    fn default() -> Self {
        let p = default_palette();
        Self {
            from: p,
            to: p,
            mix: 1.0,
            phase: 0.0,
            last: None,
        }
    }
}

impl LavaState {
    /// Advance by one tick. `target` is the palette of the current song.
    pub fn tick(&mut self, now: Instant, playing: bool, target: Palette) {
        let dt = self
            .last
            .map_or(0.0, |l| now.duration_since(l).as_secs_f32())
            .min(0.1);
        self.last = Some(now);

        if target != self.to {
            self.from = self.blended();
            self.to = target;
            self.mix = 0.0;
        }
        if self.mix < 1.0 {
            self.mix = (self.mix + dt / FADE_SECS).min(1.0);
        }
        if playing {
            self.phase += dt;
        }
    }

    /// Still cross-fading colours (keep ticking even when paused).
    pub fn fading(&self) -> bool {
        self.mix < 1.0
    }

    pub fn blended(&self) -> Palette {
        let t = self.mix * self.mix * (3.0 - 2.0 * self.mix); // smoothstep
        [
            lerp_color(self.from[0], self.to[0], t),
            lerp_color(self.from[1], self.to[1], t),
            lerp_color(self.from[2], self.to[2], t),
        ]
    }

    /// Bright accent for controls and the active lyric line.
    pub fn accent(&self) -> Color {
        let c = self.blended()[0];
        let (h, s, v) = rgb_to_hsv(c.r, c.g, c.b);
        hsv_to_color(h, s.clamp(0.5, 0.9), v.max(0.88))
    }
}

// ───────────────────────────── canvas program ─────────────────────────────

pub struct Lava {
    pub colors: Palette,
    pub phase: f32,
}

/// colour index, centre x/y, drift amplitude x/y, speed x/y (rad/s), phase offset x/y, radius
/// (fractions of the larger window side).
const BLOBS: [(usize, f32, f32, f32, f32, f32, f32, f32, f32, f32); 5] = [
    (0, 0.28, 0.35, 0.22, 0.20, 0.17, 0.23, 0.0, 1.3, 0.42),
    (1, 0.72, 0.30, 0.20, 0.24, 0.21, 0.15, 2.1, 0.4, 0.38),
    (2, 0.55, 0.75, 0.25, 0.18, 0.13, 0.19, 4.0, 2.7, 0.36),
    (0, 0.85, 0.80, 0.14, 0.16, 0.24, 0.17, 1.1, 5.0, 0.30),
    (1, 0.12, 0.85, 0.16, 0.14, 0.19, 0.26, 3.3, 0.9, 0.30),
];

const RINGS: usize = 16;
const RING_ALPHA: f32 = 0.05;

impl<Message> canvas::Program<Message> for Lava {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let side = w.max(h);

        for (ci, cx, cy, ax, ay, wx, wy, px, py, r) in BLOBS {
            let x = w * (cx + ax * (self.phase * wx + px).sin());
            let y = h * (cy + ay * (self.phase * wy + py).sin());
            let radius = side * r;
            let base = self.colors[ci];

            // Soft falloff: stacked translucent discs, big to small.
            for k in 0..RINGS {
                let f = 1.0 - k as f32 / RINGS as f32;
                frame.fill(
                    &Path::circle(Point::new(x, y), radius * f),
                    Color { a: RING_ALPHA, ..base },
                );
            }
        }

        vec![frame.into_geometry()]
    }
}