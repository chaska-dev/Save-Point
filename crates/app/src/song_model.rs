//! Lists of songs. The records are kept once and a row is only written out
//! when the UI shows it, so a long list costs little more than its records.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use music_core::library::TrackRecord;
use music_core::library::order::move_item;
use slint::{Model, ModelNotify, ModelTracker, SharedString};

use crate::SongRow;
use crate::format::{UNKNOWN_ALBUM, UNKNOWN_ARTIST, format_duration_ms, or_unknown};

/// What rows show besides the record itself; shared by every list.
#[derive(Default)]
pub struct Marks {
    pub favorites: RefCell<HashSet<PathBuf>>,
    /// File of the song that is playing.
    pub current: RefCell<Option<PathBuf>>,
}

pub struct SongModel {
    tracks: RefCell<Vec<TrackRecord>>,
    marks: Rc<Marks>,
    /// Rows shown at most (the Home window shows only the first songs).
    limit: usize,
    notify: ModelNotify,
}

impl SongModel {
    pub fn new(marks: Rc<Marks>, limit: usize) -> Rc<Self> {
        Rc::new(Self {
            tracks: RefCell::default(),
            marks,
            limit,
            notify: ModelNotify::default(),
        })
    }

    pub fn borrow(&self) -> Ref<'_, Vec<TrackRecord>> {
        self.tracks.borrow()
    }

    /// Replaces the whole list.
    pub fn set(&self, tracks: Vec<TrackRecord>) {
        *self.tracks.borrow_mut() = tracks;
        self.notify.reset();
    }

    pub fn take(&self) -> Vec<TrackRecord> {
        let tracks = self.tracks.take();
        self.notify.reset();
        tracks
    }

    /// Moves a song so it ends up at row `to`. Returns false if nothing
    /// changed.
    pub fn move_row(&self, from: usize, to: usize) -> bool {
        if !move_item(&mut self.tracks.borrow_mut(), from, to) {
            return false;
        }
        self.notify.row_removed(from, 1);
        self.notify.row_added(to, 1);
        true
    }

    /// Shows the rows matching `pick` again after their marks changed.
    pub fn refresh(&self, pick: impl Fn(&TrackRecord) -> bool) {
        let changed: Vec<usize> = (self.tracks.borrow().iter().take(self.limit))
            .enumerate()
            .filter(|(_, track)| pick(track))
            .map(|(row, _)| row)
            .collect();
        for row in changed {
            self.notify.row_changed(row);
        }
    }
}

impl Model for SongModel {
    type Data = SongRow;

    fn row_count(&self) -> usize {
        self.tracks.borrow().len().min(self.limit)
    }

    fn row_data(&self, row: usize) -> Option<SongRow> {
        let tracks = self.tracks.borrow();
        let track = tracks.get(row).filter(|_| row < self.limit)?;
        Some(SongRow {
            title: SharedString::from(track.title.as_str()),
            artist: or_unknown(&track.artist, UNKNOWN_ARTIST).into(),
            album: or_unknown(&track.album, UNKNOWN_ALBUM).into(),
            duration: format_duration_ms(track.duration_ms).into(),
            favorite: self.marks.favorites.borrow().contains(&track.path),
            current: self.marks.current.borrow().as_ref() == Some(&track.path),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}
