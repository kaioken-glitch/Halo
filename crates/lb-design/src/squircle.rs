//! Continuous-curvature rounded rectangle (superellipse corners).
//! `outline` is for CPU paths/canvas; `sdf` mirrors what the GPU shader computes.

use std::f32::consts::FRAC_PI_2;

fn clamp_r(w: f32, h: f32, r: f32) -> f32 {
    r.min(w.min(h) * 0.5).max(0.0)
}

/// Counter-clockwise outline starting at the right edge, `segments` per corner.
/// Returns 4 * (segments + 1) points in a box (0,0)..(w,h).
pub fn outline(w: f32, h: f32, radius: f32, n: f32, segments: usize) -> Vec<(f32, f32)> {
    let r = clamp_r(w, h, radius);
    let seg = segments.max(2);
    let e = 2.0 / n.max(2.0);
    let mut pts = Vec::with_capacity(4 * (seg + 1));
    // Corner centres in traversal order: TR, TL, BL, BR.
    for corner in 0..4 {
        for i in 0..=seg {
            let t = FRAC_PI_2 * i as f32 / seg as f32;
            let c = t.cos().max(0.0).powf(e) * r;
            let s = t.sin().max(0.0).powf(e) * r;
            let p = match corner {
                0 => (w - r + c, r - s),
                1 => (r - s, r - c),
                2 => (r - c, h - r + s),
                _ => (w - r + s, h - r + c),
            };
            pts.push(p);
        }
    }
    pts
}

/// Signed distance (approx.) from point to the squircle box. Negative inside.
pub fn sdf(px: f32, py: f32, w: f32, h: f32, radius: f32, n: f32) -> f32 {
    let r = clamp_r(w, h, radius);
    let (hx, hy) = (w * 0.5, h * 0.5);
    let qx = (px - hx).abs() - (hx - r);
    let qy = (py - hy).abs() - (hy - r);
    if r > 0.0 && qx > 0.0 && qy > 0.0 {
        let (u, v) = (qx / r, qy / r);
        let f = u.powf(n) + v.powf(n) - 1.0;
        let gx = n / r * u.powf(n - 1.0);
        let gy = n / r * v.powf(n - 1.0);
        f / gx.hypot(gy)
    } else {
        qx.max(qy) - r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_stays_in_bounds_and_has_expected_len() {
        let pts = outline(100.0, 60.0, 14.0, 5.0, 12);
        assert_eq!(pts.len(), 4 * 13);
        for (x, y) in pts {
            assert!((-1e-3..=100.001).contains(&x), "{x}");
            assert!((-1e-3..=60.001).contains(&y), "{y}");
        }
    }

    #[test]
    fn outline_starts_on_right_edge() {
        let pts = outline(100.0, 60.0, 14.0, 5.0, 8);
        assert!((pts[0].0 - 100.0).abs() < 1e-3);
        assert!((pts[0].1 - 14.0).abs() < 1e-3);
    }

    #[test]
    fn squircle_is_squarer_than_circle() {
        // The 45-degree corner point sits farther out than a circular arc of the same radius.
        let r = 22.0;
        let pts = outline(100.0, 100.0, r, 5.0, 16);
        let (x, y) = pts[8]; // t = 45deg on the top-right corner
        let (dx, dy) = (x - (100.0 - r), (r - y));
        assert!(dx.hypot(dy) > r + 0.5);
    }

    #[test]
    fn sdf_signs() {
        assert!(sdf(50.0, 50.0, 100.0, 100.0, 22.0, 5.0) < 0.0);
        assert!(sdf(-5.0, -5.0, 100.0, 100.0, 22.0, 5.0) > 0.0);
        assert!(sdf(50.0, 0.0, 100.0, 100.0, 22.0, 5.0).abs() < 1e-3);
        assert!(sdf(0.0, 50.0, 100.0, 100.0, 22.0, 5.0).abs() < 1e-3);
    }

    #[test]
    fn zero_radius_is_a_plain_box() {
        assert!(sdf(1.0, 1.0, 10.0, 10.0, 0.0, 5.0) < 0.0);
        assert!(sdf(11.0, 5.0, 10.0, 10.0, 0.0, 5.0) > 0.0);
    }
}
