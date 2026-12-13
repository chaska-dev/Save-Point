//! Glue between the library (SQLite index, scanner, watcher) and the UI.
//!
//! Queries run on the UI thread against a read connection (they take a few
//! milliseconds even for 10,000+ songs). Scans run on their own thread and
//! report progress through `invoke_from_event_loop`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use music_core::Config;
use music_core::files::collect_audio_files;
use music_core::importer::{ImportedPlaylist, KnownTrack};
use music_core::library::scanner::{self, ScanPhase, ScanProgress, ScanReport};
use music_core::library::watcher::LibraryWatcher;
use music_core::library::{
    AlbumKey, AlbumSummary, ArtistSummary, Library, PlaylistSummary, SessionState, TrackRecord,
};
use music_core::model::{SUPPORTED_EXTENSIONS, TrackInfo};
use music_core::playback::PlayerCommand;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::covers::{CardItem, CardModel, CoverCache, load_cover};
use crate::format::{
    UNKNOWN_ALBUM, UNKNOWN_ARTIST, count_label, format_duration_ms, initial, or_unknown,
};
use crate::{
    AppWindow, ArtistRow, DetailKind, FolderRow, LibraryState, PlayerState, SongListKind, SongRow,
};

/// Pause after the last keystroke before searching.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

/// Maximum number of search results shown.
const SEARCH_LIMIT: usize = 300;

/// Albums shown in the "Recently added" row on Home.
const RECENT_ALBUMS: usize = 12;

/// Minimum interval between list refreshes while a long scan is running.
const LIVE_RELOAD_INTERVAL: Duration = Duration::from_secs(3);

thread_local! {
    static LIBRARY: RefCell<Option<Rc<LibraryBridge>>> = const { RefCell::new(None) };
}

/// Runs `action` on the installed bridge (UI thread only).
fn with_library(action: impl FnOnce(&Rc<LibraryBridge>)) {
    let bridge = LIBRARY.with(|cell| cell.borrow().clone());
    if let Some(bridge) = bridge {
        action(&bridge);
    }
}

/// What the album/artist page is showing (re-queried after scans).
#[derive(Clone)]
enum DetailSource {
    Album(AlbumKey),
    Artist(String),
    /// Playlist ID.
    Playlist(i64),
}

struct ScanJob {
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub struct LibraryBridge {
    window: slint::Weak<AppWindow>,
    library: RefCell<Library>,
    db_path: PathBuf,
    config: Rc<RefCell<Config>>,
    config_path: PathBuf,
    commands: Sender<PlayerCommand>,

    songs: RefCell<Vec<TrackRecord>>,
    songs_model: Rc<VecModel<SongRow>>,
    albums: RefCell<Vec<AlbumSummary>>,
    albums_model: Rc<CardModel>,
    recent: RefCell<Vec<AlbumSummary>>,
    recent_model: Rc<CardModel>,
    featured: RefCell<Option<AlbumKey>>,
    favorites: RefCell<Vec<TrackRecord>>,
    favorites_model: Rc<VecModel<SongRow>>,
    favorite_cards: Rc<CardModel>,
    favorite_paths: RefCell<HashSet<PathBuf>>,
    current_path: RefCell<Option<PathBuf>>,
    /// Last session written to disk (skips redundant periodic saves).
    saved_session: RefCell<Option<SessionState>>,
    artists: RefCell<Vec<ArtistSummary>>,
    artists_model: Rc<VecModel<ArtistRow>>,
    playlists: RefCell<Vec<PlaylistSummary>>,
    playlists_model: Rc<CardModel>,
    search_results: RefCell<Vec<TrackRecord>>,
    search_model: Rc<VecModel<SongRow>>,
    detail: RefCell<Vec<TrackRecord>>,
    detail_model: Rc<VecModel<SongRow>>,
    detail_source: RefCell<Option<DetailSource>>,
    folders_model: Rc<VecModel<FolderRow>>,
    cover_cache: Rc<RefCell<CoverCache>>,

    search_timer: Timer,
    search_query: RefCell<String>,
    scan: RefCell<Option<ScanJob>>,
    rescan_pending: Cell<bool>,
    last_live_reload: Cell<Option<Instant>>,
    watcher: RefCell<Option<LibraryWatcher>>,
}

impl LibraryBridge {
    pub fn install(
        window: &AppWindow,
        library: Library,
        db_path: PathBuf,
        config: Rc<RefCell<Config>>,
        config_path: PathBuf,
        commands: Sender<PlayerCommand>,
    ) -> Rc<Self> {
        let cover_cache = Rc::new(RefCell::new(CoverCache::default()));
        let covers_dir = library.covers_dir().to_path_buf();
        let card_model = || Rc::new(CardModel::new(covers_dir.clone(), cover_cache.clone()));
        let bridge = Rc::new(Self {
            window: window.as_weak(),
            library: RefCell::new(library),
            db_path,
            config,
            config_path,
            commands,
            songs: RefCell::new(Vec::new()),
            songs_model: Rc::new(VecModel::default()),
            albums: RefCell::new(Vec::new()),
            albums_model: card_model(),
            recent: RefCell::new(Vec::new()),
            recent_model: card_model(),
            featured: RefCell::new(None),
            favorites: RefCell::new(Vec::new()),
            favorites_model: Rc::new(VecModel::default()),
            favorite_cards: card_model(),
            favorite_paths: RefCell::new(HashSet::new()),
            current_path: RefCell::new(None),
            saved_session: RefCell::new(None),
            artists: RefCell::new(Vec::new()),
            artists_model: Rc::new(VecModel::default()),
            playlists: RefCell::new(Vec::new()),
            playlists_model: card_model(),
            search_results: RefCell::new(Vec::new()),
            search_model: Rc::new(VecModel::default()),
            detail: RefCell::new(Vec::new()),
            detail_model: Rc::new(VecModel::default()),
            detail_source: RefCell::new(None),
            folders_model: Rc::new(VecModel::default()),
            cover_cache,
            search_timer: Timer::default(),
            search_query: RefCell::new(String::new()),
            scan: RefCell::new(None),
            rescan_pending: Cell::new(false),
            last_live_reload: Cell::new(None),
            watcher: RefCell::new(None),
        });

        let state = window.global::<LibraryState>();
        state.set_songs(ModelRc::from(bridge.songs_model.clone()));
        state.set_albums(ModelRc::from(bridge.albums_model.clone()));
        state.set_recent_albums(ModelRc::from(bridge.recent_model.clone()));
        state.set_favorites(ModelRc::from(bridge.favorites_model.clone()));
        state.set_favorite_cards(ModelRc::from(bridge.favorite_cards.clone()));
        state.set_artists(ModelRc::from(bridge.artists_model.clone()));
        state.set_playlists(ModelRc::from(bridge.playlists_model.clone()));
        state.set_search_results(ModelRc::from(bridge.search_model.clone()));
        state.set_detail_tracks(ModelRc::from(bridge.detail_model.clone()));
        state.set_folders(ModelRc::from(bridge.folders_model.clone()));
        state.set_watch_folders(bridge.config.borrow().library.watch);
        state.set_app_version(env!("CARGO_PKG_VERSION").into());

        bridge.wire_callbacks(window);
        LIBRARY.with(|cell| *cell.borrow_mut() = Some(bridge.clone()));
        bridge.reload();
        bridge.refresh_folders();
        bridge
    }

    /// Stops background work. Call before the app exits.
    pub fn shutdown(&self) {
        self.watcher.borrow_mut().take();
        if let Some(mut job) = self.scan.borrow_mut().take() {
            job.cancel.store(true, Ordering::Relaxed);
            if let Some(thread) = job.thread.take() {
                let _ = thread.join();
            }
        }
        LIBRARY.with(|cell| cell.borrow_mut().take());
    }

    /// Starts watching folders (if enabled) and runs an incremental scan.
    pub fn start_background_work(&self) {
        self.restart_watcher();
        self.request_scan();
    }

    /// Expands files/folders into tracks, using library metadata when the
    /// file is indexed. Missing files are dropped.
    pub fn tracks_for_paths(&self, paths: &[PathBuf]) -> Vec<TrackInfo> {
        let files = collect_audio_files(paths);
        self.resolve_tracks(&files)
    }

    /// Restores the saved queue (paused at the saved position).
    pub fn restore_session(&self) {
        let session = match self.library.borrow().load_session() {
            Ok(session) => session,
            Err(e) => {
                log::warn!("cannot load session: {e}");
                return;
            }
        };
        if session.queue.is_empty() {
            return;
        }
        let (tracks, start) = self.restorable(&session);
        if tracks.is_empty() {
            return;
        }
        let same_track = session
            .current
            .and_then(|c| session.queue.get(c))
            .is_some_and(|path| tracks.get(start).is_some_and(|t| &t.path == path));
        self.send(PlayerCommand::SetQueue {
            tracks,
            start,
            position_secs: if same_track {
                session.position_secs
            } else {
                0.0
            },
            play: false,
            shuffled: session.shuffle,
            repeat: Some(session.repeat),
        });
    }

    /// Persists the session if it changed since the last save. Called
    /// periodically (an installer upgrade may close the app abruptly) and
    /// on exit.
    pub fn save_session(&self, session: &SessionState) {
        let queue_changed = match self.saved_session.borrow().as_ref() {
            Some(saved) if saved == session => return,
            Some(saved) => saved.queue != session.queue,
            None => true,
        };
        match self
            .library
            .borrow_mut()
            .save_session(session, queue_changed)
        {
            Ok(()) => *self.saved_session.borrow_mut() = Some(session.clone()),
            Err(e) => log::warn!("cannot save session: {e}"),
        }
    }

    /// Title, artist and length of every indexed song (duplicate detection
    /// for imports).
    pub fn known_tracks(&self) -> Vec<KnownTrack> {
        match self.library.borrow().tracks() {
            Ok(tracks) => tracks
                .into_iter()
                .map(|track| KnownTrack {
                    path: track.path,
                    title: track.title,
                    artist: track.artist,
                    duration_secs: track.duration_ms.map(|ms| ms as f64 / 1000.0),
                })
                .collect(),
            Err(e) => {
                log::warn!("cannot list tracks: {e}");
                Vec::new()
            }
        }
    }

    /// Video ID -> file saved by earlier imports.
    pub fn imported_videos(&self) -> HashMap<String, PathBuf> {
        self.library.borrow().imported_videos().unwrap_or_else(|e| {
            log::warn!("cannot read imported videos: {e}");
            HashMap::new()
        })
    }

    /// Stores what an import produced: the files of its videos and, for a
    /// playlist link, the playlist in its original order.
    pub fn save_import(&self, playlist: Option<&ImportedPlaylist>, videos: &[(String, PathBuf)]) {
        let mut library = self.library.borrow_mut();
        if let Err(e) = library.remember_imported_videos(videos) {
            log::warn!("cannot remember imported videos: {e}");
        }
        if let Some(playlist) = playlist
            && let Err(e) =
                library.save_imported_playlist(&playlist.source, &playlist.name, &playlist.tracks)
        {
            log::warn!("cannot save playlist {}: {e}", playlist.name);
        }
        drop(library);
        self.reload_playlists();
        if matches!(
            *self.detail_source.borrow(),
            Some(DetailSource::Playlist(_))
        ) {
            self.refresh_detail();
        }
    }

    /// Makes sure `folder` is part of the library (adding it when no library
    /// folder contains it) and rescans.
    pub fn include_folder(&self, folder: &Path) {
        let added = {
            let mut config = self.config.borrow_mut();
            let covered = config
                .library
                .folders
                .iter()
                .any(|existing| folder.starts_with(existing));
            if !covered {
                config.library.folders.push(folder.to_path_buf());
            }
            !covered
        };
        if added {
            self.folders_changed();
        } else {
            self.request_scan();
        }
    }

    /// Plays files given on the command line.
    pub fn play_paths(&self, paths: &[PathBuf]) {
        let tracks = self.tracks_for_paths(paths);
        if !tracks.is_empty() {
            self.play(tracks, 0);
        }
    }

    // ----- callbacks -------------------------------------------------------

    fn wire_callbacks(self: &Rc<Self>, window: &AppWindow) {
        let state = window.global::<LibraryState>();
        let weak = Rc::downgrade(self);

        let w = weak.clone();
        state.on_play_from(move |kind, index| {
            call(&w, |b| b.play_from(kind, index));
        });
        let w = weak.clone();
        state.on_enqueue(move |kind, index, next| {
            call(&w, |b| b.enqueue(kind, index, next));
        });
        let w = weak.clone();
        state.on_open_album(move |index| call(&w, |b| b.open_album(index)));
        let w = weak.clone();
        state.on_open_artist(move |index| call(&w, |b| b.open_artist(index)));
        let w = weak.clone();
        state.on_play_album(move |index| call(&w, |b| b.play_album_at(index, false)));
        let w = weak.clone();
        state.on_open_recent_album(move |index| call(&w, |b| b.open_recent_album(index)));
        let w = weak.clone();
        state.on_play_recent_album(move |index| call(&w, |b| b.play_album_at(index, true)));
        let w = weak.clone();
        state.on_open_playlist(move |index| call(&w, |b| b.open_playlist(index)));
        let w = weak.clone();
        state.on_play_playlist(move |index| call(&w, |b| b.play_playlist(index)));
        let w = weak.clone();
        state.on_delete_playlist(move || call(&w, |b| b.delete_open_playlist()));
        let w = weak.clone();
        state.on_play_featured(move || call(&w, |b| b.play_featured()));
        let w = weak.clone();
        state.on_toggle_favorite(move |kind, index| {
            call(&w, |b| b.toggle_favorite_in(kind, index));
        });
        let w = weak.clone();
        window
            .global::<PlayerState>()
            .on_toggle_favorite_current(move || call(&w, |b| b.toggle_current_favorite()));
        let w = weak.clone();
        state.on_close_detail(move || call(&w, |b| b.close_detail()));
        let w = weak.clone();
        state.on_shuffle_detail(move || call(&w, |b| b.shuffle_detail()));
        let w = weak.clone();
        state.on_add_folder(move || call(&w, |b| b.add_folder()));
        let w = weak.clone();
        state.on_remove_folder(move |index| call(&w, |b| b.remove_folder(index)));
        let w = weak.clone();
        state.on_rescan(move || call(&w, |b| b.request_scan()));
        let w = weak.clone();
        state.on_set_watch(move |enabled| call(&w, |b| b.set_watch(enabled)));

        let w = weak.clone();
        window.on_search_edited(move |text| call(&w, |b| b.schedule_search(text.as_str())));
        let w = weak.clone();
        window
            .global::<PlayerState>()
            .on_add_files(move || call(&w, |b| b.pick_files()));
    }

    fn play_from(&self, kind: SongListKind, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let tracks = self.list_tracks(kind);
        if index < tracks.len() {
            self.play(tracks, index);
        }
    }

    fn enqueue(&self, kind: SongListKind, index: i32, next: bool) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(track) = self.list_record(kind, index) else {
            return;
        };
        let info = vec![self.library.borrow().track_info(&track)];
        self.send(if next {
            PlayerCommand::InsertNext(info)
        } else {
            PlayerCommand::Append(info)
        });
    }

    fn open_album(&self, index: i32) {
        if let Some(album) = album_at(&self.albums, index) {
            self.open_album_key(album.key);
        }
    }

    fn open_recent_album(&self, index: i32) {
        if let Some(album) = album_at(&self.recent, index) {
            self.open_album_key(album.key);
        }
    }

    fn open_album_key(&self, key: AlbumKey) {
        *self.detail_source.borrow_mut() = Some(DetailSource::Album(key));
        self.refresh_detail();
    }

    /// Plays an album from the album grid or the "Recently added" row.
    fn play_album_at(&self, index: i32, recent: bool) {
        let list = if recent { &self.recent } else { &self.albums };
        if let Some(album) = album_at(list, index) {
            self.play_album(&album.key);
        }
    }

    fn play_featured(&self) {
        let key = self.featured.borrow().clone();
        if let Some(key) = key {
            self.play_album(&key);
        }
    }

    fn play_album(&self, key: &AlbumKey) {
        let library = self.library.borrow();
        let tracks: Vec<TrackInfo> = library
            .album_tracks(key)
            .unwrap_or_default()
            .iter()
            .map(|record| library.track_info(record))
            .collect();
        drop(library);
        if !tracks.is_empty() {
            self.play(tracks, 0);
        }
    }

    // ----- playlists -------------------------------------------------------

    fn playlist_at(&self, index: i32) -> Option<PlaylistSummary> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.playlists.borrow().get(i).cloned())
    }

    fn open_playlist(&self, index: i32) {
        if let Some(playlist) = self.playlist_at(index) {
            *self.detail_source.borrow_mut() = Some(DetailSource::Playlist(playlist.id));
            self.refresh_detail();
        }
    }

    fn play_playlist(&self, index: i32) {
        let Some(playlist) = self.playlist_at(index) else {
            return;
        };
        let library = self.library.borrow();
        let tracks: Vec<TrackInfo> = library
            .playlist_tracks(playlist.id)
            .unwrap_or_default()
            .iter()
            .map(|record| library.track_info(record))
            .collect();
        drop(library);
        if !tracks.is_empty() {
            self.play(tracks, 0);
        }
    }

    fn delete_open_playlist(&self) {
        let Some(DetailSource::Playlist(id)) = self.detail_source.borrow().clone() else {
            return;
        };
        if let Err(e) = self.library.borrow().delete_playlist(id) {
            log::warn!("cannot delete playlist: {e}");
            return;
        }
        self.close_detail();
        self.reload_playlists();
    }

    fn reload_playlists(&self) {
        let playlists = self.library.borrow().playlists().unwrap_or_else(|e| {
            log::warn!("cannot load playlists: {e}");
            Vec::new()
        });
        self.playlists_model.set_items(
            playlists
                .iter()
                .map(|p| CardItem {
                    title: p.name.clone(),
                    subtitle: count_label(p.track_count, "song", "songs"),
                    detail: String::new(),
                    cover: p.cover.clone(),
                })
                .collect(),
        );
        *self.playlists.borrow_mut() = playlists;
    }

    // ----- favorites -------------------------------------------------------

    /// Called by the player bridge whenever the current track changes.
    pub fn on_track_changed(&self, track: Option<&TrackInfo>) {
        *self.current_path.borrow_mut() = track.map(|t| t.path.clone());
        self.sync_current_favorite();
    }

    fn toggle_favorite_in(&self, kind: SongListKind, index: i32) {
        let record = usize::try_from(index)
            .ok()
            .and_then(|i| self.list_record(kind, i));
        if let Some(record) = record {
            self.toggle_favorite(&record.path);
        }
    }

    fn toggle_current_favorite(&self) {
        let path = self.current_path.borrow().clone();
        if let Some(path) = path {
            self.toggle_favorite(&path);
        }
    }

    fn toggle_favorite(&self, path: &Path) {
        let favorite = !self.favorite_paths.borrow().contains(path);
        if let Err(e) = self.library.borrow().set_favorite(path, favorite) {
            log::warn!("cannot update favorite: {e}");
            return;
        }
        self.reload_favorites();
        // Update the heart in every visible list without rebuilding them.
        for (records, model) in [
            (&self.songs, &self.songs_model),
            (&self.search_results, &self.search_model),
            (&self.detail, &self.detail_model),
        ] {
            for (row, record) in records.borrow().iter().enumerate() {
                if record.path == path {
                    model.set_row_data(row, song_row(record, favorite));
                }
            }
        }
        self.sync_current_favorite();
    }

    fn reload_favorites(&self) {
        let favorites = self.library.borrow().favorite_tracks().unwrap_or_else(|e| {
            log::warn!("cannot load favorites: {e}");
            Vec::new()
        });
        *self.favorite_paths.borrow_mut() = favorites.iter().map(|t| t.path.clone()).collect();
        self.favorites_model.set_vec(
            favorites
                .iter()
                .map(|t| song_row(t, true))
                .collect::<Vec<_>>(),
        );
        self.favorite_cards.set_items(
            favorites
                .iter()
                .map(|t| CardItem {
                    title: t.title.clone(),
                    subtitle: or_unknown(&t.artist, UNKNOWN_ARTIST).to_owned(),
                    detail: String::new(),
                    cover: t.cover.clone(),
                })
                .collect(),
        );
        *self.favorites.borrow_mut() = favorites;
    }

    fn sync_current_favorite(&self) {
        let favorite = self
            .current_path
            .borrow()
            .as_ref()
            .is_some_and(|path| self.favorite_paths.borrow().contains(path));
        if let Some(window) = self.window.upgrade() {
            window.global::<PlayerState>().set_is_favorite(favorite);
        }
    }

    fn row(&self, track: &TrackRecord) -> SongRow {
        song_row(track, self.favorite_paths.borrow().contains(&track.path))
    }

    fn open_artist(&self, index: i32) {
        let Some(artist) = usize::try_from(index)
            .ok()
            .and_then(|i| self.artists.borrow().get(i).cloned())
        else {
            return;
        };
        *self.detail_source.borrow_mut() = Some(DetailSource::Artist(artist.name));
        self.refresh_detail();
    }

    fn close_detail(&self) {
        self.detail_source.borrow_mut().take();
        self.detail.borrow_mut().clear();
        self.detail_model.set_vec(Vec::new());
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            state.set_detail(DetailKind::None);
            state.set_detail_cover(slint::Image::default());
            state.set_detail_has_cover(false);
        }
    }

    fn shuffle_detail(&self) {
        let tracks = self.list_tracks(SongListKind::Detail);
        if tracks.is_empty() {
            return;
        }
        let start = pseudo_random(tracks.len());
        self.send(PlayerCommand::SetShuffle(true));
        self.play(tracks, start);
    }

    fn pick_files(&self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Add music")
            .add_filter("Audio", SUPPORTED_EXTENSIONS);
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        if let Some(files) = dialog.pick_files() {
            let tracks = self.tracks_for_paths(&files);
            if !tracks.is_empty() {
                self.send(PlayerCommand::Append(tracks));
            }
        }
    }

    fn add_folder(&self) {
        let mut dialog = rfd::FileDialog::new().set_title("Add music folder");
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        let Some(folder) = dialog.pick_folder() else {
            return;
        };
        {
            let mut config = self.config.borrow_mut();
            if config.library.folders.contains(&folder) {
                return;
            }
            config.library.folders.push(folder);
        }
        self.folders_changed();
    }

    fn remove_folder(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        {
            let mut config = self.config.borrow_mut();
            if index >= config.library.folders.len() {
                return;
            }
            config.library.folders.remove(index);
        }
        self.folders_changed();
    }

    fn set_watch(&self, enabled: bool) {
        self.config.borrow_mut().library.watch = enabled;
        self.save_config();
        if let Some(window) = self.window.upgrade() {
            window.global::<LibraryState>().set_watch_folders(enabled);
        }
        self.restart_watcher();
    }

    fn folders_changed(&self) {
        self.save_config();
        self.refresh_folders();
        self.restart_watcher();
        self.request_scan();
    }

    // ----- scanning --------------------------------------------------------

    fn request_scan(&self) {
        if self.scan.borrow().is_some() {
            self.rescan_pending.set(true);
            return;
        }
        let folders = self.config.borrow().library.folders.clone();
        let db_path = self.db_path.clone();
        let covers_dir = self.library.borrow().covers_dir().to_path_buf();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = cancel.clone();

        let spawned = std::thread::Builder::new()
            .name("library-scan".into())
            .spawn(move || {
                let started = Instant::now();
                let result = scanner::scan(
                    &db_path,
                    &covers_dir,
                    &folders,
                    &thread_cancel,
                    &mut |progress| {
                        let _ = slint::invoke_from_event_loop(move || {
                            with_library(|b| b.on_scan_progress(progress));
                        });
                    },
                )
                .map_err(|e| e.to_string());
                log::info!("scan finished in {:?}: {result:?}", started.elapsed());
                let _ = slint::invoke_from_event_loop(move || {
                    with_library(|b| b.on_scan_finished(result));
                });
            });

        match spawned {
            Ok(thread) => {
                *self.scan.borrow_mut() = Some(ScanJob {
                    cancel,
                    thread: Some(thread),
                });
                self.last_live_reload.set(Some(Instant::now()));
                if let Some(window) = self.window.upgrade() {
                    let state = window.global::<LibraryState>();
                    state.set_scanning(true);
                    state.set_scan_progress(-1.0);
                    state.set_scan_status("Looking for music…".into());
                }
            }
            Err(e) => log::warn!("cannot start library scan: {e}"),
        }
    }

    fn on_scan_progress(&self, progress: ScanProgress) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<LibraryState>();
        match progress.phase {
            ScanPhase::Discovering => {
                state.set_scan_progress(-1.0);
                state.set_scan_status("Looking for music…".into());
            }
            ScanPhase::Reading => {
                let fraction = if progress.total == 0 {
                    1.0
                } else {
                    progress.done as f32 / progress.total as f32
                };
                state.set_scan_progress(fraction);
                state.set_scan_status(
                    format!("Reading tags {} / {}", progress.done, progress.total).into(),
                );
            }
        }
        // Show songs as they arrive during long first scans.
        let due = self
            .last_live_reload
            .get()
            .is_none_or(|last| last.elapsed() >= LIVE_RELOAD_INTERVAL);
        if due && progress.phase == ScanPhase::Reading && progress.done > 0 {
            self.last_live_reload.set(Some(Instant::now()));
            self.reload();
        }
    }

    fn on_scan_finished(&self, result: Result<ScanReport, String>) {
        if let Some(mut job) = self.scan.borrow_mut().take()
            && let Some(thread) = job.thread.take()
        {
            let _ = thread.join();
        }
        self.cover_cache.borrow_mut().clear();
        self.reload();
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            state.set_scanning(false);
            let status = match &result {
                Ok(report) if report.cancelled => "Scan cancelled".to_owned(),
                Ok(_) => format!(
                    "{} in your library",
                    count_label(state.get_track_count().max(0) as u32, "song", "songs")
                ),
                Err(e) => format!("Scan failed: {e}"),
            };
            state.set_scan_status(status.into());
            if let Err(e) = &result {
                window
                    .global::<PlayerState>()
                    .set_error_message(format!("Library scan failed: {e}").into());
            }
        }
        if self.rescan_pending.replace(false) {
            self.request_scan();
        }
    }

    fn restart_watcher(&self) {
        self.watcher.borrow_mut().take();
        let config = self.config.borrow();
        if !config.library.watch || config.library.folders.is_empty() {
            return;
        }
        let watcher = LibraryWatcher::start(&config.library.folders, || {
            let _ = slint::invoke_from_event_loop(|| with_library(|b| b.request_scan()));
        });
        match watcher {
            Ok(watcher) => *self.watcher.borrow_mut() = Some(watcher),
            Err(e) => log::warn!("{e}"),
        }
    }

    // ----- data refresh ----------------------------------------------------

    fn reload(&self) {
        self.reload_favorites();
        self.reload_playlists();
        let library = self.library.borrow();
        match library.tracks() {
            Ok(tracks) => {
                self.songs_model
                    .set_vec(tracks.iter().map(|t| self.row(t)).collect::<Vec<_>>());
                *self.songs.borrow_mut() = tracks;
            }
            Err(e) => log::warn!("cannot load songs: {e}"),
        }
        match library.albums() {
            Ok(albums) => {
                self.albums_model
                    .set_items(albums.iter().map(CardItem::album).collect());
                *self.albums.borrow_mut() = albums;
            }
            Err(e) => log::warn!("cannot load albums: {e}"),
        }
        match library.recent_albums(RECENT_ALBUMS) {
            Ok(recent) => {
                self.recent_model
                    .set_items(recent.iter().map(CardItem::album).collect());
                *self.recent.borrow_mut() = recent;
            }
            Err(e) => log::warn!("cannot load recent albums: {e}"),
        }
        match library.artists() {
            Ok(artists) => {
                self.artists_model
                    .set_vec(artists.iter().map(artist_row).collect::<Vec<_>>());
                *self.artists.borrow_mut() = artists;
            }
            Err(e) => log::warn!("cannot load artists: {e}"),
        }
        drop(library);
        self.refresh_featured();

        if let Some(window) = self.window.upgrade() {
            let count = self.songs.borrow().len();
            window
                .global::<LibraryState>()
                .set_track_count(i32::try_from(count).unwrap_or(i32::MAX));
        }
        if self.detail_source.borrow().is_some() {
            self.refresh_detail();
        }
        if !self.search_query.borrow().is_empty() {
            self.run_search();
        }
    }

    /// Picks the album shown in the Home hero when nothing is playing: the
    /// most recently added album that has a cover.
    fn refresh_featured(&self) {
        let featured = {
            let recent = self.recent.borrow();
            recent
                .iter()
                .find(|album| album.cover.is_some())
                .or_else(|| recent.first())
                .cloned()
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<LibraryState>();
        match featured {
            Some(album) => {
                let mut parts =
                    vec![or_unknown(&album.key.album_artist, UNKNOWN_ARTIST).to_owned()];
                if let Some(year) = album.year {
                    parts.push(year.to_string());
                }
                parts.push(count_label(album.track_count, "song", "songs"));
                let image = album
                    .cover
                    .as_deref()
                    .and_then(|name| load_cover(&self.library.borrow().cover_path(name)));
                state.set_featured_title(or_unknown(&album.key.album, UNKNOWN_ALBUM).into());
                state.set_featured_subtitle(parts.join(" · ").into());
                state.set_featured_has_cover(image.is_some());
                state.set_featured_cover(image.unwrap_or_default());
                state.set_has_featured(true);
                *self.featured.borrow_mut() = Some(album.key);
            }
            None => {
                state.set_has_featured(false);
                *self.featured.borrow_mut() = None;
            }
        }
    }

    fn refresh_detail(&self) {
        let Some(source) = self.detail_source.borrow().clone() else {
            return;
        };
        let library = self.library.borrow();
        let (kind, title, tracks, cover) = match &source {
            DetailSource::Album(key) => {
                let tracks = library.album_tracks(key).unwrap_or_default();
                let cover = tracks
                    .iter()
                    .find_map(|t| t.cover.as_deref())
                    .map(|name| library.cover_path(name));
                (
                    DetailKind::Album,
                    or_unknown(&key.album, UNKNOWN_ALBUM).to_owned(),
                    tracks,
                    cover,
                )
            }
            DetailSource::Artist(name) => (
                DetailKind::Artist,
                or_unknown(name, UNKNOWN_ARTIST).to_owned(),
                library.artist_tracks(name).unwrap_or_default(),
                None,
            ),
            DetailSource::Playlist(id) => {
                let name = self
                    .playlists
                    .borrow()
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.name.clone());
                let Some(name) = name else {
                    // Deleted meanwhile.
                    drop(library);
                    self.close_detail();
                    return;
                };
                let tracks = library.playlist_tracks(*id).unwrap_or_default();
                let cover = tracks
                    .iter()
                    .find_map(|t| t.cover.as_deref())
                    .map(|name| library.cover_path(name));
                (DetailKind::Playlist, name, tracks, cover)
            }
        };
        drop(library);

        let total_ms: u64 = tracks.iter().filter_map(|t| t.duration_ms).sum();
        let mut subtitle_parts = Vec::new();
        match &source {
            DetailSource::Album(key) => {
                subtitle_parts.push(or_unknown(&key.album_artist, UNKNOWN_ARTIST).to_owned());
                if let Some(year) = tracks.iter().find_map(|t| t.year) {
                    subtitle_parts.push(year.to_string());
                }
            }
            DetailSource::Playlist(_) => subtitle_parts.push("Playlist".to_owned()),
            DetailSource::Artist(_) => {}
        }
        subtitle_parts.push(count_label(tracks.len() as u32, "song", "songs"));
        if total_ms > 0 {
            subtitle_parts.push(format_duration_ms(Some(total_ms)));
        }

        self.detail_model
            .set_vec(tracks.iter().map(|t| self.row(t)).collect::<Vec<_>>());
        *self.detail.borrow_mut() = tracks;

        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            let image = cover.as_deref().and_then(load_cover);
            state.set_detail_has_cover(image.is_some());
            state.set_detail_cover(image.unwrap_or_default());
            state.set_detail_title(title.into());
            state.set_detail_subtitle(subtitle_parts.join(" · ").into());
            state.set_detail(kind);
        }
    }

    fn refresh_folders(&self) {
        let rows: Vec<FolderRow> = self
            .config
            .borrow()
            .library
            .folders
            .iter()
            .map(|folder| FolderRow {
                path: folder.display().to_string().into(),
                available: folder.is_dir(),
            })
            .collect();
        self.folders_model.set_vec(rows);
    }

    fn schedule_search(&self, text: &str) {
        *self.search_query.borrow_mut() = text.trim().to_owned();
        if text.trim().is_empty() {
            self.search_timer.stop();
            self.search_results.borrow_mut().clear();
            self.search_model.set_vec(Vec::new());
            return;
        }
        self.search_timer
            .start(TimerMode::SingleShot, SEARCH_DEBOUNCE, || {
                with_library(|b| b.run_search());
            });
    }

    fn run_search(&self) {
        let query = self.search_query.borrow().clone();
        let results = self
            .library
            .borrow()
            .search(&query, SEARCH_LIMIT)
            .unwrap_or_else(|e| {
                log::warn!("search failed: {e}");
                Vec::new()
            });
        self.search_model
            .set_vec(results.iter().map(|t| self.row(t)).collect::<Vec<_>>());
        *self.search_results.borrow_mut() = results;
    }

    // ----- helpers ---------------------------------------------------------

    fn play(&self, tracks: Vec<TrackInfo>, start: usize) {
        self.send(PlayerCommand::SetQueue {
            tracks,
            start,
            position_secs: 0.0,
            play: true,
            shuffled: false,
            repeat: None,
        });
    }

    fn send(&self, command: PlayerCommand) {
        if self.commands.send(command).is_err() {
            log::warn!("player is not running");
        }
    }

    fn list_tracks(&self, kind: SongListKind) -> Vec<TrackInfo> {
        let library = self.library.borrow();
        let records = match kind {
            SongListKind::All => self.songs.borrow(),
            SongListKind::Search => self.search_results.borrow(),
            SongListKind::Detail => self.detail.borrow(),
            SongListKind::Favorites => self.favorites.borrow(),
        };
        records.iter().map(|r| library.track_info(r)).collect()
    }

    fn list_record(&self, kind: SongListKind, index: usize) -> Option<TrackRecord> {
        let records = match kind {
            SongListKind::All => self.songs.borrow(),
            SongListKind::Search => self.search_results.borrow(),
            SongListKind::Detail => self.detail.borrow(),
            SongListKind::Favorites => self.favorites.borrow(),
        };
        records.get(index).cloned()
    }

    fn resolve_tracks(&self, files: &[PathBuf]) -> Vec<TrackInfo> {
        let library = self.library.borrow();
        let known = library.tracks_by_paths(files).unwrap_or_default();
        files
            .iter()
            .filter(|path| path.is_file())
            .map(|path| match known.get(path) {
                Some(record) => library.track_info(record),
                None => TrackInfo::from_path(path.clone()),
            })
            .collect()
    }

    /// Saved queue minus files that no longer exist, with the start index
    /// adjusted accordingly.
    fn restorable(&self, session: &SessionState) -> (Vec<TrackInfo>, usize) {
        let existing: Vec<(usize, &PathBuf)> = session
            .queue
            .iter()
            .enumerate()
            .filter(|(_, path)| Path::new(path).is_file())
            .collect();
        let paths: Vec<PathBuf> = existing.iter().map(|(_, p)| (*p).clone()).collect();
        let tracks = self.resolve_tracks(&paths);
        let start = session
            .current
            .map(|current| existing.iter().filter(|(i, _)| *i < current).count())
            .unwrap_or(0)
            .min(tracks.len().saturating_sub(1));
        (tracks, start)
    }

    fn save_config(&self) {
        if let Err(e) = self.config.borrow().save(&self.config_path) {
            log::warn!("cannot save config: {e}");
        }
    }
}

/// Runs a bridge action through a weak reference.
fn call(weak: &Weak<LibraryBridge>, action: impl FnOnce(&LibraryBridge)) {
    if let Some(bridge) = weak.upgrade() {
        action(&bridge);
    }
}

fn song_row(track: &TrackRecord, favorite: bool) -> SongRow {
    SongRow {
        title: SharedString::from(track.title.as_str()),
        artist: or_unknown(&track.artist, UNKNOWN_ARTIST).into(),
        album: or_unknown(&track.album, UNKNOWN_ALBUM).into(),
        duration: format_duration_ms(track.duration_ms).into(),
        favorite,
    }
}

fn album_at(list: &RefCell<Vec<AlbumSummary>>, index: i32) -> Option<AlbumSummary> {
    usize::try_from(index)
        .ok()
        .and_then(|i| list.borrow().get(i).cloned())
}

fn artist_row(artist: &ArtistSummary) -> ArtistRow {
    let name = or_unknown(&artist.name, UNKNOWN_ARTIST);
    ArtistRow {
        name: name.into(),
        detail: format!(
            "{} · {}",
            count_label(artist.album_count, "album", "albums"),
            count_label(artist.track_count, "song", "songs")
        )
        .into(),
        initial: initial(name).into(),
    }
}

/// Small non-cryptographic random index (shuffle start).
fn pseudo_random(len: usize) -> usize {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize);
    if len == 0 { 0 } else { nanos % len }
}
