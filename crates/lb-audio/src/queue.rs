//! Play queue: ordering, shuffle, repeat, history. Generic over the item type.
//!
//! `items` is the canonical order. `order` is the play order (indices into `items`);
//! shuffle permutes `order` only, so turning shuffle off restores the original order.

const HISTORY_CAP: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug)]
pub struct Queue<T> {
    items: Vec<T>,
    order: Vec<usize>,
    pos: Option<usize>,
    shuffle: bool,
    repeat: Repeat,
    history: Vec<T>,
    seed: u64,
}

impl<T: Clone> Default for Queue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> Queue<T> {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            order: Vec::new(),
            pos: None,
            shuffle: false,
            repeat: Repeat::Off,
            history: Vec::new(),
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }

    // ---- reading ----

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn current(&self) -> Option<&T> {
        let k = *self.order.get(self.pos?)?;
        self.items.get(k)
    }

    /// Position of the current item in play order.
    pub fn position(&self) -> Option<usize> {
        self.pos
    }

    /// Everything after the current item, in play order.
    pub fn upcoming(&self) -> Vec<&T> {
        let start = self.pos.map_or(0, |p| p + 1);
        self.order
            .iter()
            .skip(start)
            .filter_map(|&k| self.items.get(k))
            .collect()
    }

    /// The whole queue in play order.
    pub fn in_order(&self) -> Vec<&T> {
        self.order
            .iter()
            .filter_map(|&k| self.items.get(k))
            .collect()
    }

    /// Tracks already played, oldest first (capped).
    pub fn history(&self) -> &[T] {
        &self.history
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    // ---- replacing ----

    /// Replace the queue and point at `start`. Clears history.
    pub fn set(&mut self, items: Vec<T>, start: usize) {
        self.order = (0..items.len()).collect();
        self.pos = if items.is_empty() {
            None
        } else {
            Some(start.min(items.len() - 1))
        };
        self.items = items;
        self.history.clear();
        if self.shuffle {
            let from = self.pos.map_or(0, |p| p + 1);
            self.shuffle_tail(from);
        }
    }

    // ---- moving ----

    /// Next item. `auto` is true when a track ended on its own (Repeat::One replays it);
    /// false for a manual skip. Returns None at the end of the queue (position unchanged).
    pub fn advance(&mut self, auto: bool) -> Option<&T> {
        if auto && self.repeat == Repeat::One && self.pos.is_some() {
            return self.current();
        }
        let next = self.pos.map_or(0, |p| p + 1);
        if next < self.order.len() {
            self.push_history();
            self.pos = Some(next);
        } else if self.repeat == Repeat::All && !self.order.is_empty() {
            self.push_history();
            if self.shuffle {
                self.shuffle_tail(0);
            }
            self.pos = Some(0);
        } else {
            return None;
        }
        self.current()
    }

    /// Previous item, or None if there is nothing earlier (caller restarts the track).
    pub fn previous(&mut self) -> Option<&T> {
        let p = self.pos?;
        if p > 0 {
            self.pos = Some(p - 1);
        } else if self.repeat == Repeat::All && self.order.len() > 1 {
            self.pos = Some(self.order.len() - 1);
        } else {
            return None;
        }
        self.current()
    }

    /// Jump to a position in play order.
    pub fn jump(&mut self, pos: usize) -> Option<&T> {
        if pos >= self.order.len() {
            return None;
        }
        if self.pos != Some(pos) {
            self.push_history();
        }
        self.pos = Some(pos);
        self.current()
    }

    // ---- editing ----

    pub fn play_next(&mut self, item: T) {
        let k = self.items.len();
        self.items.push(item);
        let at = self.pos.map_or(self.order.len(), |p| p + 1);
        self.order.insert(at, k);
    }

    pub fn play_later(&mut self, item: T) {
        let k = self.items.len();
        self.items.push(item);
        self.order.push(k);
    }

    /// Remove by play-order position. Returns the item and whether it was the current one;
    /// if it was, `current()` now points at the item that followed it (or the last item).
    pub fn remove(&mut self, pos: usize) -> Option<(T, bool)> {
        if pos >= self.order.len() {
            return None;
        }
        let was_current = self.pos == Some(pos);
        let k = self.order.remove(pos);
        let item = self.items.remove(k);
        for o in &mut self.order {
            if *o > k {
                *o -= 1;
            }
        }
        let len = self.order.len();
        self.pos = match self.pos {
            None => None,
            Some(_) if len == 0 => None,
            Some(p) if pos < p => Some(p - 1),
            Some(p) if pos == p => Some(p.min(len - 1)),
            Some(p) => Some(p),
        };
        Some((item, was_current))
    }

    /// Reorder in play order (drag to reorder). The current item keeps playing.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        let len = self.order.len();
        if from >= len || to >= len {
            return false;
        }
        let cur = self.pos.and_then(|p| self.order.get(p).copied());
        let k = self.order.remove(from);
        self.order.insert(to, k);
        self.pos = cur.and_then(|c| self.order.iter().position(|&x| x == c));
        true
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    /// Shuffle reorders only what is still upcoming; turning it off restores canonical order.
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            let from = self.pos.map_or(0, |p| p + 1);
            self.shuffle_tail(from);
        } else {
            let cur = self.pos.and_then(|p| self.order.get(p).copied());
            self.order = (0..self.items.len()).collect();
            self.pos = cur;
        }
    }

    // ---- internals ----

    fn push_history(&mut self) {
        if let Some(t) = self.current().cloned() {
            self.history.push(t);
            if self.history.len() > HISTORY_CAP {
                self.history.remove(0);
            }
        }
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Fisher-Yates over `order[from..]`.
    fn shuffle_tail(&mut self, from: usize) {
        let n = self.order.len();
        if n.saturating_sub(from) < 2 {
            return;
        }
        for i in (from + 1..n).rev() {
            let j = from + (self.next_rand() % ((i - from + 1) as u64)) as usize;
            self.order.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(n: u32) -> Queue<u32> {
        let mut q = Queue::new();
        q.set((0..n).collect(), 0);
        q
    }

    fn up(q: &Queue<u32>) -> Vec<u32> {
        q.upcoming().into_iter().copied().collect()
    }

    #[test]
    fn advance_walks_then_stops_at_end() {
        let mut q = make(3);
        assert_eq!(q.current().copied(), Some(0));
        assert_eq!(q.advance(false).copied(), Some(1));
        assert_eq!(q.advance(false).copied(), Some(2));
        assert_eq!(q.advance(false), None);
        assert_eq!(q.current().copied(), Some(2));
    }

    #[test]
    fn repeat_all_wraps() {
        let mut q = make(2);
        q.set_repeat(Repeat::All);
        assert_eq!(q.advance(false).copied(), Some(1));
        assert_eq!(q.advance(false).copied(), Some(0));
    }

    #[test]
    fn repeat_one_replays_on_auto_but_skips_manually() {
        let mut q = make(3);
        q.set_repeat(Repeat::One);
        assert_eq!(q.advance(true).copied(), Some(0));
        assert_eq!(q.advance(false).copied(), Some(1));
    }

    #[test]
    fn previous_stops_at_start() {
        let mut q = make(3);
        assert_eq!(q.previous(), None);
        q.advance(false);
        assert_eq!(q.previous().copied(), Some(0));
    }

    #[test]
    fn history_records_played_tracks() {
        let mut q = make(3);
        q.advance(false);
        q.advance(false);
        assert_eq!(q.history(), &[0u32, 1][..]);
    }

    #[test]
    fn play_next_and_later() {
        let mut q = make(3);
        q.play_next(99);
        assert_eq!(up(&q), vec![99, 1, 2]);
        q.play_later(77);
        assert_eq!(up(&q), vec![99, 1, 2, 77]);
    }

    #[test]
    fn play_next_on_empty_queue_starts_at_it() {
        let mut q = Queue::new();
        q.play_next(5u32);
        assert_eq!(q.current(), None);
        assert_eq!(q.advance(false).copied(), Some(5));
    }

    #[test]
    fn remove_before_current_keeps_current() {
        let mut q = make(4);
        q.jump(2);
        assert_eq!(q.remove(0), Some((0, false)));
        assert_eq!(q.position(), Some(1));
        assert_eq!(q.current().copied(), Some(2));
    }

    #[test]
    fn remove_current_points_at_the_next_item() {
        let mut q = make(4);
        q.advance(false);
        assert_eq!(q.remove(1), Some((1, true)));
        assert_eq!(q.current().copied(), Some(2));
    }

    #[test]
    fn remove_last_current_falls_back_to_previous() {
        let mut q = make(2);
        q.advance(false);
        assert_eq!(q.remove(1), Some((1, true)));
        assert_eq!(q.current().copied(), Some(0));
    }

    #[test]
    fn move_item_reorders_and_tracks_current() {
        let mut q = make(4);
        assert!(q.move_item(3, 1));
        assert_eq!(up(&q), vec![3, 1, 2]);
        assert!(q.move_item(0, 2));
        assert_eq!(q.current().copied(), Some(0));
        assert_eq!(q.position(), Some(2));
        assert!(!q.move_item(0, 9));
    }

    #[test]
    fn shuffle_keeps_current_and_set_of_items_then_restores() {
        let mut q = make(20);
        q.set_shuffle(true);
        assert_eq!(q.current().copied(), Some(0));
        let mut shuffled = up(&q);
        shuffled.sort_unstable();
        assert_eq!(shuffled, (1..20).collect::<Vec<u32>>());
        q.set_shuffle(false);
        assert_eq!(up(&q), (1..20).collect::<Vec<u32>>());
    }

    #[test]
    fn shuffle_toggle_midway_keeps_current() {
        let mut q = make(10);
        for _ in 0..3 {
            q.advance(false);
        }
        q.set_shuffle(true);
        assert_eq!(q.current().copied(), Some(3));
        q.set_shuffle(false);
        assert_eq!(q.current().copied(), Some(3));
        assert_eq!(up(&q), (4..10).collect::<Vec<u32>>());
    }

    #[test]
    fn jump_out_of_range_is_ignored() {
        let mut q = make(2);
        assert_eq!(q.jump(5), None);
        assert_eq!(q.position(), Some(0));
    }
}
