//! SQLite connection setup and schema migrations.
//!
//! The schema version lives in `PRAGMA user_version`; each migration step
//! runs in its own transaction, so a crash mid-upgrade leaves the database at
//! the previous version.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use super::LibraryError;

/// How long a connection waits for a lock held by another connection.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Ordered schema migrations; index + 1 is the resulting version.
const MIGRATIONS: &[&str] = &[
    // v1: tracks, full-text index, session state.
    r#"
    CREATE TABLE tracks (
        id           INTEGER PRIMARY KEY,
        path         TEXT    NOT NULL UNIQUE,
        mtime        INTEGER NOT NULL,
        size         INTEGER NOT NULL,
        title        TEXT    NOT NULL,
        artist       TEXT    NOT NULL DEFAULT '',
        album        TEXT    NOT NULL DEFAULT '',
        -- Album artist, falling back to the track artist when untagged.
        album_artist TEXT    NOT NULL DEFAULT '',
        track_no     INTEGER,
        disc_no      INTEGER,
        year         INTEGER,
        genre        TEXT    NOT NULL DEFAULT '',
        duration_ms  INTEGER,
        -- File name of the cover thumbnail in the cache, if any.
        cover        TEXT,
        added_at     INTEGER NOT NULL
    );
    CREATE INDEX tracks_album  ON tracks (album_artist COLLATE NOCASE, album COLLATE NOCASE);
    CREATE INDEX tracks_artist ON tracks (artist COLLATE NOCASE);
    CREATE INDEX tracks_title  ON tracks (title COLLATE NOCASE);
    CREATE INDEX tracks_added  ON tracks (added_at);

    CREATE VIRTUAL TABLE tracks_fts USING fts5(
        title, artist, album, album_artist,
        content = 'tracks', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER tracks_ai AFTER INSERT ON tracks BEGIN
        INSERT INTO tracks_fts (rowid, title, artist, album, album_artist)
        VALUES (new.id, new.title, new.artist, new.album, new.album_artist);
    END;
    CREATE TRIGGER tracks_ad AFTER DELETE ON tracks BEGIN
        INSERT INTO tracks_fts (tracks_fts, rowid, title, artist, album, album_artist)
        VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist);
    END;
    CREATE TRIGGER tracks_au AFTER UPDATE OF title, artist, album, album_artist ON tracks BEGIN
        INSERT INTO tracks_fts (tracks_fts, rowid, title, artist, album, album_artist)
        VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist);
        INSERT INTO tracks_fts (rowid, title, artist, album, album_artist)
        VALUES (new.id, new.title, new.artist, new.album, new.album_artist);
    END;

    CREATE TABLE session_values (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE session_queue (
        position INTEGER PRIMARY KEY,
        path     TEXT NOT NULL
    );
    "#,
    // v2: favorite tracks (by path, so they survive re-indexing).
    r#"
    CREATE TABLE favorites (
        path     TEXT PRIMARY KEY,
        added_at INTEGER NOT NULL
    );
    "#,
    // v3: playlists (songs by path, in order; a path may repeat) and the
    // file each imported YouTube video was saved to.
    r#"
    CREATE TABLE playlists (
        id         INTEGER PRIMARY KEY,
        name       TEXT    NOT NULL,
        -- YouTube playlist ID (or link) an imported playlist came from.
        source     TEXT    UNIQUE,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE playlist_tracks (
        playlist_id INTEGER NOT NULL REFERENCES playlists (id) ON DELETE CASCADE,
        position    INTEGER NOT NULL,
        path        TEXT    NOT NULL,
        PRIMARY KEY (playlist_id, position)
    );
    CREATE TABLE imported_videos (
        video_id TEXT PRIMARY KEY,
        path     TEXT NOT NULL
    );
    "#,
    // v4: cover picked by the user for a playlist (file name in the cover
    // cache). The music files are never touched.
    r#"
    ALTER TABLE playlists ADD COLUMN custom_cover TEXT;
    "#,
    // v5: the user's own order of the Songs view (by path, so it survives
    // re-indexing). Songs missing here go after the ordered ones.
    r#"
    CREATE TABLE song_order (
        position INTEGER PRIMARY KEY,
        path     TEXT    NOT NULL UNIQUE
    );
    "#,
    // v6: covers are cached per embedded picture instead of per album. Every
    // file is read again once, on the next scan, to pick up its own cover.
    r#"
    UPDATE tracks SET mtime = -1;
    "#,
];

/// Opens (creating if needed) and migrates the library database.
pub fn open(path: &Path) -> Result<Connection, LibraryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| LibraryError::Io(e.to_string()))?;
    }
    let mut connection = Connection::open(path)?;
    configure(&connection)?;
    migrate(&mut connection)?;
    Ok(connection)
}

/// In-memory database with the full schema (tests).
pub fn open_in_memory() -> Result<Connection, LibraryError> {
    let mut connection = Connection::open_in_memory()?;
    configure(&connection)?;
    migrate(&mut connection)?;
    Ok(connection)
}

fn configure(connection: &Connection) -> Result<(), LibraryError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // WAL lets the UI read while the scanner writes.
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<(), LibraryError> {
    let current: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let current = usize::try_from(current).unwrap_or(0);
    if current > MIGRATIONS.len() {
        return Err(LibraryError::Schema(format!(
            "database version {current} is newer than this app supports ({})",
            MIGRATIONS.len()
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(None, "user_version", (index + 1) as i64)?;
        transaction.commit()?;
        log::info!("library database migrated to version {}", index + 1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("library.db");
        drop(open(&path).expect("first open"));
        let connection = open(&path).expect("second open");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, MIGRATIONS.len() as i64);
    }

    #[test]
    fn newer_database_is_rejected() {
        let connection = open_in_memory().expect("open");
        connection
            .pragma_update(None, "user_version", MIGRATIONS.len() as i64 + 1)
            .expect("bump");
        let mut connection = connection;
        assert!(matches!(
            migrate(&mut connection),
            Err(LibraryError::Schema(_))
        ));
    }
}
