//! The user's own order of the Songs view.
//!
//! The order is a list of paths kept in the database (see
//! [`super::Library::song_order`]). Songs it does not list yet (added after
//! the user arranged the list) go after the arranged ones, oldest first, so a
//! scan never shuffles what the user placed by hand.

use std::collections::HashMap;
use std::path::PathBuf;

use super::TrackRecord;

/// Puts `tracks` in the saved `order`. Tracks the order does not list follow
/// it by date added, keeping their incoming order on ties; paths of the order
/// that are no longer in the library are skipped.
pub fn apply_custom_order(tracks: Vec<TrackRecord>, order: &[PathBuf]) -> Vec<TrackRecord> {
    let mut rank: HashMap<&PathBuf, usize> = HashMap::with_capacity(order.len());
    for (position, path) in order.iter().enumerate() {
        rank.entry(path).or_insert(position);
    }
    let mut placed: Vec<(usize, TrackRecord)> = Vec::with_capacity(order.len());
    let mut rest: Vec<TrackRecord> = Vec::new();
    for track in tracks {
        match rank.get(&track.path) {
            Some(&position) => placed.push((position, track)),
            None => rest.push(track),
        }
    }
    placed.sort_by_key(|(position, _)| *position);
    rest.sort_by_key(|track| track.added_at);
    placed
        .into_iter()
        .map(|(_, track)| track)
        .chain(rest)
        .collect()
}

/// Moves the item at `from` so it ends up at index `to`; the items between
/// shift by one. Returns false (and changes nothing) when either index is out
/// of range or they are equal.
pub fn move_item<T>(items: &mut [T], from: usize, to: usize) -> bool {
    if from >= items.len() || to >= items.len() || from == to {
        return false;
    }
    if from < to {
        items[from..=to].rotate_left(1);
    } else {
        items[to..=from].rotate_right(1);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str, added_at: i64) -> TrackRecord {
        TrackRecord {
            id: 0,
            path: PathBuf::from(format!("C:/m/{name}.mp3")),
            title: name.to_owned(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            track_no: None,
            disc_no: None,
            year: None,
            genre: String::new(),
            duration_ms: None,
            cover: None,
            added_at,
        }
    }

    fn path(name: &str) -> PathBuf {
        PathBuf::from(format!("C:/m/{name}.mp3"))
    }

    fn titles(tracks: &[TrackRecord]) -> Vec<&str> {
        tracks.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn saved_order_comes_first_and_new_songs_follow_by_date() {
        let tracks = vec![
            track("a", 1),
            track("new-late", 9),
            track("b", 2),
            track("c", 3),
            track("new-early", 5),
        ];
        let order = [path("c"), path("gone"), path("a"), path("b")];
        let ordered = apply_custom_order(tracks, &order);
        assert_eq!(titles(&ordered), ["c", "a", "b", "new-early", "new-late"]);
    }

    #[test]
    fn empty_order_sorts_by_date_added() {
        let tracks = vec![track("b", 2), track("a", 1), track("c", 2)];
        let ordered = apply_custom_order(tracks, &[]);
        assert_eq!(titles(&ordered), ["a", "b", "c"]);
    }

    #[test]
    fn repeated_path_keeps_its_first_place() {
        let tracks = vec![track("a", 1), track("b", 2)];
        let ordered = apply_custom_order(tracks, &[path("b"), path("a"), path("b")]);
        assert_eq!(titles(&ordered), ["b", "a"]);
    }

    #[test]
    fn move_down_and_up() {
        let mut items = ['a', 'b', 'c', 'd', 'e'];
        assert!(move_item(&mut items, 1, 3));
        assert_eq!(items, ['a', 'c', 'd', 'b', 'e']);
        assert!(move_item(&mut items, 4, 0));
        assert_eq!(items, ['e', 'a', 'c', 'd', 'b']);
    }

    #[test]
    fn move_out_of_range_or_in_place_changes_nothing() {
        let mut items = ['a', 'b', 'c'];
        assert!(!move_item(&mut items, 1, 1));
        assert!(!move_item(&mut items, 3, 0));
        assert!(!move_item(&mut items, 0, 3));
        assert_eq!(items, ['a', 'b', 'c']);
    }
}
