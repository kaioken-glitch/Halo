//! "Log a play after 10 s of real listening": counts only time spent playing.

#[derive(Clone, Debug)]
pub struct ListenTimer {
    threshold: f32,
    heard: f32,
    fired: bool,
}

impl ListenTimer {
    pub const DEFAULT_THRESHOLD: f32 = 10.0;

    pub fn new(threshold_secs: f32) -> Self {
        Self {
            threshold: threshold_secs,
            heard: 0.0,
            fired: false,
        }
    }

    /// Call when a new track starts.
    pub fn reset(&mut self) {
        self.heard = 0.0;
        self.fired = false;
    }

    pub fn heard(&self) -> f32 {
        self.heard
    }

    /// Feed elapsed time; only counts while `playing`. Returns true exactly once per track.
    pub fn tick(&mut self, dt: f32, playing: bool) -> bool {
        if self.fired || !playing {
            return false;
        }
        self.heard += dt.max(0.0);
        if self.heard >= self.threshold {
            self.fired = true;
            true
        } else {
            false
        }
    }
}

impl Default for ListenTimer {
    fn default() -> Self {
        Self::new(Self::DEFAULT_THRESHOLD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_while_playing() {
        let mut t = ListenTimer::default();
        assert!(!t.tick(9.0, false));
        assert_eq!(t.heard(), 0.0);
        assert!(!t.tick(9.0, true));
        assert!(t.tick(1.5, true));
    }

    #[test]
    fn fires_once_then_rearms_on_reset() {
        let mut t = ListenTimer::new(5.0);
        assert!(t.tick(6.0, true));
        assert!(!t.tick(6.0, true));
        t.reset();
        assert!(t.tick(6.0, true));
    }
}
