//! Imports songs from YouTube / YouTube Music playlists into the local
//! library by driving the external `yt-dlp` program.
//!
//! Nothing runs until the user starts an import: one worker thread lists the
//! playlist, skips what is already present, downloads the rest at the best
//! audio quality without re-encoding (Opus stays Opus), embeds a square cover
//! and then rewrites clean tags. Songs whose video is blocked are looked up
//! on YouTube Music and saved from another copy when one matches. Every
//! entry of the playlist, downloaded now or before, is then mapped to its
//! file so the app can keep the playlist in its original order. The thread
//! and the yt-dlp process end with the import, so an idle app pays nothing
//! for this feature.

pub mod alternatives;
pub mod names;
pub mod plan;
pub mod protocol;
pub mod repair;
pub mod tagging;
pub mod tools;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use plan::{ImportPlan, KnownTrack, PlaylistEntry, SkipReason, SkippedEntry, Slot};

pub use alternatives::Source;
use protocol::{DownloadedFile, Line};

/// Folder (inside the destination) for links that are not playlists.
pub const SINGLES_FOLDER: &str = "Singles";

/// Random pause between downloads, so big playlists are not throttled.
const SLEEP_MIN_SECS: u32 = 3;
const SLEEP_MAX_SECS: u32 = 8;

/// Network retries per download and per fragment.
const RETRIES: u32 = 10;

/// YouTube sometimes refuses a burst of downloads with this error; the
/// alternative copy is tried again after the usual pause.
const HTTP_FORBIDDEN: &str = "HTTP Error 403";
const ALTERNATIVE_ATTEMPTS: usize = 2;

/// Audio files whose tags the importer writes (what yt-dlp saves).
const TAGGED_EXTENSIONS: &[&str] = &["opus", "ogg", "oga", "m4a", "mp4"];

/// Longest folder name derived from a playlist title.
const MAX_FOLDER_CHARS: usize = 80;

/// How often the worker checks for cancellation while yt-dlp is quiet.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Minimum time between two progress events for the same song.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// Square crop for 16:9 video thumbnails (ffmpeg filter via yt-dlp).
const SQUARE_COVER_ARGS: &str = "ThumbnailsConvertor+FFmpeg_o:-c:v mjpeg -qmin 1 -qscale:v 2 \
     -vf crop=\"'if(gt(ih,iw),iw,ih)':'if(gt(iw,ih),ih,iw)'\"";

/// Windows: start child processes without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Everything an import needs. The library snapshot is used for duplicate
/// detection only.
#[derive(Debug, Clone)]
pub struct ImportRequest {
    pub url: String,
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    /// JavaScript runtime yt-dlp uses for YouTube, when installed. Its
    /// folder is put first on yt-dlp's `PATH`, so a Deno installed while
    /// the app runs is found too.
    pub deno: Option<PathBuf>,
    pub dest_dir: PathBuf,
    /// yt-dlp download archive: IDs of every video imported so far.
    pub archive_file: PathBuf,
    pub library: Vec<KnownTrack>,
    /// Video ID -> file saved by an earlier import.
    pub known_videos: HashMap<String, PathBuf>,
}

/// Progress reported to the UI, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportEvent {
    /// Reading the playlist.
    Listing,
    /// The playlist was read and duplicates were filtered out.
    Planned {
        playlist: Option<String>,
        to_download: usize,
        skipped: usize,
    },
    /// Song `index` (1-based) of `total` started downloading.
    Started {
        index: usize,
        total: usize,
        title: String,
    },
    Progress {
        index: usize,
        total: usize,
        fraction: f32,
    },
    /// A song was saved and tagged.
    Saved {
        index: usize,
        total: usize,
        title: String,
        artist: Option<String>,
        /// Where another copy came from when the playlist's video was blocked.
        alternative: Option<Source>,
    },
    /// Song `index` could not be downloaded; looking for another copy.
    Searching {
        index: usize,
        total: usize,
        title: String,
    },
    Failed {
        title: String,
        message: String,
    },
    /// Last event of every import.
    Finished(ImportSummary),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FailedEntry {
    pub title: String,
    pub message: String,
}

/// A playlist as imported: its songs' files in the original order. Repeated
/// entries repeat the file; entries without a file are left out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportedPlaylist {
    /// YouTube playlist ID (or the link when unknown); identifies the
    /// playlist across imports.
    pub source: String,
    pub name: String,
    pub tracks: Vec<PathBuf>,
    /// Entries left out (deleted, private, failed or not found).
    pub missing: usize,
}

/// Outcome of an import.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportSummary {
    /// Titles of the songs saved.
    pub downloaded: Vec<String>,
    pub skipped: Vec<SkippedEntry>,
    pub failed: Vec<FailedEntry>,
    /// Songs saved from another copy (also counted in `downloaded`).
    pub alternatives: usize,
    /// Deleted or private videos YouTube hides from the playlist listing;
    /// their titles are unknown, so they cannot be searched.
    pub hidden: usize,
    /// Folder the songs were saved in.
    pub folder: Option<PathBuf>,
    /// Set for playlist links when the import was not cancelled.
    pub playlist: Option<ImportedPlaylist>,
    /// Video ID -> file for every song saved by this import (blocked videos
    /// point to the copy that replaced them).
    pub videos: Vec<(String, PathBuf)>,
    pub cancelled: bool,
    /// Set when the import could not run at all (bad link, no network...).
    pub error: Option<String>,
}

impl ImportSummary {
    /// Songs YouTube refused with HTTP 403.
    pub fn forbidden(&self) -> usize {
        self.failed
            .iter()
            .filter(|f| f.message.contains(HTTP_FORBIDDEN))
            .count()
    }

    /// YouTube refused most downloads (HTTP 403): yt-dlp is most likely out
    /// of date or missing the JavaScript runtime, and a repair should help.
    /// A few refusals among many saved songs are throttling, not this.
    pub fn downloader_blocked(&self) -> bool {
        if self
            .error
            .as_deref()
            .is_some_and(|e| e.contains(HTTP_FORBIDDEN))
        {
            return true;
        }
        let forbidden = self.forbidden();
        let attempted = self.downloaded.len() + self.failed.len();
        forbidden > 0 && forbidden * 2 >= attempted
    }
}

/// A running import. Dropping it cancels the import and waits for the
/// worker to stop.
pub struct ImportHandle {
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ImportHandle {
    /// Asks the import to stop; yt-dlp is terminated and partial files removed.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for ImportHandle {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts an import on a worker thread. `on_event` is called from that
/// thread; the last event is always [`ImportEvent::Finished`].
pub fn start_import(
    request: ImportRequest,
    mut on_event: impl FnMut(ImportEvent) + Send + 'static,
) -> std::io::Result<ImportHandle> {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let thread = std::thread::Builder::new()
        .name("importer".into())
        .spawn(move || {
            let summary = run_import(&request, &worker_cancel, &mut on_event);
            on_event(ImportEvent::Finished(summary));
        })?;
    Ok(ImportHandle {
        cancel,
        thread: Some(thread),
    })
}

fn run_import(
    request: &ImportRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ImportEvent),
) -> ImportSummary {
    let mut summary = ImportSummary::default();

    on_event(ImportEvent::Listing);
    let mut entries = Vec::new();
    let mut last_error = None;
    let listing = run_ytdlp(
        request,
        &list_args(&request.url),
        cancel,
        |line| match line {
            Line::Entry(entry) => entries.push(entry),
            Line::Error(message) => last_error = Some(message),
            Line::Warning(message) => summary.hidden += hidden_videos(&message),
            _ => {}
        },
    );
    match listing {
        Err(RunError::Cancelled) => {
            summary.cancelled = true;
            return summary;
        }
        Err(RunError::Spawn(message)) => {
            summary.error = Some(message);
            return summary;
        }
        Ok(_) if entries.is_empty() => {
            summary.error =
                Some(last_error.unwrap_or_else(|| "the link has no downloadable songs".into()));
            return summary;
        }
        Ok(_) => {}
    }

    let playlist = entries.iter().find_map(|e| e.playlist_title.clone());
    let source = entries
        .iter()
        .find_map(|e| e.playlist_id.clone())
        .unwrap_or_else(|| request.url.clone());
    let archived = read_archive(&request.archive_file);
    let mut plan = plan::plan_import(entries, &archived, &request.library);
    summary.skipped = std::mem::take(&mut plan.skipped);
    on_event(ImportEvent::Planned {
        playlist: playlist.clone(),
        to_download: plan.to_download.len(),
        skipped: summary.skipped.len(),
    });
    let saved = if plan.to_download.is_empty() {
        HashMap::new()
    } else {
        download(
            request,
            cancel,
            on_event,
            &plan,
            playlist.as_deref(),
            &mut summary,
        )
    };
    if let Some(name) = playlist
        && !summary.cancelled
        && summary.error.is_none()
    {
        let (tracks, missing) = playlist_files(&plan.slots, &saved, &request.known_videos);
        summary.playlist = Some(ImportedPlaylist {
            source,
            name,
            tracks,
            missing,
        });
    }
    summary
}

/// Downloads the planned songs (and copies of blocked ones). Returns the
/// file saved for each playlist entry, by the entry's video ID.
fn download(
    request: &ImportRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ImportEvent),
    plan: &ImportPlan,
    playlist: Option<&str>,
    summary: &mut ImportSummary,
) -> HashMap<String, PathBuf> {
    let folder = playlist.map(folder_name).filter(|f| !f.is_empty());
    let folder = folder.unwrap_or_else(|| SINGLES_FOLDER.to_string());
    summary.folder = Some(request.dest_dir.join(&folder));
    if let Some(parent) = request.archive_file.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        log::warn!("cannot create {}: {e}", parent.display());
    }
    let batch_file = request.archive_file.with_file_name("import-batch.txt");
    let urls: Vec<&str> = plan.to_download.iter().map(entry_url).collect();
    if let Err(e) = std::fs::write(&batch_file, urls.join("\n")) {
        summary.error = Some(format!("cannot write {}: {e}", batch_file.display()));
        return HashMap::new();
    }

    let total = plan.to_download.len();
    let mut downloads = Downloads::new(&plan.to_download, request.dest_dir.join(&folder));
    let args = download_args(request, &batch_file, &folder, total);
    let download = run_ytdlp(request, &args, cancel, |line| {
        downloads.handle(line, None, summary, on_event);
    });

    let mut cancelled = false;
    match download {
        Err(RunError::Cancelled) => cancelled = true,
        Err(RunError::Spawn(message)) => summary.error = Some(message),
        Ok(status) => {
            if !status.success()
                && summary.downloaded.is_empty()
                && summary.failed.is_empty()
                && downloads.retry.is_empty()
            {
                summary.error = Some(format!("yt-dlp stopped with {status}"));
            }
            cancelled = retry_with_alternatives(
                request,
                cancel,
                on_event,
                &batch_file,
                &folder,
                &mut downloads,
                summary,
            );
        }
    }
    let _ = std::fs::remove_file(&batch_file);

    for (entry, message) in std::mem::take(&mut downloads.retry) {
        fail(entry.title.clone(), message, summary, on_event);
    }
    set_album_artists(&mut downloads.tagged, summary.folder.as_deref());
    if cancelled {
        summary.cancelled = true;
        let unfinished: Vec<&String> = downloads.started.difference(&downloads.saved).collect();
        if let Some(dir) = &summary.folder {
            remove_partial_files(dir, &unfinished);
        }
    }
    summary.videos = std::mem::take(&mut downloads.videos);
    downloads.paths
}

/// Files of the playlist's entries in order, and how many entries have none.
fn playlist_files(
    slots: &[Slot],
    saved: &HashMap<String, PathBuf>,
    known_videos: &HashMap<String, PathBuf>,
) -> (Vec<PathBuf>, usize) {
    // Files found so far by video ID, for entries repeated later.
    let mut by_id: HashMap<&str, PathBuf> = HashMap::new();
    let mut tracks = Vec::with_capacity(slots.len());
    let mut missing = 0;
    for slot in slots {
        let file = match slot {
            Slot::Download(id) => {
                let file = saved.get(id).cloned();
                if let Some(file) = &file {
                    by_id.insert(id, file.clone());
                }
                file
            }
            Slot::Archived { id, fallback } => {
                let file = saved
                    .get(id)
                    .or_else(|| known_videos.get(id).filter(|path| path.is_file()))
                    .or(fallback.as_ref())
                    .cloned();
                if let Some(file) = &file {
                    by_id.insert(id, file.clone());
                }
                file
            }
            Slot::SameAs(id) => by_id.get(id.as_str()).cloned(),
            Slot::Library(path) => Some(path.clone()),
            Slot::Unavailable => None,
        };
        match file {
            Some(file) => tracks.push(file),
            None => missing += 1,
        }
    }
    (tracks, missing)
}

/// Bookkeeping shared by the main download and the alternative-copy retries.
struct Downloads<'a> {
    total: usize,
    /// Video ID -> (1-based position, playlist entry the video stands for).
    /// Alternative copies map to the entry they replace.
    by_id: HashMap<String, (usize, &'a PlaylistEntry)>,
    started: HashSet<String>,
    saved: HashSet<String>,
    last_progress: Option<(String, Instant)>,
    tagged: Vec<(PathBuf, tagging::ResolvedTags)>,
    /// Songs that failed, with yt-dlp's message; searched again at the end.
    retry: Vec<(&'a PlaylistEntry, String)>,
    /// Last error of an alternative-copy run, reported if no copy works.
    alternative_error: Option<String>,
    /// Folder the songs are saved in.
    folder: PathBuf,
    /// Playlist entry's video ID -> file saved for it.
    paths: HashMap<String, PathBuf>,
    /// Video ID -> file, to remember for later imports.
    videos: Vec<(String, PathBuf)>,
}

impl<'a> Downloads<'a> {
    fn new(entries: &'a [PlaylistEntry], folder: PathBuf) -> Self {
        Self {
            total: entries.len(),
            by_id: entries
                .iter()
                .enumerate()
                .map(|(i, entry)| (entry.id.clone(), (i + 1, entry)))
                .collect(),
            started: HashSet::new(),
            saved: HashSet::new(),
            last_progress: None,
            tagged: Vec::new(),
            retry: Vec::new(),
            alternative_error: None,
            folder,
            paths: HashMap::new(),
            videos: Vec::new(),
        }
    }

    /// Records the file saved for a video and the entry it stands for.
    fn record_file(&mut self, video_id: &str, entry_id: &str, path: &Path) {
        self.paths.insert(entry_id.to_string(), path.to_path_buf());
        self.videos.push((video_id.to_string(), path.to_path_buf()));
        if video_id != entry_id {
            self.videos.push((entry_id.to_string(), path.to_path_buf()));
        }
    }

    /// Reacts to one line of a download run. In an `alternative` run the
    /// errors of single candidates are ignored: the next one is tried.
    fn handle(
        &mut self,
        line: Line,
        alternative: Option<Source>,
        summary: &mut ImportSummary,
        on_event: &mut dyn FnMut(ImportEvent),
    ) {
        let total = self.total;
        match line {
            Line::Started { id, title } => {
                let (index, title) = self
                    .by_id
                    .get(&id)
                    .map(|(i, e)| (*i, e.title.clone()))
                    .unwrap_or((self.started.len() + 1, title));
                self.started.insert(id);
                on_event(ImportEvent::Started {
                    index,
                    total,
                    title,
                });
            }
            Line::Progress {
                id,
                fraction: Some(fraction),
            } => {
                let due = self.last_progress.as_ref().is_none_or(|(last_id, at)| {
                    *last_id != id || at.elapsed() >= PROGRESS_INTERVAL
                });
                if due && let Some((index, _)) = self.by_id.get(&id) {
                    on_event(ImportEvent::Progress {
                        index: *index,
                        total,
                        fraction,
                    });
                    self.last_progress = Some((id, Instant::now()));
                }
            }
            Line::Done(file) => {
                let entry = self.by_id.get(&file.id).copied();
                let index = entry.map_or(self.saved.len() + 1, |(i, _)| i);
                let tags = match alternative {
                    // A fan upload's title and channel describe the uploader,
                    // not the song: the playlist entry is trusted instead.
                    Some(Source::Videos) => {
                        let song_only = DownloadedFile {
                            id: file.id.clone(),
                            path: file.path.clone(),
                            year: file.year,
                            ..DownloadedFile::default()
                        };
                        finish_file(&song_only, entry.map(|(_, e)| e))
                    }
                    _ => finish_file(&file, entry.map(|(_, e)| e)),
                };
                self.saved.insert(file.id.clone());
                let entry_id = entry.map_or(file.id.as_str(), |(_, e)| e.id.as_str());
                let path = library_path(&self.folder, &file.path);
                self.record_file(&file.id, entry_id, &path);
                summary.downloaded.push(tags.title.clone());
                if alternative.is_some() {
                    summary.alternatives += 1;
                }
                on_event(ImportEvent::Saved {
                    index,
                    total,
                    title: tags.title.clone(),
                    artist: tags.artist.clone(),
                    alternative,
                });
                self.tagged.push((file.path, tags));
            }
            Line::Error(message) if alternative.is_some() => {
                self.alternative_error = Some(message);
            }
            Line::Error(message) => {
                let entry = error_video_id(&message)
                    .and_then(|id| self.by_id.get(id))
                    .map(|&(_, entry)| entry);
                match entry {
                    Some(entry) if self.retry.iter().any(|(e, _)| e.id == entry.id) => {}
                    Some(entry) => self.retry.push((entry, message)),
                    None => fail(String::new(), message, summary, on_event),
                }
            }
            _ => {}
        }
    }
}

fn fail(
    title: String,
    message: String,
    summary: &mut ImportSummary,
    on_event: &mut dyn FnMut(ImportEvent),
) {
    on_event(ImportEvent::Failed {
        title: title.clone(),
        message: message.clone(),
    });
    summary.failed.push(FailedEntry { title, message });
}

/// Result of looking for another copy of a failed song.
enum Alternative {
    /// Saved from another copy, or that copy was imported before.
    Found,
    /// No usable copy; the reason is added to the original error.
    Missing(String),
    Cancelled,
}

/// Looks up every failed song on YouTube Music and saves the first copy
/// that matches. Songs left without a copy stay in `downloads.retry`.
/// Returns true when the import was cancelled.
fn retry_with_alternatives(
    request: &ImportRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ImportEvent),
    batch_file: &Path,
    folder: &str,
    downloads: &mut Downloads<'_>,
    summary: &mut ImportSummary,
) -> bool {
    let mut pending = std::mem::take(&mut downloads.retry).into_iter();
    while let Some((entry, message)) = pending.next() {
        let outcome = find_alternative(
            request, cancel, on_event, batch_file, folder, downloads, summary, entry,
        );
        match outcome {
            Alternative::Found => {}
            Alternative::Missing(reason) => {
                downloads
                    .retry
                    .push((entry, format!("{message} ({reason})")));
            }
            Alternative::Cancelled => {
                downloads.retry.push((entry, message));
                downloads.retry.extend(pending);
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn find_alternative<'a>(
    request: &ImportRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ImportEvent),
    batch_file: &Path,
    folder: &str,
    downloads: &mut Downloads<'a>,
    summary: &mut ImportSummary,
    entry: &'a PlaylistEntry,
) -> Alternative {
    let index = downloads.by_id.get(&entry.id).map_or(0, |(i, _)| *i);
    on_event(ImportEvent::Searching {
        index,
        total: downloads.total,
        title: entry.title.clone(),
    });

    let mut reasons = Vec::new();
    for source in alternatives::SOURCES {
        match try_source(
            request, cancel, on_event, batch_file, folder, downloads, summary, entry, index, source,
        ) {
            Alternative::Missing(reason) => reasons.push(reason),
            found_or_cancelled => return found_or_cancelled,
        }
    }
    Alternative::Missing(reasons.join("; "))
}

/// Searches one source for a copy of `entry` and downloads the first that
/// matches.
#[allow(clippy::too_many_arguments)]
fn try_source<'a>(
    request: &ImportRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ImportEvent),
    batch_file: &Path,
    folder: &str,
    downloads: &mut Downloads<'a>,
    summary: &mut ImportSummary,
    entry: &'a PlaylistEntry,
    index: usize,
    source: Source,
) -> Alternative {
    let where_ = match source {
        Source::Music => "YouTube Music",
        Source::Videos => "YouTube",
    };
    let target = alternatives::search_target(&alternatives::search_query(entry), source);
    let mut results = Vec::new();
    let search = run_ytdlp(request, &search_args(&target), cancel, |line| {
        if let Line::Entry(result) = line {
            results.push(result);
        }
    });
    match search {
        Err(RunError::Cancelled) => return Alternative::Cancelled,
        Err(RunError::Spawn(_)) => return Alternative::Missing(format!("{where_}: search failed")),
        Ok(_) => {}
    }
    let candidates = alternatives::matching_results(entry, &results, source);
    if candidates.is_empty() {
        return Alternative::Missing(format!("{where_}: no matching copy"));
    }

    let archived = read_archive(&request.archive_file);
    if let Some(copy) = candidates.iter().find(|c| archived.contains(&c.id)) {
        // Another copy of this song was imported before.
        append_archive(&request.archive_file, &entry.id);
        if let Some(path) = request.known_videos.get(&copy.id) {
            downloads.record_file(&entry.id, &entry.id, path);
        }
        summary.skipped.push(SkippedEntry {
            title: entry.title.clone(),
            reason: SkipReason::AlreadyDownloaded,
        });
        return Alternative::Found;
    }

    let urls: Vec<&str> = candidates.iter().map(|c| entry_url(c)).collect();
    if let Err(e) = std::fs::write(batch_file, urls.join("\n")) {
        log::warn!("cannot write {}: {e}", batch_file.display());
        return Alternative::Missing("cannot write the download list".into());
    }
    for candidate in &candidates {
        downloads.by_id.insert(candidate.id.clone(), (index, entry));
    }
    let saved_before = downloads.saved.len();
    let args = alternative_args(request, batch_file, folder, entry.duration_secs);
    for _ in 0..ALTERNATIVE_ATTEMPTS {
        downloads.alternative_error = None;
        let download = run_ytdlp(request, &args, cancel, |line| {
            downloads.handle(line, Some(source), summary, on_event);
        });
        if matches!(download, Err(RunError::Cancelled)) {
            return Alternative::Cancelled;
        }
        let refused = downloads
            .alternative_error
            .as_deref()
            .is_some_and(|e| e.contains(HTTP_FORBIDDEN));
        if downloads.saved.len() > saved_before || !refused {
            break;
        }
    }
    // Candidates that failed half-way can leave a thumbnail or a fragment.
    let leftovers: Vec<&String> = candidates
        .iter()
        .map(|c| &c.id)
        .filter(|id| !downloads.saved.contains(*id))
        .collect();
    remove_partial_files(&request.dest_dir.join(folder), &leftovers);
    if downloads.saved.len() > saved_before {
        // A rerun skips the blocked video instead of searching again.
        append_archive(&request.archive_file, &entry.id);
        Alternative::Found
    } else {
        match downloads.alternative_error.take() {
            Some(error) => Alternative::Missing(format!("{where_} copy failed: {error}")),
            None => Alternative::Missing(format!("{where_} copies differ in length")),
        }
    }
}

/// The path the library scanner gives a saved file: yt-dlp may spell the
/// folder differently (separators), so the folder the import created is used
/// when the file is there.
fn library_path(folder: &Path, reported: &Path) -> PathBuf {
    reported
        .file_name()
        .map(|name| folder.join(name))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| reported.to_path_buf())
}

/// Records a video ID in the yt-dlp archive file.
fn append_archive(path: &Path, id: &str) {
    use std::io::Write;
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| writeln!(file, "youtube {id}"));
    if let Err(e) = written {
        log::warn!("cannot update {}: {e}", path.display());
    }
}

/// `YouTube said: INFO - 17 unavailable videos are hidden` -> 17.
fn hidden_videos(warning: &str) -> usize {
    warning
        .find(" unavailable video")
        .and_then(|end| warning[..end].rsplit(' ').next())
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

/// Second tagging pass once the import is over: every saved song gets the
/// album artist computed from all songs of its album, including songs an
/// earlier import saved in the same folder. Those earlier songs are updated
/// too when the album artist changes (e.g. a soundtrack that now has a
/// second singer becomes "Various Artists").
fn set_album_artists(tagged: &mut [(PathBuf, tagging::ResolvedTags)], folder: Option<&Path>) {
    if tagged.is_empty() {
        return;
    }
    let new_paths: HashSet<&Path> = tagged.iter().map(|(path, _)| path.as_path()).collect();
    let earlier = folder.map_or_else(Vec::new, |dir| earlier_songs(dir, &new_paths));
    let albums = tagging::album_artists(
        tagged
            .iter()
            .map(|(_, tags)| tags)
            .chain(earlier.iter().map(|(_, tags, _)| tags)),
    );
    let touched: HashSet<String> = tagged
        .iter()
        .filter_map(|(_, tags)| tags.album.clone())
        .collect();

    for (path, tags) in tagged.iter_mut() {
        tags.album_artist = tags.album.as_ref().and_then(|a| albums.get(a)).cloned();
        if tags.album_artist.is_some()
            && let Err(e) = tagging::write_tags(path, tags)
        {
            log::warn!("cannot set album artist on {}: {e}", path.display());
        }
    }
    for (path, tags, current) in &earlier {
        let Some(album) = tags.album.as_ref().filter(|a| touched.contains(*a)) else {
            continue;
        };
        let Some(wanted) = albums.get(album) else {
            continue;
        };
        if current.as_deref() == Some(wanted.as_str()) {
            continue;
        }
        // Empty title and no other values: only the album artist changes.
        let update = tagging::ResolvedTags {
            album_artist: Some(wanted.clone()),
            ..tagging::ResolvedTags::default()
        };
        if let Err(e) = tagging::write_tags(path, &update) {
            log::warn!("cannot set album artist on {}: {e}", path.display());
        }
    }
}

/// Songs already in `dir` that this import did not save: path, the tags
/// that decide the album artist, and the album artist they have now.
fn earlier_songs(
    dir: &Path,
    exclude: &HashSet<&Path>,
) -> Vec<(PathBuf, tagging::ResolvedTags, Option<String>)> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read_dir
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !exclude.contains(path.as_path()))
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| TAGGED_EXTENSIONS.iter().any(|t| t.eq_ignore_ascii_case(e)))
        })
        .filter_map(|path| {
            let read = crate::library::tags::read_tags(&path, false).ok()?;
            let tags = tagging::ResolvedTags {
                artist: read.artist,
                album: read.album,
                ..tagging::ResolvedTags::default()
            };
            Some((path, tags, read.album_artist))
        })
        .collect()
}

/// Rewrites tags of a finished download; failures only cost clean tags.
fn finish_file(file: &DownloadedFile, entry: Option<&PlaylistEntry>) -> tagging::ResolvedTags {
    let tags = tagging::resolve_tags(file, entry);
    if let Err(e) = tagging::write_tags(&file.path, &tags) {
        log::warn!("cannot tag {}: {e}", file.path.display());
    }
    tags
}

/// Arguments that list a playlist (or a single video) without downloading.
pub fn list_args(url: &str) -> Vec<String> {
    vec![
        // yt-dlp ignores PYTHONIOENCODING on Windows and would drop every
        // character outside the ANSI code page (Japanese, Korean...).
        "--encoding".into(),
        "utf-8".into(),
        "--flat-playlist".into(),
        "--yes-playlist".into(),
        "--ignore-errors".into(),
        "--print".into(),
        protocol::entry_template(),
        "--".into(),
        url.into(),
    ]
}

/// Arguments that download the batch at the best audio quality.
pub fn download_args(
    request: &ImportRequest,
    batch_file: &Path,
    folder: &str,
    count: usize,
) -> Vec<String> {
    let ffmpeg_location = request
        .ffmpeg
        .parent()
        .unwrap_or(&request.ffmpeg)
        .to_string_lossy()
        .into_owned();
    let output = format!(
        "{}/%(title).120B [%(id)s].%(ext)s",
        folder.replace('%', "%%")
    );
    let mut args: Vec<String> = [
        "--encoding",
        "utf-8",
        "--batch-file",
        &batch_file.to_string_lossy(),
        "--no-playlist",
        // Best audio stream, kept in its original codec (no re-encoding).
        "--format",
        "bestaudio/best",
        "--extract-audio",
        "--embed-metadata",
        "--embed-thumbnail",
        "--convert-thumbnails",
        "jpg",
        "--postprocessor-args",
        SQUARE_COVER_ARGS,
        "--ffmpeg-location",
        &ffmpeg_location,
        "--download-archive",
        &request.archive_file.to_string_lossy(),
        "--ignore-errors",
        "--no-overwrites",
        "--retries",
        &RETRIES.to_string(),
        "--fragment-retries",
        &RETRIES.to_string(),
        "--paths",
        &request.dest_dir.to_string_lossy(),
        "--output",
        &output,
        "--newline",
        "--progress",
        "--progress-template",
        &protocol::progress_template(),
        "--no-simulate",
        "--print",
        &protocol::start_template(),
        "--print",
        &protocol::done_template(),
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if count > 1 {
        args.extend([
            "--sleep-interval".to_string(),
            SLEEP_MIN_SECS.to_string(),
            "--max-sleep-interval".to_string(),
            SLEEP_MAX_SECS.to_string(),
        ]);
    }
    args
}

/// Arguments that list the first YouTube Music search results.
pub fn search_args(search_url: &str) -> Vec<String> {
    vec![
        "--encoding".into(),
        "utf-8".into(),
        "--flat-playlist".into(),
        "--playlist-items".into(),
        format!("1:{}", alternatives::MAX_CANDIDATES),
        "--ignore-errors".into(),
        "--print".into(),
        protocol::entry_template(),
        "--".into(),
        search_url.into(),
    ]
}

/// Arguments that download the first candidate of the batch that works and,
/// when the original length is known, lasts as long as the original.
pub fn alternative_args(
    request: &ImportRequest,
    batch_file: &Path,
    folder: &str,
    duration_secs: Option<f64>,
) -> Vec<String> {
    // Counted as a batch so yt-dlp pauses before the download as well.
    let mut args = download_args(request, batch_file, folder, 2);
    args.extend(["--max-downloads".to_string(), "1".to_string()]);
    if let Some(duration) = duration_secs {
        args.extend([
            "--match-filters".to_string(),
            alternatives::duration_filter(duration),
        ]);
    }
    args
}

fn entry_url(entry: &PlaylistEntry) -> &str {
    if entry.url.starts_with("http") {
        &entry.url
    } else {
        &entry.id
    }
}

/// IDs recorded in a yt-dlp archive file (`<extractor> <id>` per line).
pub fn read_archive(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter_map(|line| line.split_whitespace().nth(1))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Safe folder name from a playlist title.
pub fn folder_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(MAX_FOLDER_CHARS)
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(['.', ' '])
        .to_string()
}

/// `[youtube] abc123: Video unavailable` → `abc123`.
fn error_video_id(message: &str) -> Option<&str> {
    let rest = message.strip_prefix('[')?;
    let (_, rest) = rest.split_once("] ")?;
    let (id, _) = rest.split_once(':')?;
    (!id.is_empty() && !id.contains(' ')).then_some(id)
}

/// Deletes leftovers of interrupted downloads: yt-dlp temp files and any
/// file of a video that started but did not finish.
fn remove_partial_files(dir: &Path, unfinished_ids: &[&String]) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let temporary = name.ends_with(".part")
            || name.ends_with(".ytdl")
            || name.contains(".part-Frag")
            || name.contains(".temp.");
        let unfinished = unfinished_ids
            .iter()
            .any(|id| name.contains(&format!("[{id}]")));
        if (temporary || unfinished)
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            log::warn!("cannot remove {name}: {e}");
        }
    }
}

enum RunError {
    Cancelled,
    Spawn(String),
}

/// Runs yt-dlp, feeding every understood output line (stdout and stderr)
/// to `on_line`, until it exits or `cancel` is set (then it is killed).
fn run_ytdlp(
    request: &ImportRequest,
    args: &[String],
    cancel: &AtomicBool,
    mut on_line: impl FnMut(Line),
) -> Result<ExitStatus, RunError> {
    let program = &request.ytdlp;
    let mut command = Command::new(program);
    if let Some(path) = request.deno.as_deref().and_then(path_with_deno) {
        command.env("PATH", path);
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Titles in any script (Korean, Japanese...) must survive the pipe.
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| RunError::Spawn(format!("cannot start {}: {e}", program.display())))?;

    let (sender, lines) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        forward_lines(stdout, sender.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        forward_lines(stderr, sender);
    }

    let result = pump(&lines, cancel, &mut on_line);
    if result.is_err() {
        kill_tree(&mut child);
        return Err(RunError::Cancelled);
    }
    child
        .wait()
        .map_err(|e| RunError::Spawn(format!("{} failed: {e}", program.display())))
}

/// This process's `PATH` with the folder of `deno` first.
fn path_with_deno(deno: &Path) -> Option<std::ffi::OsString> {
    let folder = deno.parent()?.to_path_buf();
    let rest = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(folder).chain(std::env::split_paths(&rest))).ok()
}

/// Delivers lines until both pipes close; `Err` means cancelled.
fn pump(
    lines: &Receiver<String>,
    cancel: &AtomicBool,
    on_line: &mut impl FnMut(Line),
) -> Result<(), ()> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(());
        }
        match lines.recv_timeout(POLL_INTERVAL) {
            Ok(line) => {
                if let Some(parsed) = protocol::parse_line(&line) {
                    on_line(parsed);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

fn forward_lines(pipe: impl Read + Send + 'static, sender: mpsc::Sender<String>) {
    let spawned = std::thread::Builder::new()
        .name("importer-pipe".into())
        .spawn(move || {
            for chunk in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                if sender
                    .send(String::from_utf8_lossy(&chunk).into_owned())
                    .is_err()
                {
                    break;
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("cannot read importer output: {e}");
    }
}

/// Stops the process and its children (yt-dlp starts ffmpeg, and the
/// Windows build of yt-dlp runs as a launcher plus a child).
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(dir: &Path) -> ImportRequest {
        ImportRequest {
            url: "https://www.youtube.com/playlist?list=PL1".into(),
            ytdlp: dir.join("yt-dlp.exe"),
            ffmpeg: dir.join("ffmpeg").join("bin").join("ffmpeg.exe"),
            deno: None,
            dest_dir: dir.join("Imports"),
            archive_file: dir.join("archive.txt"),
            library: Vec::new(),
            known_videos: HashMap::new(),
        }
    }

    fn failure(message: &str) -> FailedEntry {
        FailedEntry {
            title: String::new(),
            message: message.into(),
        }
    }

    #[test]
    fn mostly_forbidden_downloads_mean_a_blocked_downloader() {
        let forbidden = "unable to download video data: HTTP Error 403: Forbidden";
        let all_blocked = ImportSummary {
            failed: vec![failure(forbidden); 54],
            ..ImportSummary::default()
        };
        assert_eq!(all_blocked.forbidden(), 54);
        assert!(all_blocked.downloader_blocked());

        let throttled = ImportSummary {
            downloaded: vec!["a".into(); 20],
            failed: vec![failure(forbidden), failure("Video unavailable")],
            ..ImportSummary::default()
        };
        assert!(!throttled.downloader_blocked());

        let other_errors = ImportSummary {
            failed: vec![failure("Video unavailable"); 3],
            ..ImportSummary::default()
        };
        assert!(!other_errors.downloader_blocked());
        assert!(!ImportSummary::default().downloader_blocked());

        let listing_refused = ImportSummary {
            error: Some("ERROR: HTTP Error 403: Forbidden".into()),
            ..ImportSummary::default()
        };
        assert!(listing_refused.downloader_blocked());
    }

    #[test]
    fn deno_folder_goes_first_on_path() {
        let deno = Path::new("C:/tools/deno/deno.exe");
        let path = path_with_deno(deno).expect("path");
        let first = std::env::split_paths(&path).next().expect("first");
        assert_eq!(first, Path::new("C:/tools/deno"));
    }

    #[test]
    fn playlist_files_follow_slots_in_order() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("playlist-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let known = dir.join("known.opus");
        std::fs::write(&known, b"x").expect("write");
        let p = |name: &str| PathBuf::from(format!("C:/m/{name}.opus"));

        let slots = [
            Slot::Download("new".into()),
            Slot::Library(p("lib")),
            Slot::Unavailable,
            Slot::SameAs("new".into()),
            Slot::Archived {
                id: "old".into(),
                fallback: Some(p("matched")),
            },
            Slot::Archived {
                id: "gone".into(),
                fallback: Some(p("matched2")),
            },
            Slot::Archived {
                id: "lost".into(),
                fallback: None,
            },
            Slot::Download("failed".into()),
            Slot::SameAs("old".into()),
        ];
        let saved = HashMap::from([("new".to_string(), p("new"))]);
        let known_videos = HashMap::from([
            ("old".to_string(), known.clone()),
            // Deleted since: the library match is used instead.
            ("gone".to_string(), dir.join("deleted.opus")),
        ]);
        let (tracks, missing) = playlist_files(&slots, &saved, &known_videos);
        assert_eq!(
            tracks,
            [
                p("new"),
                p("lib"),
                p("new"),
                known.clone(),
                p("matched2"),
                known
            ]
        );
        assert_eq!(missing, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_files_use_the_import_folder_spelling() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("library-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("song [x].opus"), b"x").expect("write");
        let reported = PathBuf::from(format!("{}/song [x].opus", dir.display()));
        assert_eq!(library_path(&dir, &reported), dir.join("song [x].opus"));
        let missing = PathBuf::from("C:/elsewhere/other.opus");
        assert_eq!(library_path(&dir, &missing), missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(folder_name("K-pop: Best <2024>?"), "K-pop Best 2024");
        assert_eq!(folder_name("  ..Rap.. "), "Rap");
        assert_eq!(
            folder_name("x".repeat(200).as_str()).len(),
            MAX_FOLDER_CHARS
        );
    }

    #[test]
    fn archive_ids_are_read() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("archive.txt");
        std::fs::write(&path, "youtube abc\nyoutube def\n\nbroken\n").expect("write");
        let ids = read_archive(&path);
        assert_eq!(ids, HashSet::from(["abc".to_string(), "def".to_string()]));
        assert!(read_archive(&dir.join("missing.txt")).is_empty());
    }

    #[test]
    fn error_messages_name_their_video() {
        assert_eq!(
            error_video_id("[youtube] abc_123: Video unavailable"),
            Some("abc_123")
        );
        assert_eq!(error_video_id("Unable to download webpage"), None);
    }

    #[test]
    fn download_args_keep_quality_and_skip_known_videos() {
        let dir = Path::new("C:/tmp");
        let args = download_args(&request(dir), &dir.join("batch.txt"), "100% Hits", 300);
        let has = |flag: &str| args.iter().any(|a| a == flag);
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
                .unwrap_or_default()
        };
        assert_eq!(value("--format"), "bestaudio/best");
        assert_eq!(value("--encoding"), "utf-8");
        assert!(
            list_args("https://x")
                .windows(2)
                .any(|w| w == ["--encoding", "utf-8"])
        );
        assert!(has("--extract-audio"));
        assert!(!has("--audio-format"), "audio must not be re-encoded");
        assert!(has("--embed-thumbnail") && has("--embed-metadata"));
        assert_eq!(
            value("--download-archive"),
            dir.join("archive.txt").to_string_lossy()
        );
        assert_eq!(
            value("--ffmpeg-location"),
            dir.join("ffmpeg").join("bin").to_string_lossy()
        );
        assert!(value("--output").starts_with("100%% Hits/"));
        assert_eq!(value("--sleep-interval"), SLEEP_MIN_SECS.to_string());

        let single = download_args(&request(dir), &dir.join("batch.txt"), "Singles", 1);
        assert!(!single.iter().any(|a| a == "--sleep-interval"));
    }

    #[test]
    fn alternative_args_take_one_copy_of_the_same_length() {
        let dir = Path::new("C:/tmp");
        let args = alternative_args(&request(dir), &dir.join("b.txt"), "Games", Some(225.0));
        assert!(args.windows(2).any(|w| w == ["--max-downloads", "1"]));
        assert!(args.iter().any(|a| a == "--sleep-interval"));
        assert!(
            args.windows(2)
                .any(|w| w == ["--match-filters", "duration >= 222 & duration <= 228"])
        );
        assert!(!args.iter().any(|a| a == "--audio-format"));
        let unknown = alternative_args(&request(dir), &dir.join("b.txt"), "Games", None);
        assert!(!unknown.iter().any(|a| a == "--match-filters"));

        let search = search_args("https://music.youtube.com/search?q=x#songs");
        assert!(search.windows(2).any(|w| w == ["--playlist-items", "1:5"]));
        assert_eq!(
            search.last().map(String::as_str),
            Some("https://music.youtube.com/search?q=x#songs")
        );
    }

    #[test]
    fn album_artist_counts_songs_from_earlier_imports() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("album-artist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio/fixtures/tone.opus");
        let song = |name: &str, artist: &str, album: &str, album_artist: &str| {
            let path = dir.join(name);
            std::fs::copy(&fixture, &path).expect("copy");
            let tags = tagging::ResolvedTags {
                title: name.into(),
                artist: Some(artist.into()),
                album: Some(album.into()),
                album_artist: Some(album_artist.into()),
                ..tagging::ResolvedTags::default()
            };
            tagging::write_tags(&path, &tags).expect("tag");
            (path, tags)
        };
        let (earlier, _) = song("earlier.opus", "Marcus King", "Arcane", "Marcus King");
        let (other, _) = song("other.opus", "Someone", "Other Album", "Someone");
        let (new_path, mut new_tags) = song("new.opus", "Woodkid", "Arcane", "Woodkid");
        new_tags.album_artist = None;

        let mut tagged = vec![(new_path.clone(), new_tags)];
        set_album_artists(&mut tagged, Some(&dir));

        let album_artist = |path: &Path| {
            crate::library::tags::read_tags(path, false)
                .expect("read")
                .album_artist
        };
        assert_eq!(
            album_artist(&new_path).as_deref(),
            Some(tagging::VARIOUS_ARTISTS)
        );
        assert_eq!(
            album_artist(&earlier).as_deref(),
            Some(tagging::VARIOUS_ARTISTS)
        );
        assert_eq!(album_artist(&other).as_deref(), Some("Someone"));
        let earlier_tags = crate::library::tags::read_tags(&earlier, false).expect("read");
        assert_eq!(earlier_tags.title.as_deref(), Some("earlier.opus"));
        assert_eq!(earlier_tags.artist.as_deref(), Some("Marcus King"));
    }

    #[test]
    fn hidden_video_counts_are_read() {
        assert_eq!(
            hidden_videos("[youtube:tab] YouTube said: INFO - 17 unavailable videos are hidden"),
            17
        );
        assert_eq!(hidden_videos("1 unavailable video is hidden"), 1);
        assert_eq!(hidden_videos("slow download"), 0);
    }

    #[test]
    fn archive_entries_are_appended() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("append-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("archive.txt");
        std::fs::write(&path, "youtube abc\n").expect("write");
        append_archive(&path, "blocked");
        assert_eq!(
            read_archive(&path),
            HashSet::from(["abc".to_string(), "blocked".to_string()])
        );
    }

    #[test]
    fn partial_files_are_removed_on_cancel() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("partials-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        for name in [
            "Song [abc].webm.part",
            "Song [abc].webp",
            "Done [def].opus",
            "Other [ghi].temp.opus",
        ] {
            std::fs::write(dir.join(name), b"x").expect("write");
        }
        let unfinished = "abc".to_string();
        remove_partial_files(&dir, &[&unfinished]);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .expect("read")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["Done [def].opus"]);
    }
}
