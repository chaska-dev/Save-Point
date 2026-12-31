//! Editable play queue with shuffle and repeat.
//!
//! `items` is always the play order. Turning shuffle on remembers the
//! original order and shuffles everything except the current track, which
//! moves to the front; turning it off restores the original order. Edits made
//! while shuffled are applied to both orders.

use std::sync::Arc;

use crate::model::TrackInfo;

/// How the queue behaves when it runs out of tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    /// Next mode in the Off -> All -> One -> Off cycle.
    pub fn cycled(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// One entry of the queue. `uid` tells apart repeated copies of a track.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueItem {
    pub uid: u64,
    /// Shared with the original order, the UI and every snapshot.
    pub track: Arc<TrackInfo>,
}

/// Why the queue is moving forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advance {
    /// The current track ended on its own (repeat-one replays it).
    Auto,
    /// The user pressed "next" (repeat-one is ignored).
    Manual,
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    items: Vec<QueueItem>,
    current: Option<usize>,
    /// Original order, kept only while shuffle is on.
    unshuffled: Option<Vec<QueueItem>>,
    repeat: RepeatMode,
    next_uid: u64,
    rng: XorShift64,
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.current.and_then(|index| self.items.get(index))
    }

    pub fn shuffle(&self) -> bool {
        self.unshuffled.is_some()
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    /// Replaces the whole queue and selects `start` (clamped).
    pub fn set_tracks(&mut self, tracks: Vec<TrackInfo>, start: usize) {
        let shuffle = self.shuffle();
        self.unshuffled = None;
        self.items = tracks.into_iter().map(|t| self.make_item(t)).collect();
        self.current = if self.items.is_empty() {
            None
        } else {
            Some(start.min(self.items.len() - 1))
        };
        if shuffle {
            self.set_shuffle(true);
        }
    }

    /// Marks the current order as already shuffled (used when restoring a
    /// saved session) without reordering anything.
    pub fn mark_shuffled(&mut self) {
        if self.unshuffled.is_none() {
            self.unshuffled = Some(self.items.clone());
        }
    }

    /// Appends tracks at the end.
    pub fn append(&mut self, tracks: Vec<TrackInfo>) {
        for track in tracks {
            let item = self.make_item(track);
            if let Some(original) = &mut self.unshuffled {
                original.push(item.clone());
            }
            self.items.push(item);
        }
        if self.current.is_none() && !self.items.is_empty() {
            self.current = Some(0);
        }
    }

    /// Inserts tracks right after the current one ("play next").
    pub fn insert_next(&mut self, tracks: Vec<TrackInfo>) {
        let at = self.current.map_or(self.items.len(), |index| index + 1);
        let original_at = self.original_insert_position();
        for (offset, track) in tracks.into_iter().enumerate() {
            let item = self.make_item(track);
            if let (Some(original), Some(position)) = (&mut self.unshuffled, original_at) {
                original.insert(position + offset, item.clone());
            }
            self.items.insert(at + offset, item);
        }
        if self.current.is_none() && !self.items.is_empty() {
            self.current = Some(0);
        }
    }

    /// Removes the item at `index`. Returns true if it was the current one.
    /// After removing the current item, the following one becomes current.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        let removed = self.items.remove(index);
        if let Some(original) = &mut self.unshuffled {
            original.retain(|item| item.uid != removed.uid);
        }
        let was_current = self.current == Some(index);
        self.current = match self.current {
            _ if self.items.is_empty() => None,
            Some(current) if current > index => Some(current - 1),
            Some(current) if current == index => Some(current.min(self.items.len() - 1)),
            other => other,
        };
        was_current
    }

    /// Moves an item, keeping the current track selected.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        let current_uid = self.current().map(|item| item.uid);
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.current = current_uid.and_then(|uid| self.position_of(uid));
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.current = None;
        if let Some(original) = &mut self.unshuffled {
            original.clear();
        }
    }

    /// Makes `index` the current item. Returns false if out of range.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.items.len() {
            self.current = Some(index);
            true
        } else {
            false
        }
    }

    /// Index that `advance` would move to, without changing anything.
    pub fn peek_next(&self, reason: Advance) -> Option<usize> {
        let current = self.current?;
        if reason == Advance::Auto && self.repeat == RepeatMode::One {
            return Some(current);
        }
        if current + 1 < self.items.len() {
            Some(current + 1)
        } else if self.repeat != RepeatMode::Off && !self.items.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    /// Moves to the next item. Returns the new current index, or `None` at
    /// the end of the queue (the current item is then left unchanged).
    pub fn advance(&mut self, reason: Advance) -> Option<usize> {
        let next = self.peek_next(reason)?;
        self.current = Some(next);
        Some(next)
    }

    /// Moves to the previous item, wrapping around with repeat-all.
    /// At the start without repeat it stays on the first item.
    pub fn previous(&mut self) -> Option<usize> {
        let current = self.current?;
        let previous = if current > 0 {
            current - 1
        } else if self.repeat == RepeatMode::All {
            self.items.len() - 1
        } else {
            0
        };
        self.current = Some(previous);
        Some(previous)
    }

    /// Turns shuffle on or off (see module docs).
    pub fn set_shuffle(&mut self, enabled: bool) {
        match (enabled, self.unshuffled.is_some()) {
            (true, false) => {
                self.unshuffled = Some(self.items.clone());
                let current = self.current.map(|index| self.items.remove(index));
                self.rng.shuffle(&mut self.items);
                if let Some(item) = current {
                    self.items.insert(0, item);
                    self.current = Some(0);
                }
            }
            (false, true) => {
                let current_uid = self.current().map(|item| item.uid);
                if let Some(original) = self.unshuffled.take() {
                    self.items = original;
                }
                self.current = current_uid.and_then(|uid| self.position_of(uid));
            }
            _ => {}
        }
    }

    fn make_item(&mut self, track: TrackInfo) -> QueueItem {
        self.next_uid += 1;
        QueueItem {
            uid: self.next_uid,
            track: Arc::new(track),
        }
    }

    fn position_of(&self, uid: u64) -> Option<usize> {
        self.items.iter().position(|item| item.uid == uid)
    }

    /// Where "play next" items go in the original (unshuffled) order.
    fn original_insert_position(&self) -> Option<usize> {
        let original = self.unshuffled.as_ref()?;
        let current_uid = self.current().map(|item| item.uid);
        Some(
            current_uid
                .and_then(|uid| original.iter().position(|item| item.uid == uid))
                .map_or(original.len(), |index| index + 1),
        )
    }
}

/// Tiny non-cryptographic PRNG for shuffling (avoids an extra dependency).
#[derive(Debug, Clone)]
struct XorShift64(u64);

impl Default for XorShift64 {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self(seed | 1)
    }
}

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Fisher-Yates shuffle.
    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next_u64() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(names: &[&str]) -> Vec<TrackInfo> {
        names
            .iter()
            .map(|n| TrackInfo::from_path(format!("{n}.mp3")))
            .collect()
    }

    fn titles(queue: &Queue) -> Vec<String> {
        queue
            .items()
            .iter()
            .map(|i| i.track.title.clone())
            .collect()
    }

    fn current_title(queue: &Queue) -> Option<String> {
        queue.current().map(|i| i.track.title.clone())
    }

    #[test]
    fn advance_stops_at_end_without_repeat() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b"]), 0);
        assert_eq!(q.advance(Advance::Auto), Some(1));
        assert_eq!(q.advance(Advance::Auto), None);
        assert_eq!(q.current_index(), Some(1));
    }

    #[test]
    fn repeat_all_wraps_both_ways() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c"]), 2);
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.advance(Advance::Auto), Some(0));
        assert_eq!(q.previous(), Some(2));
    }

    #[test]
    fn repeat_one_only_applies_to_auto_advance() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b"]), 0);
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.advance(Advance::Auto), Some(0));
        assert_eq!(q.advance(Advance::Manual), Some(1));
    }

    #[test]
    fn previous_at_start_stays_without_repeat() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b"]), 0);
        assert_eq!(q.previous(), Some(0));
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut q = Queue::new();
        assert_eq!(q.advance(Advance::Manual), None);
        assert_eq!(q.previous(), None);
        assert!(!q.remove(3));
        q.move_item(0, 1);
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert!(q.is_empty());
    }

    #[test]
    fn start_index_is_clamped() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b"]), 99);
        assert_eq!(q.current_index(), Some(1));
    }

    #[test]
    fn remove_before_current_keeps_current_track() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c"]), 2);
        assert!(!q.remove(0));
        assert_eq!(current_title(&q).as_deref(), Some("c"));
    }

    #[test]
    fn remove_current_selects_following_track() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c"]), 1);
        assert!(q.remove(1));
        assert_eq!(current_title(&q).as_deref(), Some("c"));
        assert!(q.remove(1));
        assert_eq!(current_title(&q).as_deref(), Some("a"));
        assert!(q.remove(0));
        assert_eq!(q.current_index(), None);
    }

    #[test]
    fn move_keeps_current_track() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c"]), 0);
        q.move_item(0, 2);
        assert_eq!(titles(&q), ["b", "c", "a"]);
        assert_eq!(q.current_index(), Some(2));
    }

    #[test]
    fn insert_next_goes_after_current() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b"]), 0);
        q.insert_next(tracks(&["x", "y"]));
        assert_eq!(titles(&q), ["a", "x", "y", "b"]);
    }

    #[test]
    fn shuffle_keeps_current_first_and_all_items() {
        let mut q = Queue::new();
        let names: Vec<String> = (0..50).map(|i| format!("t{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        q.set_tracks(tracks(&refs), 10);
        q.set_shuffle(true);
        assert_eq!(q.current_index(), Some(0));
        assert_eq!(current_title(&q).as_deref(), Some("t10"));
        let mut shuffled = titles(&q);
        shuffled.sort();
        let mut expected = names.clone();
        expected.sort();
        assert_eq!(shuffled, expected);
    }

    #[test]
    fn unshuffle_restores_order_and_current() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c", "d", "e"]), 2);
        q.set_shuffle(true);
        q.advance(Advance::Manual);
        let playing = current_title(&q);
        q.set_shuffle(false);
        assert_eq!(titles(&q), ["a", "b", "c", "d", "e"]);
        assert_eq!(current_title(&q), playing);
    }

    #[test]
    fn edits_while_shuffled_survive_unshuffle() {
        let mut q = Queue::new();
        q.set_tracks(tracks(&["a", "b", "c"]), 0);
        q.set_shuffle(true);
        q.append(tracks(&["z"]));
        let index_of_b = titles(&q).iter().position(|t| t == "b").expect("b present");
        q.remove(index_of_b);
        q.set_shuffle(false);
        assert_eq!(titles(&q), ["a", "c", "z"]);
    }

    #[test]
    fn repeat_mode_cycles() {
        assert_eq!(RepeatMode::Off.cycled(), RepeatMode::All);
        assert_eq!(RepeatMode::All.cycled(), RepeatMode::One);
        assert_eq!(RepeatMode::One.cycled(), RepeatMode::Off);
    }
}
