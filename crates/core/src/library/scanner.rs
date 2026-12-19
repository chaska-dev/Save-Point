//! Incremental library scan.
//!
//! 1. Walk the music folders and stat every supported file.
//! 2. Compare with the index (path, mtime, size): only new or changed files
//!    are read; files that disappeared are removed.
//! 3. Read tags on a few worker threads; the calling thread writes results
//!    in batched transactions and reports progress.
//!
//! Folders that are currently unavailable (e.g. an unplugged drive) keep
//! their tracks; only folders removed from the settings drop theirs.
//! A file that fails to parse is still indexed under its file name, so a
//! damaged tag never hides a playable song.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use super::covers::{cover_file_name, find_folder_image, picture_cover_name, write_thumbnail};
use super::tags::{TrackTags, clear_album_tags, read_tags};
use super::{LibraryError, db};
use crate::model::{file_title, is_supported_audio};

/// Rows written per transaction.
const BATCH_SIZE: usize = 500;

/// Minimum interval between progress callbacks.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Upper bound of tag-reading threads (disk-bound work).
const MAX_WORKERS: usize = 4;

/// Maximum folder depth followed while walking.
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanPhase {
    /// Walking folders; `total` is not known yet.
    Discovering,
    /// Reading tags of new or changed files.
    Reading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    pub phase: ScanPhase,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanReport {
    /// Supported files found on disk.
    pub found: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    /// Files whose tags could not be read (indexed by file name).
    pub unreadable: usize,
    pub cancelled: bool,
}

/// A file seen on disk.
struct DiskFile {
    path: PathBuf,
    path_text: String,
    mtime: i64,
    size: i64,
}

/// Result of reading one file on a worker thread.
struct ReadResult {
    index: usize,
    tags: Option<TrackTags>,
    cover: Option<String>,
}

/// Scans `folders` into the database at `db_path`.
pub fn scan(
    db_path: &Path,
    covers_dir: &Path,
    folders: &[PathBuf],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ScanProgress),
) -> Result<ScanReport, LibraryError> {
    let mut connection = db::open(db_path)?;
    scan_with_connection(&mut connection, covers_dir, folders, cancel, progress)
}

pub(crate) fn scan_with_connection(
    connection: &mut Connection,
    covers_dir: &Path,
    folders: &[PathBuf],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ScanProgress),
) -> Result<ScanReport, LibraryError> {
    let mut report = ScanReport::default();
    progress(ScanProgress {
        phase: ScanPhase::Discovering,
        done: 0,
        total: 0,
    });
    if let Err(e) = clear_playlist_albums(connection) {
        log::warn!("cannot clear playlist albums: {e}");
    }

    // 1. Discover.
    let available_roots: Vec<&PathBuf> = folders.iter().filter(|f| f.is_dir()).collect();
    for missing in folders.iter().filter(|f| !f.is_dir()) {
        log::warn!("music folder unavailable: {}", missing.display());
    }
    let mut disk = Vec::new();
    for root in &available_roots {
        walk(root, 0, &mut disk, cancel);
    }
    if cancel.load(Ordering::Relaxed) {
        report.cancelled = true;
        return Ok(report);
    }
    report.found = disk.len();

    // 2. Diff against the index.
    let known = known_files(connection)?;
    let seen: HashSet<&str> = disk.iter().map(|f| f.path_text.as_str()).collect();
    let to_read: Vec<usize> = disk
        .iter()
        .enumerate()
        .filter(|(_, f)| known.get(&f.path_text) != Some(&(f.mtime, f.size)))
        .map(|(index, _)| index)
        .collect();
    let to_remove: Vec<&String> = known
        .keys()
        .filter(|path| !seen.contains(path.as_str()))
        .filter(|path| {
            let path = Path::new(path.as_str());
            let under_available = available_roots.iter().any(|root| path.starts_with(root));
            let under_any = folders.iter().any(|root| path.starts_with(root));
            under_available || !under_any
        })
        .collect();

    // 3. Read and write.
    let total = to_read.len();
    progress(ScanProgress {
        phase: ScanPhase::Reading,
        done: 0,
        total,
    });
    let now = unix_now();
    let next = AtomicUsize::new(0);
    let covers_done: Mutex<HashMap<String, bool>> = Mutex::new(HashMap::new());
    let folder_images: Mutex<HashMap<PathBuf, Option<PathBuf>>> = Mutex::new(HashMap::new());
    let decode_lock = Mutex::new(());
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_WORKERS);

    let mut write_error = None;
    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel::<ReadResult>();
        for _ in 0..workers {
            let sender = sender.clone();
            let (disk, to_read, next) = (&disk, &to_read, &next);
            let (covers_done, folder_images, decode_lock) =
                (&covers_done, &folder_images, &decode_lock);
            scope.spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let slot = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&index) = to_read.get(slot) else {
                        break;
                    };
                    let file = &disk[index];
                    let result =
                        read_one(file, covers_dir, covers_done, folder_images, decode_lock);
                    if sender
                        .send(ReadResult {
                            index,
                            tags: result.0,
                            cover: result.1,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(sender);

        let mut done = 0;
        let mut batch = Vec::with_capacity(BATCH_SIZE);
        let mut last_progress = Instant::now();
        for result in receiver {
            done += 1;
            batch.push(result);
            if batch.len() >= BATCH_SIZE
                && write_error.is_none()
                && let Err(e) = write_batch(connection, &disk, &known, &mut batch, now, &mut report)
            {
                write_error = Some(e);
                cancel.store(true, Ordering::Relaxed);
            }
            if last_progress.elapsed() >= PROGRESS_INTERVAL {
                last_progress = Instant::now();
                progress(ScanProgress {
                    phase: ScanPhase::Reading,
                    done,
                    total,
                });
            }
        }
        if write_error.is_none()
            && let Err(e) = write_batch(connection, &disk, &known, &mut batch, now, &mut report)
        {
            write_error = Some(e);
        }
        progress(ScanProgress {
            phase: ScanPhase::Reading,
            done,
            total,
        });
    });
    if let Some(error) = write_error {
        return Err(error);
    }
    if cancel.load(Ordering::Relaxed) {
        report.cancelled = true;
        return Ok(report);
    }

    // 4. Remove vanished files and share covers within albums.
    let transaction = connection.transaction()?;
    {
        let mut delete = transaction.prepare("DELETE FROM tracks WHERE path = ?1")?;
        for path in &to_remove {
            report.removed += delete.execute([path.as_str()])?;
        }
    }
    share_album_covers(&transaction)?;
    transaction.commit()?;
    Ok(report)
}

/// Marks [`clear_playlist_albums`] as done in `session_values`.
const PLAYLIST_ALBUMS_CLEARED: &str = "playlist_albums_cleared";

/// Removes the album tag older imports gave songs without an album of their
/// own: the playlist's name, with the playlist position as track number.
/// Those songs all looked like one album and shared one cover. Runs once.
///
/// Only imported files qualify (recorded as imported, or named the way the
/// importer names files, for imports older than that record), and only
/// while the album still matches the folder the playlist was saved in and
/// a track number is set, so a real album (YouTube Music gives no track
/// number) or one the user renamed is left alone. Changed files are read
/// again by the scan that follows.
fn clear_playlist_albums(connection: &Connection) -> Result<usize, LibraryError> {
    let done: Option<String> = connection
        .query_row(
            "SELECT value FROM session_values WHERE key = ?1",
            [PLAYLIST_ALBUMS_CLEARED],
            |row| row.get(0),
        )
        .optional()?;
    if done.is_some() {
        return Ok(0);
    }
    let candidates: Vec<(String, String)> = connection
        .prepare(
            "SELECT t.path, t.album, \
                    EXISTS (SELECT 1 FROM imported_videos AS v WHERE v.path = t.path) \
             FROM tracks AS t \
             WHERE t.album <> '' AND t.track_no IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .filter_map(|row: rusqlite::Result<(String, String, bool)>| match row {
            Ok((path, album, recorded)) => {
                (recorded || has_video_id_suffix(Path::new(&path))).then_some(Ok((path, album)))
            }
            Err(e) => Some(Err(e)),
        })
        .collect::<Result<_, _>>()?;
    let mut cleared = 0;
    for (path, album) in candidates {
        let path = Path::new(&path);
        if !album_is_playlist_folder(path, &album) {
            continue;
        }
        match clear_album_tags(path) {
            Ok(()) => cleared += 1,
            Err(e) => log::warn!("cannot clear album of {}: {e}", path.display()),
        }
    }
    connection.execute(
        "INSERT OR REPLACE INTO session_values (key, value) VALUES (?1, '1')",
        [PLAYLIST_ALBUMS_CLEARED],
    )?;
    if cleared > 0 {
        log::info!("cleared the playlist album of {cleared} imported songs");
    }
    Ok(cleared)
}

/// File named the way the importer saves songs: `Title [<video id>].ext`,
/// where a YouTube video ID is 11 letters, digits, `-` or `_`.
fn has_video_id_suffix(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(inner) = stem.strip_suffix(']') else {
        return false;
    };
    let Some((_, id)) = inner.rsplit_once(" [") else {
        return false;
    };
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The file sits in the folder an import named after `album`.
fn album_is_playlist_folder(path: &Path, album: &str) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|folder| folder.eq_ignore_ascii_case(&crate::importer::folder_name(album)))
}

/// Gives tracks without a cover the cover of another track of the same
/// album (embedded art is often present on only one track).
fn share_album_covers(connection: &Connection) -> Result<(), LibraryError> {
    connection.execute(
        "UPDATE tracks SET cover = (\
             SELECT MAX(other.cover) FROM tracks AS other \
             WHERE other.album_artist = tracks.album_artist COLLATE NOCASE \
               AND other.album = tracks.album COLLATE NOCASE) \
         WHERE cover IS NULL",
        [],
    )?;
    Ok(())
}

/// Reads tags and resolves the album cover for one file.
fn read_one(
    file: &DiskFile,
    covers_dir: &Path,
    covers_done: &Mutex<HashMap<String, bool>>,
    folder_images: &Mutex<HashMap<PathBuf, Option<PathBuf>>>,
    decode_lock: &Mutex<()>,
) -> (Option<TrackTags>, Option<String>) {
    let tags = catch_unwind(AssertUnwindSafe(|| read_tags(&file.path, true)))
        .unwrap_or_else(|_| Err(LibraryError::Tags("tag reader panicked".into())));
    let mut tags = match tags {
        Ok(tags) => tags,
        Err(e) => {
            log::debug!("tags unreadable for {}: {e}", file.path.display());
            return (None, None);
        }
    };

    // An embedded picture is cached under its own bytes, so songs that
    // share an album tag but carry different art (a playlist imported as
    // one "album") each keep theirs, while an album whose tracks embed the
    // same image still stores it once. Without a picture, the album's
    // folder image is used.
    let picture = tags.picture.take();
    let name = match picture.as_deref() {
        Some(data) => picture_cover_name(data),
        None => {
            let (album_artist, album) = album_identity(&tags);
            cover_file_name(&album_artist, &album)
        }
    };

    // Once a cover file exists, later tracks reuse it. A track without
    // artwork does not block a later track that has some; tracks left
    // without a cover get one from their album at the end of the scan
    // (`share_album_covers`).
    let dest = covers_dir.join(&name);
    let known = lock(covers_done).get(&name).copied();
    let has_cover = match known {
        Some(true) => true,
        _ => {
            let created = (known.is_none() && dest.is_file())
                || picture
                    .as_deref()
                    .is_some_and(|data| make_thumbnail(data, &dest, decode_lock))
                || (known.is_none()
                    && folder_cover(&file.path, folder_images)
                        .and_then(|image| std::fs::read(image).ok())
                        .is_some_and(|data| make_thumbnail(&data, &dest, decode_lock)));
            let mut done = lock(covers_done);
            let entry = done.entry(name.clone()).or_insert(false);
            *entry |= created;
            created
        }
    };
    (Some(tags), has_cover.then_some(name))
}

fn make_thumbnail(data: &[u8], dest: &Path, decode_lock: &Mutex<()>) -> bool {
    // One decode at a time keeps peak memory low with huge embedded images.
    let _guard = lock(decode_lock);
    match catch_unwind(AssertUnwindSafe(|| write_thumbnail(data, dest))) {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            log::debug!("cover skipped: {e}");
            false
        }
        Err(_) => {
            log::warn!("cover decoder panicked");
            false
        }
    }
}

fn folder_cover(track: &Path, cache: &Mutex<HashMap<PathBuf, Option<PathBuf>>>) -> Option<PathBuf> {
    let dir = track.parent()?.to_path_buf();
    if let Some(found) = lock(cache).get(&dir) {
        return found.clone();
    }
    let found = find_folder_image(&dir);
    lock(cache).insert(dir, found.clone());
    found
}

/// (album artist, album) as stored: album artist falls back to the artist.
fn album_identity(tags: &TrackTags) -> (String, String) {
    let album_artist = tags
        .album_artist
        .clone()
        .or_else(|| tags.artist.clone())
        .unwrap_or_default();
    (album_artist, tags.album.clone().unwrap_or_default())
}

fn write_batch(
    connection: &mut Connection,
    disk: &[DiskFile],
    known: &HashMap<String, (i64, i64)>,
    batch: &mut Vec<ReadResult>,
    now: i64,
    report: &mut ScanReport,
) -> Result<(), LibraryError> {
    if batch.is_empty() {
        return Ok(());
    }
    let transaction = connection.transaction()?;
    {
        let mut upsert = transaction.prepare_cached(
            "INSERT INTO tracks (path, mtime, size, title, artist, album, album_artist, \
             track_no, disc_no, year, genre, duration_ms, cover, added_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) \
             ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size, \
             title = excluded.title, artist = excluded.artist, album = excluded.album, \
             album_artist = excluded.album_artist, track_no = excluded.track_no, \
             disc_no = excluded.disc_no, year = excluded.year, genre = excluded.genre, \
             duration_ms = excluded.duration_ms, cover = excluded.cover",
        )?;
        for result in batch.drain(..) {
            let file = &disk[result.index];
            let tags = result.tags.unwrap_or_else(|| {
                report.unreadable += 1;
                TrackTags::default()
            });
            let (album_artist, album) = album_identity(&tags);
            let title = tags.title.clone().unwrap_or_else(|| file_title(&file.path));
            upsert.execute(params![
                file.path_text,
                file.mtime,
                file.size,
                title,
                tags.artist.clone().unwrap_or_default(),
                album,
                album_artist,
                tags.track_no,
                tags.disc_no,
                tags.year,
                tags.genre.clone().unwrap_or_default(),
                tags.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
                result.cover,
                now,
            ])?;
            if known.contains_key(&file.path_text) {
                report.updated += 1;
            } else {
                report.added += 1;
            }
        }
    }
    transaction.commit()?;
    Ok(())
}

fn known_files(connection: &Connection) -> Result<HashMap<String, (i64, i64)>, LibraryError> {
    let mut statement = connection.prepare("SELECT path, mtime, size FROM tracks")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<DiskFile>, cancel: &AtomicBool) {
    if depth > MAX_DEPTH || cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        log::debug!("cannot read folder {}", dir.display());
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk(&path, depth + 1, out, cancel);
        } else if file_type.is_file() && is_supported_audio(&path) {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let Some(path_text) = path.to_str().map(str::to_owned) else {
                log::warn!("skipping non-UTF-8 path {}", path.display());
                continue;
            };
            out.push(DiskFile {
                path,
                path_text,
                mtime: metadata.modified().map_or(0, system_time_secs),
                size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            });
        }
    }
}

pub(crate) fn system_time_secs(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn unix_now() -> i64 {
    system_time_secs(SystemTime::now())
}

/// Locks a mutex, recovering from poisoning (a panicking worker must not
/// stop the scan).
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::tests::write_test_wav;
    use crate::library::Library;

    struct Fixture {
        root: PathBuf,
        music: PathBuf,
        covers: PathBuf,
        db: PathBuf,
    }

    fn fixture(name: &str) -> Fixture {
        let root = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let music = root.join("music");
        std::fs::create_dir_all(music.join("Album A")).expect("dirs");
        Fixture {
            covers: root.join("covers"),
            db: root.join("library.db"),
            music,
            root,
        }
    }

    fn add_wav(fixture: &Fixture, relative: &str) -> PathBuf {
        // Unique per fixture: tests run in parallel.
        let tag = fixture
            .root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("x");
        let name = format!("src-{tag}-{}.wav", relative.replace(['/', ' '], "_"));
        let source = write_test_wav(&name, 8_000, 1, 0.2);
        let dest = fixture.music.join(relative);
        std::fs::create_dir_all(dest.parent().expect("parent")).expect("dir");
        std::fs::copy(source, &dest).expect("copy");
        dest
    }

    #[test]
    fn playlist_albums_match_their_import_folder() {
        let song = Path::new("C:/Music/Imports/Stremeando 2026/Song [id].opus");
        assert!(album_is_playlist_folder(song, "Stremeando 2026"));
        assert!(album_is_playlist_folder(song, "stremeando  2026"));
        assert!(!album_is_playlist_folder(song, "Marine Ch."));
        let odd = Path::new("C:/Music/Imports/Rap Hits/Song [id].opus");
        assert!(album_is_playlist_folder(odd, "Rap: Hits"));
    }

    #[test]
    fn imported_file_names_are_recognized() {
        assert!(has_video_id_suffix(Path::new(
            "D/Joji - COME THRU (Official Audio) [7QrEkeXZJLg].opus"
        )));
        assert!(has_video_id_suffix(Path::new("D/Song [-1mgA2wKQF8].m4a")));
        assert!(!has_video_id_suffix(Path::new("D/Song [Live].mp3")));
        assert!(!has_video_id_suffix(Path::new("D/01 Song.flac")));
        assert!(!has_video_id_suffix(Path::new("D/Song [7QrEkeXZJL!].opus")));
    }

    fn run(fixture: &Fixture, folders: &[PathBuf]) -> ScanReport {
        let cancel = AtomicBool::new(false);
        let mut updates = Vec::new();
        let report = scan(&fixture.db, &fixture.covers, folders, &cancel, &mut |p| {
            updates.push(p)
        })
        .expect("scan");
        assert!(!updates.is_empty());
        report
    }

    #[test]
    fn renamed_song_and_album_reach_the_file_and_survive_a_scan() {
        use crate::library::tags::{TextField, read_tags, write_text_tag};
        let fx = fixture("rename");
        add_wav(&fx, "Album A/01 One.wav");
        run(&fx, std::slice::from_ref(&fx.music));
        // The path as indexed (the scanner's own separators).
        let path = Library::open(&fx.db, fx.covers.clone())
            .expect("open")
            .tracks()
            .expect("tracks")[0]
            .path
            .clone();

        write_text_tag(&path, TextField::Title, "Uno").expect("title");
        write_text_tag(&path, TextField::Album, "Álbum nuevo").expect("album");
        let tags = read_tags(&path, false).expect("read");
        assert_eq!(tags.title.as_deref(), Some("Uno"));
        assert_eq!(tags.album.as_deref(), Some("Álbum nuevo"));
        assert!(tags.duration_ms.is_some(), "audio must survive the rewrite");

        let library = Library::open(&fx.db, fx.covers.clone()).expect("open");
        library.set_track_title(&path, "Uno").expect("index title");
        library.refresh_file_stamp(&path).expect("stamp");
        drop(library);
        let report = run(&fx, std::slice::from_ref(&fx.music));
        assert_eq!(report.updated, 0, "the app's own write is not rescanned");
        let library = Library::open(&fx.db, fx.covers.clone()).expect("open");
        assert_eq!(library.tracks().expect("tracks")[0].title, "Uno");
        let _ = std::fs::remove_dir_all(&fx.root);
    }

    #[test]
    fn first_scan_adds_and_second_scan_is_a_no_op() {
        let fx = fixture("basic");
        add_wav(&fx, "Album A/01 One.wav");
        add_wav(&fx, "Album A/02 Two.wav");
        std::fs::write(fx.music.join("notes.txt"), "x").expect("txt");

        let first = run(&fx, std::slice::from_ref(&fx.music));
        assert_eq!((first.found, first.added, first.removed), (2, 2, 0));

        let second = run(&fx, std::slice::from_ref(&fx.music));
        assert_eq!((second.added, second.updated, second.removed), (0, 0, 0));

        let library = Library::open(&fx.db, fx.covers.clone()).expect("open");
        let titles: Vec<String> = library
            .tracks()
            .expect("tracks")
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["01 One", "02 Two"]);
        let _ = std::fs::remove_dir_all(&fx.root);
    }

    #[test]
    fn deleted_files_are_removed_and_corrupt_files_kept_by_name() {
        let fx = fixture("delete");
        let one = add_wav(&fx, "Album A/01 One.wav");
        add_wav(&fx, "Album A/02 Two.wav");
        run(&fx, std::slice::from_ref(&fx.music));

        std::fs::remove_file(one).expect("remove");
        std::fs::write(fx.music.join("broken.mp3"), b"garbage").expect("write");
        let report = run(&fx, std::slice::from_ref(&fx.music));
        assert_eq!(report.removed, 1);
        assert_eq!(report.added, 1);
        assert_eq!(report.unreadable, 1);

        let library = Library::open(&fx.db, fx.covers.clone()).expect("open");
        assert_eq!(library.track_count().expect("count"), 2);
        let _ = std::fs::remove_dir_all(&fx.root);
    }

    #[test]
    fn unavailable_folder_keeps_tracks_but_removed_folder_drops_them() {
        let fx = fixture("unavailable");
        add_wav(&fx, "Album A/01 One.wav");
        run(&fx, std::slice::from_ref(&fx.music));

        // Folder still configured but gone (e.g. unplugged drive): keep.
        let moved = fx.root.join("moved-away");
        std::fs::rename(&fx.music, &moved).expect("rename");
        let report = run(&fx, std::slice::from_ref(&fx.music));
        assert_eq!(report.removed, 0);

        // Folder removed from settings: drop.
        let report = run(&fx, &[]);
        assert_eq!(report.removed, 1);
        let _ = std::fs::remove_dir_all(&fx.root);
    }

    #[test]
    fn cover_is_shared_across_album_tracks() {
        use lofty::config::WriteOptions;
        use lofty::picture::{MimeType, Picture, PictureType};
        use lofty::tag::{Tag, TagExt, TagType};

        let fx = fixture("cover");
        let names = [
            "Album A/01 One.wav",
            "Album A/02 Two.wav",
            "Album A/03 Three.wav",
        ];
        let paths: Vec<PathBuf> = names.iter().map(|n| add_wav(&fx, n)).collect();
        // Only the last track carries artwork, so with parallel readers the
        // others are usually indexed before the cover exists.
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(32, 32))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("png");
        let mut tag = Tag::new(TagType::Id3v2);
        tag.push_picture(
            Picture::unchecked(png)
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
        tag.save_to_path(&paths[2], WriteOptions::default())
            .expect("tag");

        run(&fx, std::slice::from_ref(&fx.music));
        let library = Library::open(&fx.db, fx.covers.clone()).expect("open");
        let tracks = library.tracks().expect("tracks");
        assert_eq!(tracks.len(), 3);
        assert!(tracks.iter().all(|t| t.cover.is_some()), "{tracks:?}");
        let cover = library.cover_path(tracks[0].cover.as_deref().expect("cover"));
        assert!(cover.is_file());
        let _ = std::fs::remove_dir_all(&fx.root);
    }

    #[test]
    fn cancelled_scan_stops_early() {
        let fx = fixture("cancel");
        add_wav(&fx, "Album A/01 One.wav");
        let cancel = AtomicBool::new(true);
        let report = scan(
            &fx.db,
            &fx.covers,
            std::slice::from_ref(&fx.music),
            &cancel,
            &mut |_| {},
        )
        .expect("scan");
        assert!(report.cancelled);
        let _ = std::fs::remove_dir_all(&fx.root);
    }
}
