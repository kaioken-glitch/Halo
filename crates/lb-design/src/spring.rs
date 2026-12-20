//! Closed-form damped spring. Retargetable with velocity preserved.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    /// Natural angular frequency (rad/s).
    omega: f32,
    /// Damping ratio: 1 = critical, <1 = overshoot, >1 = sluggish.
    zeta: f32,
}

impl Spring {
    /// `response`: roughly one oscillation period / 2pi-scaled response time in seconds.
    pub fn new(response: f32, zeta: f32) -> Self {
        Self {
            omega: std::f32::consts::TAU / response.max(1e-3),
            zeta: zeta.max(0.01),
        }
    }

    // Presets from the brief (hover 120ms, press 80ms, page 350ms).
    pub fn hover() -> Self {
        Self::new(0.12, 1.0)
    }
    pub fn press() -> Self {
        Self::new(0.08, 1.0)
    }
    pub fn page() -> Self {
        Self::new(0.35, 0.9)
    }
    /// Slight overshoot for artwork expand.
    pub fn expand() -> Self {
        Self::new(0.45, 0.8)
    }

    /// Advance displacement `d` (value - target) and velocity `v` by `t` seconds.
    fn advance(&self, d0: f32, v0: f32, t: f32) -> (f32, f32) {
        let (w, z) = (self.omega, self.zeta);
        if (z - 1.0).abs() < 1e-4 {
            let e = (-w * t).exp();
            let b = v0 + w * d0;
            (e * (d0 + b * t), e * (v0 - w * b * t))
        } else if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let (s, c) = (wd * t).sin_cos();
            let b = (v0 + z * w * d0) / wd;
            let d = e * (d0 * c + b * s);
            let v = e * (-z * w * (d0 * c + b * s) + (-d0 * wd * s + b * wd * c));
            (d, v)
        } else {
            let s = w * (z * z - 1.0).sqrt();
            let (r1, r2) = (-w * z + s, -w * z - s);
            let c2 = (v0 - r1 * d0) / (r2 - r1);
            let c1 = d0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Animator {
    pub value: f32,
    pub velocity: f32,
    target: f32,
    spring: Spring,
}

impl Animator {
    pub fn new(value: f32, spring: Spring) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            spring,
        }
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// Retarget mid-flight. Velocity is preserved.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Reduce Motion: jump with no animation.
    pub fn jump_to(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_animating(&self) -> bool {
        (self.value - self.target).abs() > 1e-3 || self.velocity.abs() > 1e-2
    }

    /// Advance by `dt` seconds. Returns true while still animating
    /// (drive your frame requests from this; stop ticking when false).
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_animating() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let (d, v) = self
            .spring
            .advance(self.value - self.target, self.velocity, dt.max(0.0));
        self.value = self.target + d;
        self.velocity = v;
        if !self.is_animating() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: &mut Animator, secs: f32) {
        let dt = 1.0 / 120.0;
        for _ in 0..(secs / dt) as usize {
            a.step(dt);
        }
    }

    #[test]
    fn converges_and_stops() {
        for sp in [
            Spring::hover(),
            Spring::page(),
            Spring::expand(),
            Spring::new(0.3, 2.0),
        ] {
            let mut a = Animator::new(0.0, sp);
            a.set_target(1.0);
            run(&mut a, 2.0);
            assert!(!a.is_animating());
            assert_eq!(a.value, 1.0);
        }
    }

    #[test]
    fn critical_does_not_overshoot() {
        let mut a = Animator::new(0.0, Spring::hover());
        a.set_target(1.0);
        let mut max = 0.0f32;
        for _ in 0..240 {
            a.step(1.0 / 120.0);
            max = max.max(a.value);
        }
        assert!(max <= 1.0 + 1e-3, "{max}");
    }

    #[test]
    fn underdamped_overshoots() {
        let mut a = Animator::new(0.0, Spring::expand());
        a.set_target(1.0);
        let mut max = 0.0f32;
        for _ in 0..240 {
            a.step(1.0 / 120.0);
            max = max.max(a.value);
        }
        assert!(max > 1.001, "{max}");
    }

    #[test]
    fn retarget_preserves_velocity() {
        let mut a = Animator::new(0.0, Spring::page());
        a.set_target(1.0);
        for _ in 0..10 {
            a.step(1.0 / 120.0);
        }
        let (v, x) = (a.velocity, a.value);
        a.set_target(2.0);
        assert_eq!(a.velocity, v);
        assert_eq!(a.value, x);
    }

    #[test]
    fn idle_does_not_animate() {
        let mut a = Animator::new(5.0, Spring::hover());
        assert!(!a.step(0.016));
    }

    #[test]
    fn step_is_frame_rate_independent() {
        let mut a = Animator::new(0.0, Spring::page());
        let mut b = a;
        a.set_target(1.0);
        b.set_target(1.0);
        for _ in 0..30 {
            a.step(1.0 / 60.0);
        }
        for _ in 0..60 {
            b.step(1.0 / 120.0);
        }
        assert!((a.value - b.value).abs() < 1e-3);
    }
}
