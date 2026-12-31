//! Music library: an SQLite index of the user's files with full-text search,
//! album/artist grouping, cover thumbnails and the saved playback session.
//!
//! The UI thread owns a [`Library`] (read connection, fast queries); scans run
//! on their own thread with their own connection (see [`scanner`]). WAL mode
//! lets both work at the same time.

pub mod covers;
pub mod db;
pub mod order;
pub mod scanner;
pub mod tags;
pub mod watcher;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::model::TrackInfo;
use crate::playback::RepeatMode;

/// Library failures. None of them are fatal for the app.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("database schema: {0}")]
    Schema(String),

    #[error("I/O error: {0}")]
    Io(String),

    #[error("cannot read tags: {0}")]
    Tags(String),

    #[error("cannot write tags: {0}")]
    TagWrite(String),

    #[error("cannot process cover: {0}")]
    Cover(String),

    #[error("cannot watch folders: {0}")]
    Watch(String),
}

/// One indexed file.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRecord {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    /// Names many songs repeat are shared between the records of a list.
    pub artist: Arc<str>,
    pub album: Arc<str>,
    pub album_artist: Arc<str>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Arc<str>,
    pub duration_ms: Option<u64>,
    pub cover: Option<Arc<str>>,
    pub added_at: i64,
}

/// Identifies an album: (album artist, album title), compared without case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct AlbumKey {
    pub album_artist: String,
    pub album: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlbumSummary {
    pub key: AlbumKey,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
    pub cover: Option<String>,
    pub added_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtistSummary {
    pub name: String,
    pub track_count: u32,
    pub album_count: u32,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistSummary {
    pub id: i64,
    pub name: String,
    pub track_count: u32,
    pub duration_ms: u64,
    /// The cover picked by the user, else the cover of the first song that
    /// has one.
    pub cover: Option<String>,
    /// `cover` was picked by the user.
    pub custom_cover: bool,
}

/// Saved playback session, restored at the next start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionState {
    pub queue: Vec<PathBuf>,
    pub current: Option<usize>,
    pub position_secs: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
}

const TRACK_COLUMNS: &str = "id, path, title, artist, album, album_artist, track_no, disc_no, \
     year, genre, duration_ms, cover, added_at";

/// Album order inside lists: disc, track number, then title.
const ALBUM_ORDER: &str = "COALESCE(disc_no, 0), COALESCE(track_no, 0), title COLLATE NOCASE";

pub struct Library {
    connection: Connection,
    covers_dir: PathBuf,
}

impl Library {
    pub fn open(db_path: &Path, covers_dir: PathBuf) -> Result<Self, LibraryError> {
        Ok(Self {
            connection: db::open(db_path)?,
            covers_dir,
        })
    }

    pub fn open_in_memory(covers_dir: PathBuf) -> Result<Self, LibraryError> {
        Ok(Self {
            connection: db::open_in_memory()?,
            covers_dir,
        })
    }

    pub fn covers_dir(&self) -> &Path {
        &self.covers_dir
    }

    /// Full path of a cached cover file name.
    pub fn cover_path(&self, cover: &str) -> PathBuf {
        self.covers_dir.join(cover)
    }

    /// Converts a record into what the player needs.
    pub fn track_info(&self, record: &TrackRecord) -> TrackInfo {
        TrackInfo {
            path: record.path.clone(),
            track_id: Some(record.id),
            title: record.title.clone(),
            artist: non_empty(&record.artist),
            album: non_empty(&record.album),
            duration_secs: record.duration_ms.map(|ms| ms as f64 / 1000.0),
            cover: record.cover.as_deref().map(|c| self.cover_path(c)),
        }
    }

    pub fn track_count(&self) -> Result<u64, LibraryError> {
        let count: i64 = self
            .connection
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// All tracks sorted by title.
    pub fn tracks(&self) -> Result<Vec<TrackRecord>, LibraryError> {
        self.query_tracks(
            &format!("SELECT {TRACK_COLUMNS} FROM tracks ORDER BY title COLLATE NOCASE, artist COLLATE NOCASE"),
            [],
        )
    }

    /// Albums sorted by title.
    pub fn albums(&self) -> Result<Vec<AlbumSummary>, LibraryError> {
        self.query_albums("album COLLATE NOCASE, album_artist COLLATE NOCASE", None)
    }

    /// Most recently added albums first.
    pub fn recent_albums(&self, limit: usize) -> Result<Vec<AlbumSummary>, LibraryError> {
        self.query_albums("MAX(added_at) DESC", Some(limit))
    }

    pub fn album_tracks(&self, key: &AlbumKey) -> Result<Vec<TrackRecord>, LibraryError> {
        self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks \
                 WHERE album_artist = ?1 COLLATE NOCASE AND album = ?2 COLLATE NOCASE \
                 ORDER BY {ALBUM_ORDER}"
            ),
            params![key.album_artist, key.album],
        )
    }

    /// Artists sorted by name, with a representative cover.
    pub fn artists(&self) -> Result<Vec<ArtistSummary>, LibraryError> {
        let mut statement = self.connection.prepare(
            "SELECT artist, COUNT(*), COUNT(DISTINCT album COLLATE NOCASE), MAX(cover) \
             FROM tracks GROUP BY artist COLLATE NOCASE ORDER BY artist COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ArtistSummary {
                name: row.get(0)?,
                track_count: row.get(1)?,
                album_count: row.get(2)?,
                cover: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Tracks by an artist (as track or album artist), grouped by album.
    pub fn artist_tracks(&self, artist: &str) -> Result<Vec<TrackRecord>, LibraryError> {
        self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks \
                 WHERE artist = ?1 COLLATE NOCASE OR album_artist = ?1 COLLATE NOCASE \
                 ORDER BY COALESCE(year, 0), album COLLATE NOCASE, {ALBUM_ORDER}"
            ),
            params![artist],
        )
    }

    /// Prefix full-text search over title, artist and album, best first.
    /// Accents and case are ignored ("cancion" finds "Canción").
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<TrackRecord>, LibraryError> {
        let Some(fts) = fts_query(query) else {
            return Ok(Vec::new());
        };
        self.query_tracks(
            &format!(
                "SELECT {} FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid \
                 WHERE tracks_fts MATCH ?1 ORDER BY rank LIMIT ?2",
                prefixed_columns("t")
            ),
            params![fts, limit as i64],
        )
    }

    /// Looks up records for the given paths (missing ones are absent).
    pub fn tracks_by_paths(
        &self,
        paths: &[PathBuf],
    ) -> Result<HashMap<PathBuf, TrackRecord>, LibraryError> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {TRACK_COLUMNS} FROM tracks WHERE path = ?1"
        ))?;
        let mut names = Names::default();
        let mut found = HashMap::new();
        for path in paths {
            let Some(text) = path.to_str() else { continue };
            if let Some(record) = statement
                .query_row([text], |row| track_from_row(row, &mut names))
                .optional()?
            {
                found.insert(path.clone(), record);
            }
        }
        Ok(found)
    }

    /// Favorite tracks, most recently added first.
    pub fn favorite_tracks(&self) -> Result<Vec<TrackRecord>, LibraryError> {
        self.query_tracks(
            &format!(
                "SELECT {} FROM favorites f JOIN tracks t ON t.path = f.path \
                 ORDER BY f.added_at DESC, t.title COLLATE NOCASE",
                prefixed_columns("t")
            ),
            [],
        )
    }

    pub fn is_favorite(&self, path: &Path) -> Result<bool, LibraryError> {
        let Some(text) = path.to_str() else {
            return Ok(false);
        };
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM favorites WHERE path = ?1",
                [text],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn set_favorite(&self, path: &Path, favorite: bool) -> Result<(), LibraryError> {
        let Some(text) = path.to_str() else {
            return Ok(());
        };
        if favorite {
            self.connection.execute(
                "INSERT INTO favorites (path, added_at) VALUES (?1, ?2) \
                 ON CONFLICT(path) DO NOTHING",
                params![text, unix_now_millis()],
            )?;
        } else {
            self.connection
                .execute("DELETE FROM favorites WHERE path = ?1", [text])?;
        }
        Ok(())
    }

    /// Creates or replaces the playlist imported from `source` (a YouTube
    /// playlist ID). Its songs are stored by path in the given order; a path
    /// may appear more than once. Importing it again (a refresh) replaces
    /// the songs but keeps the name, which the user may have changed.
    /// Returns the playlist ID.
    pub fn save_imported_playlist(
        &mut self,
        source: &str,
        name: &str,
        paths: &[PathBuf],
    ) -> Result<i64, LibraryError> {
        let now = unix_now_millis();
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO playlists (name, source, created_at, updated_at) VALUES (?1, ?2, ?3, ?3) \
             ON CONFLICT(source) DO UPDATE SET updated_at = excluded.updated_at",
            params![name, source, now],
        )?;
        let id: i64 = transaction.query_row(
            "SELECT id FROM playlists WHERE source = ?1",
            [source],
            |row| row.get(0),
        )?;
        transaction.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [id])?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO playlist_tracks (playlist_id, position, path) VALUES (?1, ?2, ?3)",
            )?;
            let texts = paths.iter().filter_map(|path| path.to_str());
            for (position, text) in texts.enumerate() {
                insert.execute(params![id, position as i64, text])?;
            }
        }
        transaction.commit()?;
        Ok(id)
    }

    /// The YouTube playlist (ID, or link) a playlist was imported from;
    /// `None` for one the user made.
    pub fn playlist_source(&self, id: i64) -> Result<Option<String>, LibraryError> {
        let source = self
            .connection
            .query_row("SELECT source FROM playlists WHERE id = ?1", [id], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()?;
        Ok(source.flatten())
    }

    /// Creates an empty playlist made by the user (no YouTube source) and
    /// returns its ID.
    pub fn create_playlist(&self, name: &str) -> Result<i64, LibraryError> {
        let now = unix_now_millis();
        self.connection.execute(
            "INSERT INTO playlists (name, source, created_at, updated_at) VALUES (?1, NULL, ?2, ?2)",
            params![name, now],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Adds a song at the end of a playlist (a song may be there twice).
    pub fn add_to_playlist(&self, id: i64, path: &Path) -> Result<(), LibraryError> {
        let text = path_text(path)?;
        self.connection.execute(
            "INSERT INTO playlist_tracks (playlist_id, position, path) \
             VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks \
                          WHERE playlist_id = ?1), ?2)",
            params![id, text],
        )?;
        self.connection.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, unix_now_millis()],
        )?;
        Ok(())
    }

    /// Playlists, most recently updated first. Counts, length and cover only
    /// include songs that are indexed.
    pub fn playlists(&self) -> Result<Vec<PlaylistSummary>, LibraryError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT p.id, p.name, COUNT(t.id), COALESCE(SUM(t.duration_ms), 0), \
             COALESCE(p.custom_cover, \
              (SELECT t2.cover FROM playlist_tracks pt2 JOIN tracks t2 ON t2.path = pt2.path \
               WHERE pt2.playlist_id = p.id AND t2.cover IS NOT NULL \
               ORDER BY pt2.position LIMIT 1)), \
             p.custom_cover IS NOT NULL \
             FROM playlists p \
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id \
             LEFT JOIN tracks t ON t.path = pt.path \
             GROUP BY p.id ORDER BY p.updated_at DESC, p.name COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(PlaylistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                track_count: row.get(2)?,
                duration_ms: row.get::<_, i64>(3)?.max(0) as u64,
                cover: row.get(4)?,
                custom_cover: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Uses the image in `data` (PNG or JPEG) as the cover of a playlist. A
    /// square thumbnail is stored in the cover cache; the songs keep their
    /// own artwork.
    pub fn set_playlist_cover(&self, id: i64, data: &[u8]) -> Result<(), LibraryError> {
        // A new name each time, so cached decoded images never go stale.
        let name = format!("playlist-{id}-{}.jpg", unix_now_millis());
        let dest = self.cover_path(&name);
        covers::write_thumbnail(data, &dest)?;
        let previous = self.custom_cover(id)?;
        let updated = self.connection.execute(
            "UPDATE playlists SET custom_cover = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        let stale = if updated == 0 { Some(name) } else { previous };
        self.remove_cover(stale);
        Ok(())
    }

    /// Goes back to the cover of the playlist's first song.
    pub fn clear_playlist_cover(&self, id: i64) -> Result<(), LibraryError> {
        let previous = self.custom_cover(id)?;
        self.connection.execute(
            "UPDATE playlists SET custom_cover = NULL WHERE id = ?1",
            [id],
        )?;
        self.remove_cover(previous);
        Ok(())
    }

    /// Deletes a cover file nothing uses any more.
    fn remove_cover(&self, name: Option<String>) {
        if let Some(name) = name {
            let _ = std::fs::remove_file(self.cover_path(&name));
        }
    }

    fn custom_cover(&self, id: i64) -> Result<Option<String>, LibraryError> {
        Ok(self
            .connection
            .query_row(
                "SELECT custom_cover FROM playlists WHERE id = ?1",
                [id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// A small named value kept with the session (e.g. the collection played
    /// last).
    pub fn session_value(&self, key: &str) -> Result<Option<String>, LibraryError> {
        Ok(self
            .connection
            .query_row(
                "SELECT value FROM session_values WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_session_value(&self, key: &str, value: &str) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT INTO session_values (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// The user's order of the Songs view, first song first. Empty until
    /// the user arranges the songs.
    pub fn song_order(&self) -> Result<Vec<PathBuf>, LibraryError> {
        let mut statement = self
            .connection
            .prepare("SELECT path FROM song_order ORDER BY position")?;
        let paths = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|path| path.map(PathBuf::from))
            .collect::<Result<_, _>>()?;
        Ok(paths)
    }

    /// Replaces the user's order of the Songs view. A path listed twice
    /// keeps its first place.
    pub fn set_song_order(&mut self, paths: &[PathBuf]) -> Result<(), LibraryError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM song_order", [])?;
        {
            let mut insert = transaction
                .prepare("INSERT OR IGNORE INTO song_order (position, path) VALUES (?1, ?2)")?;
            for (position, path) in paths.iter().enumerate() {
                if let Some(text) = path.to_str() {
                    insert.execute(params![i64::try_from(position).unwrap_or(i64::MAX), text])?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Indexed songs of a playlist in playlist order (repeats included).
    pub fn playlist_tracks(&self, id: i64) -> Result<Vec<TrackRecord>, LibraryError> {
        self.query_tracks(
            &format!(
                "SELECT {} FROM playlist_tracks pt JOIN tracks t ON t.path = pt.path \
                 WHERE pt.playlist_id = ?1 ORDER BY pt.position",
                prefixed_columns("t")
            ),
            [id],
        )
    }

    /// Gives one song a new title in the index (the file is written apart,
    /// see [`tags::write_text_tag`]).
    pub fn set_track_title(&self, path: &Path, title: &str) -> Result<(), LibraryError> {
        self.connection.execute(
            "UPDATE tracks SET title = ?2 WHERE path = ?1",
            params![path_text(path)?, title],
        )?;
        Ok(())
    }

    /// Renames an album in the index and returns the paths of its songs,
    /// whose files still need the new name.
    pub fn set_album_name(&self, key: &AlbumKey, name: &str) -> Result<Vec<PathBuf>, LibraryError> {
        let paths: Vec<PathBuf> = self
            .album_tracks(key)?
            .into_iter()
            .map(|t| t.path)
            .collect();
        self.connection.execute(
            "UPDATE tracks SET album = ?3 \
             WHERE album_artist = ?1 COLLATE NOCASE AND album = ?2 COLLATE NOCASE",
            params![key.album_artist, key.album, name],
        )?;
        Ok(paths)
    }

    /// Moves a song into an album: its album and album artist become the
    /// album's own.
    pub fn set_track_album(&self, path: &Path, key: &AlbumKey) -> Result<(), LibraryError> {
        self.connection.execute(
            "UPDATE tracks SET album = ?2, album_artist = ?3 WHERE path = ?1",
            params![path_text(path)?, key.album, key.album_artist],
        )?;
        Ok(())
    }

    /// Credits a song to `artist`. The album artist follows when the song
    /// has no album or its album artist was the old artist (the scanner's
    /// fallback); it is returned when it changed, as the file needs it too.
    pub fn set_track_artist(&self, path: &Path, artist: &str) -> Result<bool, LibraryError> {
        let path = path_text(path)?;
        let follows: bool = self.connection.query_row(
            "SELECT album = '' OR album_artist = artist COLLATE NOCASE FROM tracks WHERE path = ?1",
            params![path],
            |row| row.get(0),
        )?;
        self.connection.execute(
            "UPDATE tracks SET artist = ?2, \
             album_artist = CASE WHEN ?3 THEN ?2 ELSE album_artist END WHERE path = ?1",
            params![path, artist, follows],
        )?;
        Ok(follows)
    }

    /// Stores the file's current modification time and size, so the next
    /// scan does not read a file the app itself just wrote.
    pub fn refresh_file_stamp(&self, path: &Path) -> Result<(), LibraryError> {
        let metadata = std::fs::metadata(path).map_err(|e| LibraryError::Io(e.to_string()))?;
        let mtime = metadata
            .modified()
            .map(scanner::system_time_secs)
            .unwrap_or(0);
        let size = i64::try_from(metadata.len()).unwrap_or(i64::MAX);
        self.connection.execute(
            "UPDATE tracks SET mtime = ?2, size = ?3 WHERE path = ?1",
            params![path_text(path)?, mtime, size],
        )?;
        Ok(())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<(), LibraryError> {
        self.connection.execute(
            "UPDATE playlists SET name = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, name, unix_now_millis()],
        )?;
        Ok(())
    }

    /// Rearranges a playlist: its songs take the order of `paths` (the
    /// songs as shown, repeats included). Entries `paths` does not name,
    /// such as songs not in the library right now, keep their relative
    /// order after them, so nothing is dropped from the playlist.
    pub fn set_playlist_order(&mut self, id: i64, paths: &[PathBuf]) -> Result<(), LibraryError> {
        let transaction = self.connection.transaction()?;
        let mut rest: Vec<String> = {
            let mut statement = transaction.prepare(
                "SELECT path FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position",
            )?;
            statement
                .query_map([id], |row| row.get::<_, String>(0))?
                .collect::<Result<_, _>>()?
        };
        let mut ordered = Vec::with_capacity(rest.len());
        for text in paths.iter().filter_map(|path| path.to_str()) {
            if let Some(index) = rest.iter().position(|entry| entry == text) {
                ordered.push(rest.remove(index));
            }
        }
        ordered.append(&mut rest);
        transaction.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [id])?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO playlist_tracks (playlist_id, position, path) VALUES (?1, ?2, ?3)",
            )?;
            for (position, text) in ordered.iter().enumerate() {
                insert.execute(params![id, position as i64, text])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Deletes a playlist; its songs stay in the library.
    pub fn delete_playlist(&self, id: i64) -> Result<(), LibraryError> {
        let custom = self.custom_cover(id)?;
        self.connection
            .execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        self.remove_cover(custom);
        Ok(())
    }

    /// Remembers the file each YouTube video was saved to.
    pub fn remember_imported_videos(
        &mut self,
        videos: &[(String, PathBuf)],
    ) -> Result<(), LibraryError> {
        let transaction = self.connection.transaction()?;
        {
            let mut upsert = transaction.prepare(
                "INSERT INTO imported_videos (video_id, path) VALUES (?1, ?2) \
                 ON CONFLICT(video_id) DO UPDATE SET path = excluded.path",
            )?;
            for (id, path) in videos {
                if let Some(text) = path.to_str() {
                    upsert.execute(params![id, text])?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// YouTube video ID -> file it was saved to, for every import so far.
    pub fn imported_videos(&self) -> Result<HashMap<String, PathBuf>, LibraryError> {
        let mut statement = self
            .connection
            .prepare("SELECT video_id, path FROM imported_videos")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                PathBuf::from(row.get::<_, String>(1)?),
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Saves the whole session. With `queue_changed == false` only the
    /// small values (index, position, modes) are rewritten, which keeps
    /// frequent saves cheap even with a 10,000-song queue.
    pub fn save_session(
        &mut self,
        session: &SessionState,
        queue_changed: bool,
    ) -> Result<(), LibraryError> {
        let transaction = self.connection.transaction()?;
        if queue_changed {
            transaction.execute("DELETE FROM session_queue", [])?;
            let mut insert = transaction
                .prepare("INSERT INTO session_queue (position, path) VALUES (?1, ?2)")?;
            for (position, path) in session.queue.iter().enumerate() {
                if let Some(text) = path.to_str() {
                    insert.execute(params![position as i64, text])?;
                }
            }
        }
        let values = [
            (
                "current",
                session.current.map_or(String::new(), |c| c.to_string()),
            ),
            ("position_secs", session.position_secs.to_string()),
            ("shuffle", session.shuffle.to_string()),
            ("repeat", repeat_to_str(session.repeat).to_owned()),
        ];
        {
            let mut upsert = transaction.prepare(
                "INSERT INTO session_values (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;
            for (key, value) in values {
                upsert.execute(params![key, value])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn load_session(&self) -> Result<SessionState, LibraryError> {
        let mut statement = self
            .connection
            .prepare("SELECT path FROM session_queue ORDER BY position")?;
        let queue = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();

        let mut values = HashMap::new();
        let mut statement = self
            .connection
            .prepare("SELECT key, value FROM session_values")?;
        for row in statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (key, value) = row?;
            values.insert(key, value);
        }

        let current = values
            .get("current")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|c| *c < queue.len());
        let position_secs = values
            .get("position_secs")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|p| p.is_finite() && *p >= 0.0)
            .unwrap_or(0.0);
        Ok(SessionState {
            queue,
            current,
            position_secs,
            shuffle: values.get("shuffle").is_some_and(|v| v == "true"),
            repeat: values
                .get("repeat")
                .map_or(RepeatMode::Off, |v| repeat_from_str(v)),
        })
    }

    #[cfg(test)]
    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    fn query_tracks<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<Vec<TrackRecord>, LibraryError> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let mut names = Names::default();
        let rows = statement.query_map(params, |row| track_from_row(row, &mut names))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn query_albums(
        &self,
        order: &str,
        limit: Option<usize>,
    ) -> Result<Vec<AlbumSummary>, LibraryError> {
        let limit_clause = limit.map_or(String::new(), |l| format!(" LIMIT {l}"));
        let sql = format!(
            "SELECT album_artist, album, MAX(year), COUNT(*), COALESCE(SUM(duration_ms), 0), \
             MAX(cover), MAX(added_at) FROM tracks \
             GROUP BY album_artist COLLATE NOCASE, album COLLATE NOCASE \
             ORDER BY {order}{limit_clause}"
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        let rows = statement.query_map([], |row| {
            Ok(AlbumSummary {
                key: AlbumKey {
                    album_artist: row.get(0)?,
                    album: row.get(1)?,
                },
                year: row.get(2)?,
                track_count: row.get(3)?,
                duration_ms: row.get::<_, i64>(4)?.max(0) as u64,
                cover: row.get(5)?,
                added_at: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Names read so far, so songs of one album or artist share theirs.
#[derive(Default)]
struct Names(HashSet<Arc<str>>);

impl Names {
    fn share(&mut self, name: &str) -> Arc<str> {
        if let Some(known) = self.0.get(name) {
            return known.clone();
        }
        let name: Arc<str> = name.into();
        self.0.insert(name.clone());
        name
    }

    fn column(&mut self, row: &Row<'_>, index: usize) -> rusqlite::Result<Arc<str>> {
        Ok(self.share(row.get_ref(index)?.as_str()?))
    }
}

fn track_from_row(row: &Row<'_>, names: &mut Names) -> rusqlite::Result<TrackRecord> {
    Ok(TrackRecord {
        id: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        title: row.get(2)?,
        artist: names.column(row, 3)?,
        album: names.column(row, 4)?,
        album_artist: names.column(row, 5)?,
        track_no: row.get(6)?,
        disc_no: row.get(7)?,
        year: row.get(8)?,
        genre: names.column(row, 9)?,
        duration_ms: row.get::<_, Option<i64>>(10)?.map(|ms| ms.max(0) as u64),
        cover: (row.get_ref(11)?.as_str_or_null()?).map(|cover| names.share(cover)),
        added_at: row.get(12)?,
    })
}

/// Builds an FTS5 prefix query from free text: every word must match the
/// start of a token. Only letters and digits survive, so user input can never
/// inject FTS syntax.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Track columns qualified with a table alias (`t.id, t.path, ...`).
fn prefixed_columns(alias: &str) -> String {
    TRACK_COLUMNS
        .split(", ")
        .map(|column| format!("{alias}.{column}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Milliseconds since the Unix epoch (orders favorites added in a burst).
/// A path as stored in the index (paths that are not valid UTF-8 are never
/// indexed).
fn path_text(path: &Path) -> Result<&str, LibraryError> {
    path.to_str()
        .ok_or_else(|| LibraryError::Io(format!("not a UTF-8 path: {}", path.display())))
}

fn unix_now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn repeat_to_str(repeat: RepeatMode) -> &'static str {
    match repeat {
        RepeatMode::Off => "off",
        RepeatMode::All => "all",
        RepeatMode::One => "one",
    }
}

fn repeat_from_str(text: &str) -> RepeatMode {
    match text {
        "all" => RepeatMode::All,
        "one" => RepeatMode::One,
        _ => RepeatMode::Off,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Inserts a track row directly (bypassing the scanner).
    pub(crate) fn insert(library: &Library, title: &str, artist: &str, album: &str, track_no: u32) {
        library
            .connection()
            .execute(
                "INSERT INTO tracks (path, mtime, size, title, artist, album, album_artist, \
                 track_no, duration_ms, added_at) VALUES (?1, 0, 0, ?2, ?3, ?4, ?3, ?5, 1000, ?6)",
                params![
                    format!("C:/m/{artist}/{album}/{title}.mp3"),
                    title,
                    artist,
                    album,
                    track_no,
                    i64::from(track_no)
                ],
            )
            .expect("insert");
    }

    fn sample() -> Library {
        let library = Library::open_in_memory(PathBuf::from("covers")).expect("open");
        insert(&library, "Canción del mar", "Ana", "Olas", 2);
        insert(&library, "Brisa", "Ana", "Olas", 1);
        insert(&library, "Night Drive", "Beto", "City", 1);
        insert(&library, "Morning", "beto", "CITY", 2);
        library
    }

    #[test]
    fn groups_albums_case_insensitively() {
        let library = sample();
        let albums = library.albums().expect("albums");
        assert_eq!(albums.len(), 2);
        assert!(albums[0].key.album.eq_ignore_ascii_case("city"));
        assert_eq!(albums[0].track_count, 2);
        assert_eq!(albums[1].duration_ms, 2000);
    }

    #[test]
    fn album_tracks_follow_track_numbers() {
        let library = sample();
        let key = AlbumKey {
            album_artist: "Ana".into(),
            album: "olas".into(),
        };
        let titles: Vec<String> = library
            .album_tracks(&key)
            .expect("tracks")
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["Brisa", "Canción del mar"]);
    }

    #[test]
    fn artists_are_merged_ignoring_case() {
        let artists = sample().artists().expect("artists");
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[1].track_count, 2);
        assert_eq!(artists[1].album_count, 1);
    }

    #[test]
    fn songs_move_into_an_album_with_its_artist() {
        let library = sample();
        insert(&library, "Loose", "Juanin", "", 1);
        let city = AlbumKey {
            album_artist: "Beto".into(),
            album: "City".into(),
        };
        let path = Path::new("C:/m/Juanin//Loose.mp3");
        library.set_track_album(path, &city).expect("move");
        assert_eq!(library.album_tracks(&city).expect("tracks").len(), 3);
    }

    #[test]
    fn album_artist_follows_a_new_artist_only_when_it_was_the_fallback() {
        let library = sample();
        insert(&library, "Loose", "Juanin", "", 1);
        // No album: the album artist follows.
        let loose = Path::new("C:/m/Juanin//Loose.mp3");
        assert!(library.set_track_artist(loose, "Marina").expect("set"));
        // Album artist was the artist (scanner fallback): it follows too.
        let brisa = Path::new("C:/m/Ana/Olas/Brisa.mp3");
        assert!(library.set_track_artist(brisa, "Ana & Beto").expect("set"));
        // A real album artist stays.
        library
            .connection()
            .execute(
                "UPDATE tracks SET album_artist = 'Various' WHERE title = 'Morning'",
                [],
            )
            .expect("update");
        let morning = Path::new("C:/m/beto/CITY/Morning.mp3");
        assert!(!library.set_track_artist(morning, "Carla").expect("set"));
        let artists: Vec<String> = library
            .artists()
            .expect("artists")
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert!(artists.contains(&"Marina".to_owned()));
        assert!(artists.contains(&"Carla".to_owned()));
    }

    #[test]
    fn search_ignores_accents_case_and_matches_prefixes() {
        let library = sample();
        let hits = library.search("cancion", 10).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Canción del mar");
        assert_eq!(library.search("BET", 10).expect("search").len(), 2);
        assert_eq!(
            library.search("ana olas brisa", 10).expect("search").len(),
            1
        );
        assert!(library.search("  \"*) OR ", 10).expect("search").is_empty());
    }

    #[test]
    fn fts_query_strips_syntax() {
        assert_eq!(fts_query("a-b c"), Some("\"a\"* \"b\"* \"c\"*".into()));
        assert_eq!(fts_query("\"*()"), None);
    }

    #[test]
    fn session_round_trips() {
        let mut library = sample();
        let session = SessionState {
            queue: vec![PathBuf::from("C:/a.mp3"), PathBuf::from("C:/b.flac")],
            current: Some(1),
            position_secs: 42.5,
            shuffle: true,
            repeat: RepeatMode::One,
        };
        library.save_session(&session, true).expect("save");
        assert_eq!(library.load_session().expect("load"), session);

        // Values-only save keeps the stored queue.
        let moved = SessionState {
            position_secs: 7.0,
            ..session.clone()
        };
        library.save_session(&moved, false).expect("save values");
        assert_eq!(library.load_session().expect("load"), moved);
    }

    #[test]
    fn favorites_toggle_and_list_newest_first() {
        let library = sample();
        let tracks = library.tracks().expect("tracks");
        let (first, second) = (&tracks[0].path, &tracks[1].path);
        assert!(!library.is_favorite(first).expect("query"));

        library.set_favorite(first, true).expect("add");
        std::thread::sleep(std::time::Duration::from_millis(2));
        library.set_favorite(second, true).expect("add");
        library
            .set_favorite(second, true)
            .expect("add twice is fine");
        assert!(library.is_favorite(first).expect("query"));

        let favorites = library.favorite_tracks().expect("favorites");
        assert_eq!(favorites.len(), 2);
        assert_eq!(&favorites[0].path, second);

        library.set_favorite(first, false).expect("remove");
        assert_eq!(library.favorite_tracks().expect("favorites").len(), 1);
    }

    #[test]
    fn user_playlists_are_created_empty_and_filled_at_the_end() {
        let library = sample();
        let tracks = library.tracks().expect("tracks");
        let first = library.create_playlist("Mine").expect("create");
        let second = library.create_playlist("Also mine").expect("create");
        assert_ne!(first, second, "user playlists have no source to clash on");
        assert_eq!(library.playlists().expect("playlists").len(), 2);

        library
            .add_to_playlist(first, &tracks[1].path)
            .expect("add");
        library
            .add_to_playlist(first, &tracks[0].path)
            .expect("add");
        library
            .add_to_playlist(first, &tracks[1].path)
            .expect("add again");
        let paths: Vec<PathBuf> = library
            .playlist_tracks(first)
            .expect("tracks")
            .into_iter()
            .map(|t| t.path)
            .collect();
        assert_eq!(
            paths,
            [
                tracks[1].path.clone(),
                tracks[0].path.clone(),
                tracks[1].path.clone()
            ]
        );
        let summary = library
            .playlists()
            .expect("playlists")
            .into_iter()
            .find(|p| p.id == first)
            .expect("summary");
        assert_eq!(summary.track_count, 3);
    }

    #[test]
    fn playlist_order_is_rearranged_without_losing_songs() {
        let mut library = sample();
        let tracks = library.tracks().expect("tracks");
        let (a, b, c) = (
            tracks[0].path.clone(),
            tracks[1].path.clone(),
            tracks[2].path.clone(),
        );
        let missing = PathBuf::from("C:/m/not-indexed.opus");
        let id = library
            .save_imported_playlist(
                "PL1",
                "Mix",
                &[a.clone(), missing.clone(), b.clone(), c.clone(), a.clone()],
            )
            .expect("save");

        // Shown order: the indexed songs only; the missing one stays behind.
        library
            .set_playlist_order(id, &[c.clone(), a.clone(), b.clone(), a.clone()])
            .expect("reorder");
        let shown: Vec<PathBuf> = library
            .playlist_tracks(id)
            .expect("tracks")
            .into_iter()
            .map(|t| t.path)
            .collect();
        assert_eq!(shown, [c, a.clone(), b, a]);
        let stored: i64 = library
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1",
                [id],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(stored, 5);
        let last: String = library
            .connection()
            .query_row(
                "SELECT path FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position DESC LIMIT 1",
                [id],
                |row| row.get(0),
            )
            .expect("last");
        assert_eq!(PathBuf::from(last), missing);
    }

    #[test]
    fn imported_playlists_keep_order_repeats_and_update_in_place() {
        let mut library = sample();
        let tracks = library.tracks().expect("tracks");
        let (a, b) = (tracks[0].path.clone(), tracks[1].path.clone());
        let missing = PathBuf::from("C:/m/not-indexed.opus");

        let id = library
            .save_imported_playlist("PL1", "Mix", &[b.clone(), a.clone(), missing, b.clone()])
            .expect("save");
        let paths: Vec<PathBuf> = library
            .playlist_tracks(id)
            .expect("tracks")
            .into_iter()
            .map(|t| t.path)
            .collect();
        assert_eq!(paths, [b.clone(), a.clone(), b.clone()]);
        let summary = &library.playlists().expect("playlists")[0];
        assert_eq!((summary.name.as_str(), summary.track_count), ("Mix", 3));
        assert_eq!(summary.duration_ms, 3000);

        // Importing the same playlist again replaces its songs and keeps
        // the name the user gave it.
        library.rename_playlist(id, "My mix").expect("rename");
        let again = library
            .save_imported_playlist("PL1", "Mix 2", std::slice::from_ref(&a))
            .expect("save again");
        assert_eq!(again, id);
        let playlists = library.playlists().expect("playlists");
        assert_eq!(playlists.len(), 1);
        assert_eq!(
            (playlists[0].name.as_str(), playlists[0].track_count),
            ("My mix", 1)
        );
        assert_eq!(
            library.playlist_source(id).expect("source").as_deref(),
            Some("PL1")
        );

        library.delete_playlist(id).expect("delete");
        assert!(library.playlists().expect("playlists").is_empty());
        assert!(library.playlist_tracks(id).expect("tracks").is_empty());
        assert_eq!(library.track_count().expect("count"), 4);
    }

    #[test]
    fn playlist_custom_cover_replaces_and_resets() {
        let covers = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("playlist-cover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&covers);
        let mut library = Library::open_in_memory(covers.clone()).expect("open");
        insert(&library, "Brisa", "Ana", "Olas", 1);
        let path = library.tracks().expect("tracks")[0].path.clone();
        let id = library
            .save_imported_playlist("PL1", "Mix", &[path])
            .expect("save");

        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(40, 30))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode");

        library.set_playlist_cover(id, &png).expect("set");
        let first = library.playlists().expect("playlists")[0].clone();
        assert!(first.custom_cover);
        let first_name = first.cover.expect("cover");
        assert!(covers.join(&first_name).is_file());

        // A second pick replaces the file.
        std::thread::sleep(std::time::Duration::from_millis(2));
        library.set_playlist_cover(id, &png).expect("set again");
        let second = library.playlists().expect("playlists")[0].clone();
        let second_name = second.cover.expect("cover");
        assert_ne!(first_name, second_name);
        assert!(!covers.join(&first_name).exists());

        // Bad data is rejected and keeps the current cover.
        assert!(library.set_playlist_cover(id, b"not an image").is_err());
        assert_eq!(
            library.playlists().expect("playlists")[0].cover.as_deref(),
            Some(second_name.as_str())
        );

        library.clear_playlist_cover(id).expect("clear");
        let cleared = library.playlists().expect("playlists")[0].clone();
        assert!(!cleared.custom_cover);
        assert_eq!(cleared.cover, None);
        assert!(!covers.join(&second_name).exists());

        library.set_playlist_cover(id, &png).expect("set");
        let name = library.playlists().expect("playlists")[0]
            .cover
            .clone()
            .expect("cover");
        library.delete_playlist(id).expect("delete");
        assert!(!covers.join(name).exists());
        let _ = std::fs::remove_dir_all(&covers);
    }

    #[test]
    fn session_values_round_trip() {
        let library = sample();
        assert_eq!(library.session_value("last").expect("read"), None);
        library
            .set_session_value("last", "playlist:3")
            .expect("set");
        library
            .set_session_value("last", "playlist:4")
            .expect("set");
        assert_eq!(
            library.session_value("last").expect("read").as_deref(),
            Some("playlist:4")
        );
    }

    #[test]
    fn song_order_round_trip() {
        let mut library = sample();
        assert!(library.song_order().expect("read").is_empty());
        let order = [
            PathBuf::from("C:/m/b.mp3"),
            PathBuf::from("C:/m/a.mp3"),
            PathBuf::from("C:/m/b.mp3"),
            PathBuf::from("C:/m/c.mp3"),
        ];
        library.set_song_order(&order).expect("save");
        assert_eq!(
            library.song_order().expect("read"),
            [
                PathBuf::from("C:/m/b.mp3"),
                PathBuf::from("C:/m/a.mp3"),
                PathBuf::from("C:/m/c.mp3"),
            ]
        );
        library.set_song_order(&order[1..2]).expect("replace");
        assert_eq!(
            library.song_order().expect("read"),
            [PathBuf::from("C:/m/a.mp3")]
        );
    }

    #[test]
    fn imported_videos_round_trip() {
        let mut library = sample();
        library
            .remember_imported_videos(&[
                ("abc".into(), PathBuf::from("C:/m/a.opus")),
                ("def".into(), PathBuf::from("C:/m/d.opus")),
            ])
            .expect("remember");
        library
            .remember_imported_videos(&[("abc".into(), PathBuf::from("C:/m/a2.opus"))])
            .expect("update");
        let videos = library.imported_videos().expect("videos");
        assert_eq!(videos.len(), 2);
        assert_eq!(videos["abc"], PathBuf::from("C:/m/a2.opus"));
    }

    #[test]
    fn empty_session_has_defaults() {
        let library = sample();
        assert_eq!(
            library.load_session().expect("load"),
            SessionState::default()
        );
    }

    #[test]
    fn track_info_carries_metadata() {
        let library = sample();
        let record = &library.tracks().expect("tracks")[0];
        let info = library.track_info(record);
        assert_eq!(info.title, record.title);
        assert_eq!(info.artist.as_deref(), Some(&*record.artist));
        assert_eq!(info.duration_secs, Some(1.0));
    }
}
