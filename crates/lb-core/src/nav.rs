use crate::route::Route;

/// Browser-style navigation history.
#[derive(Clone, Debug)]
pub struct History {
    stack: Vec<Route>,
    index: usize,
}

impl History {
    pub fn new(start: Route) -> Self {
        Self {
            stack: vec![start],
            index: 0,
        }
    }

    pub fn current(&self) -> Route {
        self.stack[self.index]
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.stack.len()
    }

    /// Navigate to `route`, dropping any forward entries. False if already there.
    pub fn push(&mut self, route: Route) -> bool {
        if route == self.current() {
            return false;
        }
        self.stack.truncate(self.index + 1);
        self.stack.push(route);
        self.index += 1;
        true
    }

    pub fn back(&mut self) -> bool {
        if self.can_back() {
            self.index -= 1;
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if self.can_forward() {
            self.index += 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_back_forward() {
        let mut h = History::new(Route::Home);
        assert!(!h.can_back() && !h.can_forward());
        assert!(h.push(Route::Library));
        assert!(h.push(Route::Playlists));
        assert_eq!(h.current(), Route::Playlists);
        assert!(h.back());
        assert_eq!(h.current(), Route::Library);
        assert!(h.forward());
        assert_eq!(h.current(), Route::Playlists);
        assert!(!h.forward());
    }

    #[test]
    fn duplicate_push_is_ignored() {
        let mut h = History::new(Route::Recent);
        assert!(!h.push(Route::Recent));
        assert!(!h.can_back());
    }

    #[test]
    fn push_truncates_forward_entries() {
        let mut h = History::new(Route::Home);
        h.push(Route::Library);
        h.push(Route::Playlists);
        h.back();
        h.push(Route::Recent);
        assert!(!h.can_forward());
        assert_eq!(h.current(), Route::Recent);
        h.back();
        assert_eq!(h.current(), Route::Library);
    }

    #[test]
    fn back_at_start_is_noop() {
        let mut h = History::new(Route::Search);
        assert!(!h.back());
        assert_eq!(h.current(), Route::Search);
    }
}
