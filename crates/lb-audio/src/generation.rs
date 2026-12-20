//! Load-generation counter. Every load gets a new generation; events carrying an
//! older one are stale (the source was swapped) and must be ignored.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(u64);

#[derive(Debug, Default)]
pub struct Loads {
    latest: u64,
}

impl Loads {
    /// Start a new load; all earlier generations become stale.
    pub fn begin(&mut self) -> Generation {
        self.latest += 1;
        Generation(self.latest)
    }

    pub fn is_current(&self, g: Generation) -> bool {
        g.0 == self.latest
    }

    /// Invalidate everything in flight (e.g. on stop) without starting a load.
    pub fn invalidate(&mut self) {
        self.latest += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_load_makes_older_stale() {
        let mut l = Loads::default();
        let a = l.begin();
        assert!(l.is_current(a));
        let b = l.begin();
        assert!(!l.is_current(a));
        assert!(l.is_current(b));
    }

    #[test]
    fn invalidate_rejects_in_flight_loads() {
        let mut l = Loads::default();
        let a = l.begin();
        l.invalidate();
        assert!(!l.is_current(a));
    }
}
