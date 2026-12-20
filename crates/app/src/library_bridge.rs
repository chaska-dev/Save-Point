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
use music_core::config::{AlbumlessSongs, CollectionView as ViewMode};
use music_core::files::collect_audio_files;
use music_core::importer::{ImportedPlaylist, KnownTrack};
use music_core::library::order::{apply_custom_order, move_item};
use music_core::library::scanner::{self, ScanPhase, ScanProgress, ScanReport};
use music_core::library::tags::{TextField, write_text_tag};
use music_core::library::watcher::LibraryWatcher;
use music_core::library::{
    AlbumKey, AlbumSummary, ArtistSummary, Library, PlaylistSummary, SessionState, TrackRecord,
};
use music_core::model::{SUPPORTED_EXTENSIONS, TrackInfo};
use music_core::playback::PlayerCommand;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::covers::{CardItem, CardModel, CoverCache, album_title, load_cover};
use crate::format::{
    UNKNOWN_ALBUM, UNKNOWN_ARTIST, count_label, format_duration_ms, initial, or_unknown,
};
use crate::i18n::{tr, trf};
use crate::{
    AlbumlessSongs as UiAlbumless, AppWindow, AppearanceState, ArtistRow, AssignKind, AssignState,
    CollectionView as UiView, DetailKind, FolderRow, ImportPhase, ImportState, LibraryState,
    PlayFrom, PlayerState, RenameState, SongListKind, SongRow, SongSort,
};

/// Pause after the last keystroke before searching.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

/// Maximum number of search results shown.
const SEARCH_LIMIT: usize = 300;

/// Albums shown in the "Recently added" row on Home.
const RECENT_ALBUMS: usize = 12;

/// Songs listed in the Home feature window.
const FEATURE_ROWS: usize = 5;

/// Session value naming the collection played last.
const LAST_COLLECTION_KEY: &str = "last_collection";
/// Session value naming where the queue playing now came from.
const PLAYING_FROM_KEY: &str = "playing_from";

/// Session value holding the order of the Songs view ("title:asc").
const SONG_SORT_KEY: &str = "songs_sort";
/// Session key of the order of playlist pages (one choice for every playlist).
const PLAYLIST_SORT_KEY: &str = "playlist_sort";

/// Largest image accepted as a playlist cover.
const MAX_COVER_FILE_BYTES: u64 = 40 * 1024 * 1024;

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

/// What the rename window is editing.
#[derive(Clone, Debug)]
enum RenameTarget {
    Song(PathBuf),
    Album(AlbumKey),
    Playlist(i64),
    /// Names a new playlist; the song (if any) goes in it right away.
    NewPlaylist(Option<PathBuf>),
}

/// Songs the assign window is moving, and the choices it shows now.
struct AssignJob {
    kind: AssignKind,
    tracks: Vec<TrackRecord>,
    /// Opened from an album page: that page follows the songs.
    from_detail: bool,
    /// Every album (with a name) or artist of the library.
    all: Vec<AssignChoice>,
    /// The choices matching the text typed, in the window's order.
    shown: Vec<usize>,
}

#[derive(Clone, Debug)]
enum AssignChoice {
    Album(AlbumSummary),
    Artist(ArtistSummary),
}

impl AssignChoice {
    fn name(&self) -> &str {
        match self {
            Self::Album(album) => &album.key.album,
            Self::Artist(artist) => &artist.name,
        }
    }

    fn card(&self) -> CardItem {
        match self {
            Self::Album(album) => CardItem::album(album, AlbumlessSongs::Unknown),
            Self::Artist(artist) => artist_card(artist),
        }
    }

    /// Matches `query` (lowercase) by name, or for albums by artist too.
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name().to_lowercase().contains(query)
            || matches!(self, Self::Album(album)
                if album.key.album_artist.to_lowercase().contains(query))
    }
}

/// A new name to write into a music file.
#[derive(Clone, Debug)]
struct TagWrite {
    path: PathBuf,
    field: TextField,
    value: String,
}

/// A collection of songs: what the album/artist/playlist page shows, and
/// what Home features as played last (re-queried after scans).
#[derive(Clone, Debug, PartialEq)]
enum DetailSource {
    Album(AlbumKey),
    Artist(String),
    /// Playlist ID.
    Playlist(i64),
}

impl DetailSource {
    /// Text form kept in the session (fields separated by U+001F).
    fn encode(&self) -> String {
        match self {
            Self::Album(key) => format!("album\u{1f}{}\u{1f}{}", key.album_artist, key.album),
            Self::Artist(name) => format!("artist\u{1f}{name}"),
            Self::Playlist(id) => format!("playlist\u{1f}{id}"),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        let mut fields = text.split('\u{1f}');
        match fields.next()? {
            "album" => Some(Self::Album(AlbumKey {
                album_artist: fields.next()?.to_owned(),
                album: fields.next()?.to_owned(),
            })),
            "artist" => Some(Self::Artist(fields.next()?.to_owned())),
            "playlist" => fields.next()?.parse().ok().map(Self::Playlist),
            _ => None,
        }
    }
}

/// Where the queue playing now came from, shown as "playing from".
#[derive(Debug, Clone, PartialEq)]
enum PlaySource {
    Collection(DetailSource),
    Songs,
    Favorites,
    Search,
    /// Files opened directly: nothing to name.
    Files,
}

impl PlaySource {
    /// Text form kept in the session.
    fn encode(&self) -> String {
        match self {
            Self::Collection(source) => source.encode(),
            Self::Songs => "songs".to_owned(),
            Self::Favorites => "favorites".to_owned(),
            Self::Search => "search".to_owned(),
            Self::Files => "files".to_owned(),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        match text {
            "songs" => Some(Self::Songs),
            "favorites" => Some(Self::Favorites),
            "search" => Some(Self::Search),
            "files" => Some(Self::Files),
            other => DetailSource::decode(other).map(Self::Collection),
        }
    }

    /// The source of a song list: a page or the Home feature window plays
    /// its collection.
    fn of_list(kind: SongListKind, collection: Option<DetailSource>) -> Self {
        match kind {
            SongListKind::All => Self::Songs,
            SongListKind::Favorites => Self::Favorites,
            SongListKind::Search => Self::Search,
            SongListKind::Detail | SongListKind::Feature => {
                collection.map_or(Self::Files, Self::Collection)
            }
        }
    }
}

/// Everything a page (or the Home feature window) shows about a collection.
struct CollectionView {
    kind: DetailKind,
    title: String,
    /// "Artist · 2001 · 12 songs · 45:10" and the like.
    details: Vec<String>,
    tracks: Vec<TrackRecord>,
    cover: Option<PathBuf>,
    custom_cover: bool,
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
    /// Order of the Songs view and whether it is reversed.
    song_sort: Cell<(SongSort, bool)>,
    /// The user's own order of the Songs view (paths, first song first).
    song_order: RefCell<Vec<PathBuf>>,
    /// Order of playlist pages; `Custom` is the playlist's own order.
    playlist_sort: Cell<(SongSort, bool)>,
    /// What the rename window is editing, while it is open.
    rename_target: RefCell<Option<RenameTarget>>,
    assign: RefCell<Option<AssignJob>>,
    assign_model: Rc<CardModel>,
    /// New names for the song that is playing: its file is written once
    /// another song plays (or the app closes), not under the decoder.
    pending_tags: RefCell<Vec<TagWrite>>,
    albums: RefCell<Vec<AlbumSummary>>,
    albums_model: Rc<CardModel>,
    recent: RefCell<Vec<AlbumSummary>>,
    /// Home shelf: playlists, then recently added albums.
    shelf: RefCell<Vec<DetailSource>>,
    shelf_model: Rc<CardModel>,
    /// Collection the user played last (persisted in the session).
    last_played: RefCell<Option<DetailSource>>,
    /// Where the queue playing now came from (persisted in the session).
    playing_from: RefCell<Option<PlaySource>>,
    /// Collection shown in the Home feature window and its songs.
    feature_source: RefCell<Option<DetailSource>>,
    feature: RefCell<Vec<TrackRecord>>,
    feature_model: Rc<VecModel<SongRow>>,
    favorites: RefCell<Vec<TrackRecord>>,
    favorites_model: Rc<VecModel<SongRow>>,
    favorite_cards: Rc<CardModel>,
    favorite_paths: RefCell<HashSet<PathBuf>>,
    current_path: RefCell<Option<PathBuf>>,
    /// Last session written to disk (skips redundant periodic saves).
    saved_session: RefCell<Option<SessionState>>,
    artists: RefCell<Vec<ArtistSummary>>,
    artists_model: Rc<VecModel<ArtistRow>>,
    artist_cards: Rc<CardModel>,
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
            song_sort: Cell::new((SongSort::Title, false)),
            playlist_sort: Cell::new((SongSort::Custom, false)),
            rename_target: RefCell::new(None),
            assign: RefCell::new(None),
            assign_model: card_model(),
            pending_tags: RefCell::new(Vec::new()),
            song_order: RefCell::new(Vec::new()),
            albums: RefCell::new(Vec::new()),
            albums_model: card_model(),
            recent: RefCell::new(Vec::new()),
            shelf: RefCell::new(Vec::new()),
            shelf_model: card_model(),
            last_played: RefCell::new(None),
            playing_from: RefCell::new(None),
            feature_source: RefCell::new(None),
            feature: RefCell::new(Vec::new()),
            feature_model: Rc::new(VecModel::default()),
            favorites: RefCell::new(Vec::new()),
            favorites_model: Rc::new(VecModel::default()),
            favorite_cards: card_model(),
            favorite_paths: RefCell::new(HashSet::new()),
            current_path: RefCell::new(None),
            saved_session: RefCell::new(None),
            artists: RefCell::new(Vec::new()),
            artists_model: Rc::new(VecModel::default()),
            artist_cards: card_model(),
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
        state.set_home_shelf(ModelRc::from(bridge.shelf_model.clone()));
        state.set_favorites(ModelRc::from(bridge.favorites_model.clone()));
        state.set_favorite_cards(ModelRc::from(bridge.favorite_cards.clone()));
        state.set_artists(ModelRc::from(bridge.artists_model.clone()));
        state.set_artist_cards(ModelRc::from(bridge.artist_cards.clone()));
        window
            .global::<AssignState>()
            .set_options(ModelRc::from(bridge.assign_model.clone()));
        state.set_playlists(ModelRc::from(bridge.playlists_model.clone()));
        state.set_search_results(ModelRc::from(bridge.search_model.clone()));
        state.set_detail_tracks(ModelRc::from(bridge.detail_model.clone()));
        state.set_feature_tracks(ModelRc::from(bridge.feature_model.clone()));
        state.set_folders(ModelRc::from(bridge.folders_model.clone()));
        state.set_watch_folders(bridge.config.borrow().library.watch);
        state.set_album_view(ui_view(bridge.config.borrow().library.album_view));
        state.set_albumless(ui_albumless(bridge.config.borrow().library.albumless));
        state.set_artist_view(ui_view(bridge.config.borrow().library.artist_view));
        state.set_app_version(env!("CARGO_PKG_VERSION").into());

        bridge.wire_callbacks(window);
        LIBRARY.with(|cell| *cell.borrow_mut() = Some(bridge.clone()));
        let last = bridge
            .library
            .borrow()
            .session_value(LAST_COLLECTION_KEY)
            .unwrap_or_else(|e| {
                log::warn!("cannot read the last collection: {e}");
                None
            });
        *bridge.last_played.borrow_mut() = last.as_deref().and_then(DetailSource::decode);
        let from = bridge
            .library
            .borrow()
            .session_value(PLAYING_FROM_KEY)
            .ok()
            .flatten();
        *bridge.playing_from.borrow_mut() = from.as_deref().and_then(PlaySource::decode);
        let sort = bridge
            .library
            .borrow()
            .session_value(SONG_SORT_KEY)
            .ok()
            .flatten()
            .and_then(|text| decode_sort(&text))
            .unwrap_or((SongSort::Title, false));
        bridge.song_sort.set(sort);
        *bridge.song_order.borrow_mut() =
            bridge.library.borrow().song_order().unwrap_or_else(|e| {
                log::warn!("cannot read the custom song order: {e}");
                Vec::new()
            });
        state.set_song_sort(sort.0);
        state.set_song_sort_descending(sort.1);
        let playlist_sort = bridge
            .library
            .borrow()
            .session_value(PLAYLIST_SORT_KEY)
            .ok()
            .flatten()
            .and_then(|text| decode_sort(&text))
            .unwrap_or((SongSort::Custom, false));
        bridge.playlist_sort.set(playlist_sort);
        state.set_playlist_sort(playlist_sort.0);
        state.set_playlist_sort_descending(playlist_sort.1);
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
        self.show_playing_from();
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
    /// Saves what an import brought in. Returns the playlist's name as
    /// stored, which a refresh keeps from before.
    pub fn save_import(
        &self,
        playlist: Option<&ImportedPlaylist>,
        videos: &[(String, PathBuf)],
    ) -> Option<String> {
        let mut library = self.library.borrow_mut();
        if let Err(e) = library.remember_imported_videos(videos) {
            log::warn!("cannot remember imported videos: {e}");
        }
        let saved = playlist.and_then(|playlist| {
            library
                .save_imported_playlist(&playlist.source, &playlist.name, &playlist.tracks)
                .map_err(|e| log::warn!("cannot save playlist {}: {e}", playlist.name))
                .ok()
        });
        drop(library);
        self.reload_playlists();
        let name = saved.and_then(|id| {
            self.playlists
                .borrow()
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone())
        });
        self.refresh_feature();
        if matches!(
            *self.detail_source.borrow(),
            Some(DetailSource::Playlist(_))
        ) {
            self.refresh_detail();
        }
        name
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
            self.play(tracks, 0, PlaySource::Files);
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
        state.on_play_album(move |index| call(&w, |b| b.play_album_at(index)));
        let w = weak.clone();
        state.on_open_shelf(move |index| call(&w, |b| b.open_shelf(index)));
        let w = weak.clone();
        state.on_play_shelf(move |index| call(&w, |b| b.play_shelf(index)));
        let w = weak.clone();
        state.on_open_playlist(move |index| call(&w, |b| b.open_playlist(index)));
        let w = weak.clone();
        state.on_play_playlist(move |index| call(&w, |b| b.play_playlist(index)));
        let w = weak.clone();
        state.on_delete_playlist(move || call(&w, |b| b.delete_open_playlist()));
        let w = weak.clone();
        state.on_shuffle_feature(move || call(&w, |b| b.shuffle_feature()));
        let w = weak.clone();
        state.on_sort_songs(move |sort, descending| call(&w, |b| b.sort_songs(sort, descending)));
        let w = weak.clone();
        state.on_move_song(move |from, to| call(&w, |b| b.move_song(from, to)));
        let w = weak.clone();
        state.on_sort_playlist(move |sort, descending| {
            call(&w, |b| b.sort_playlist(sort, descending));
        });
        let w = weak.clone();
        state.on_move_playlist_song(move |from, to| call(&w, |b| b.move_playlist_song(from, to)));
        let w = weak.clone();
        state.on_rename_song(move |kind, index| call(&w, |b| b.rename_song(kind, index)));
        let w = weak.clone();
        state.on_rename_detail(move || call(&w, |b| b.rename_detail()));
        let w = weak.clone();
        state.on_add_to_playlist(move |kind, index, playlist| {
            call(&w, |b| b.add_to_playlist(kind, index, playlist));
        });
        let w = weak.clone();
        state.on_add_to_new_playlist(move |kind, index| {
            call(&w, |b| b.add_to_new_playlist(kind, index));
        });
        let w = weak.clone();
        state.on_new_playlist(move || call(&w, |b| b.new_playlist()));
        let assign = window.global::<AssignState>();
        let w = weak.clone();
        assign.on_start_song(move |list, index, kind| {
            call(&w, |b| b.assign_song(list, index, kind));
        });
        let w = weak.clone();
        assign.on_start_detail(move |kind| call(&w, |b| b.assign_detail(kind)));
        let w = weak.clone();
        assign.on_edited(move |text| call(&w, |b| b.filter_assign(text.as_str())));
        let w = weak.clone();
        assign.on_pick(move |index| call(&w, |b| b.pick_assign(index)));
        let w = weak.clone();
        assign.on_create(move |text| call(&w, |b| b.create_assign(text.as_str())));
        let w = weak.clone();
        assign.on_cancel(move || call(&w, |b| b.close_assign()));
        let rename = window.global::<RenameState>();
        let w = weak.clone();
        rename.on_commit(move |text| call(&w, |b| b.commit_rename(text.as_str())));
        let w = weak.clone();
        rename.on_cancel(move || call(&w, |b| b.close_rename()));
        let w = weak.clone();
        state.on_shuffle_all(move || call(&w, |b| b.shuffle_all()));
        let w = weak.clone();
        state.on_open_feature(move || call(&w, |b| b.open_feature()));
        let w = weak.clone();
        state.on_pick_playlist_cover(move || call(&w, |b| b.pick_playlist_cover()));
        let w = weak.clone();
        state.on_reset_playlist_cover(move || call(&w, |b| b.reset_playlist_cover()));
        let w = weak.clone();
        state.on_refresh_playlist(move || call(&w, |b| b.refresh_playlist()));
        let w = weak.clone();
        state.on_open_detail_link(move || {
            call(&w, |b| {
                if let Some(link) = b.detail_playlist_link() {
                    crate::update_bridge::open_url(&link);
                }
            });
        });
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
        state.on_set_albumless(move |choice| call(&w, |b| b.set_albumless(choice)));
        let w = weak.clone();
        state.on_set_album_view(move |view| call(&w, |b| b.set_album_view(view)));
        let w = weak.clone();
        state.on_set_artist_view(move |view| call(&w, |b| b.set_artist_view(view)));
        let w = weak.clone();
        window
            .global::<AppearanceState>()
            .on_language_applied(move || call(&w, |b| b.relabel()));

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
            let collection = match kind {
                SongListKind::Detail => self.detail_source.borrow().clone(),
                SongListKind::Feature => self.feature_source.borrow().clone(),
                _ => None,
            };
            self.remember_played(collection.clone());
            self.play(tracks, index, PlaySource::of_list(kind, collection));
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
        self.show_notice(tr("Added to queue").to_owned());
    }

    /// Shows a short confirmation that closes by itself.
    fn show_notice(&self, message: String) {
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<PlayerState>();
            state.set_notice(message.into());
            state.set_notice_serial(state.get_notice_serial().wrapping_add(1));
        }
    }

    /// Adds a song of a list to the end of playlist number `playlist`.
    fn add_to_playlist(&self, kind: SongListKind, index: i32, playlist: i32) {
        let record = usize::try_from(index)
            .ok()
            .and_then(|i| self.list_record(kind, i));
        let (Some(record), Some(target)) = (record, self.playlist_at(playlist)) else {
            return;
        };
        self.add_song_to_playlist(&record.path, target.id, &target.name);
    }

    fn add_song_to_playlist(&self, path: &Path, id: i64, name: &str) {
        if let Err(e) = self.library.borrow().add_to_playlist(id, path) {
            log::warn!("cannot add {} to playlist {id}: {e}", path.display());
            return;
        }
        self.reload_playlists();
        if self.detail_source.borrow().as_ref() == Some(&DetailSource::Playlist(id)) {
            self.refresh_detail();
        }
        self.show_notice(trf("Added to {}", &[&name]));
    }

    fn add_to_new_playlist(&self, kind: SongListKind, index: i32) {
        let record = usize::try_from(index)
            .ok()
            .and_then(|i| self.list_record(kind, i));
        if let Some(record) = record {
            self.open_rename(
                RenameTarget::NewPlaylist(Some(record.path)),
                tr("New playlist"),
                "",
            );
        }
    }

    fn new_playlist(&self) {
        self.open_rename(RenameTarget::NewPlaylist(None), tr("New playlist"), "");
    }

    fn open_album(&self, index: i32) {
        if let Some(album) = album_at(&self.albums, index) {
            self.open_album_key(album.key);
        }
    }

    fn shelf_at(&self, index: i32) -> Option<DetailSource> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.shelf.borrow().get(i).cloned())
    }

    fn open_shelf(&self, index: i32) {
        if let Some(source) = self.shelf_at(index) {
            *self.detail_source.borrow_mut() = Some(source);
            self.refresh_detail();
        }
    }

    fn play_shelf(&self, index: i32) {
        match self.shelf_at(index) {
            Some(DetailSource::Album(key)) => self.play_album(&key),
            Some(DetailSource::Playlist(id)) => self.play_playlist_id(id),
            Some(DetailSource::Artist(_)) | None => {}
        }
    }

    /// Playlists first, then the recently added albums.
    fn rebuild_shelf(&self) {
        let mut sources = Vec::new();
        let mut cards = Vec::new();
        for playlist in self.playlists.borrow().iter() {
            sources.push(DetailSource::Playlist(playlist.id));
            cards.push(playlist_card(playlist));
        }
        for album in self.recent.borrow().iter() {
            sources.push(DetailSource::Album(album.key.clone()));
            cards.push(CardItem::album(album, self.albumless()));
        }
        self.shelf_model.set_items(cards);
        *self.shelf.borrow_mut() = sources;
    }

    fn open_album_key(&self, key: AlbumKey) {
        *self.detail_source.borrow_mut() = Some(DetailSource::Album(key));
        self.refresh_detail();
    }

    /// Plays an album from the album grid.
    fn play_album_at(&self, index: i32) {
        if let Some(album) = album_at(&self.albums, index) {
            self.play_album(&album.key);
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
            self.remember_played(Some(DetailSource::Album(key.clone())));
            self.play(
                tracks,
                0,
                PlaySource::Collection(DetailSource::Album(key.clone())),
            );
        }
    }

    // ----- Songs view ------------------------------------------------------

    fn sort_songs(&self, sort: SongSort, descending: bool) {
        // The user's order has no direction.
        let descending = descending && sort != SongSort::Custom;
        if sort == SongSort::Custom && self.song_order.borrow().is_empty() {
            // First time: start from the order on screen.
            self.save_song_order();
        }
        self.set_song_sort(sort, descending);
        let songs = std::mem::take(&mut *self.songs.borrow_mut());
        let songs = self.order_songs(songs);
        self.songs_model
            .set_vec(songs.iter().map(|t| self.row(t)).collect::<Vec<_>>());
        *self.songs.borrow_mut() = songs;
    }

    /// Moves a song of the Songs view so it ends up at row `to`. The view
    /// switches to the user's order, starting from the order on screen.
    fn move_song(&self, from: i32, to: i32) {
        let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
            return;
        };
        if !move_item(&mut self.songs.borrow_mut(), from, to) {
            return;
        }
        let row = self.songs_model.remove(from);
        self.songs_model.insert(to, row);
        self.save_song_order();
        if self.song_sort.get().0 != SongSort::Custom {
            self.set_song_sort(SongSort::Custom, false);
        }
    }

    /// Keeps the order of the Songs view as the user's order.
    fn save_song_order(&self) {
        let paths: Vec<PathBuf> = self.songs.borrow().iter().map(|t| t.path.clone()).collect();
        if let Err(e) = self.library.borrow_mut().set_song_order(&paths) {
            log::warn!("cannot save the custom song order: {e}");
        }
        *self.song_order.borrow_mut() = paths;
    }

    /// Remembers the order of the Songs view and shows it in the sort menu.
    fn set_song_sort(&self, sort: SongSort, descending: bool) {
        self.song_sort.set((sort, descending));
        if let Err(e) = self
            .library
            .borrow()
            .set_session_value(SONG_SORT_KEY, &encode_sort(sort, descending))
        {
            log::warn!("cannot save the song order: {e}");
        }
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            state.set_song_sort(sort);
            state.set_song_sort_descending(descending);
        }
    }

    /// Puts songs in the order the Songs view uses now.
    fn order_songs(&self, mut tracks: Vec<TrackRecord>) -> Vec<TrackRecord> {
        let (sort, descending) = self.song_sort.get();
        if sort == SongSort::Custom {
            return apply_custom_order(tracks, &self.song_order.borrow());
        }
        sort_tracks(&mut tracks, sort, descending);
        tracks
    }

    fn shuffle_all(&self) {
        let tracks = self.list_tracks(SongListKind::All);
        if tracks.is_empty() {
            return;
        }
        let start = pseudo_random(tracks.len());
        self.shuffle(tracks, start, PlaySource::Songs);
    }

    // ----- Home feature window ---------------------------------------------

    /// Remembers the collection that started playing and features it on Home.
    fn remember_played(&self, source: Option<DetailSource>) {
        let Some(source) = source else {
            return;
        };
        if self.last_played.borrow().as_ref() == Some(&source) {
            return;
        }
        if let Err(e) = self
            .library
            .borrow()
            .set_session_value(LAST_COLLECTION_KEY, &source.encode())
        {
            log::warn!("cannot save the last collection: {e}");
        }
        *self.last_played.borrow_mut() = Some(source);
        self.refresh_feature();
    }

    fn shuffle_feature(&self) {
        let tracks = self.list_tracks(SongListKind::Feature);
        if tracks.is_empty() {
            return;
        }
        let start = pseudo_random(tracks.len());
        let source = self.feature_source.borrow().clone();
        self.remember_played(source.clone());
        self.shuffle(
            tracks,
            start,
            PlaySource::of_list(SongListKind::Feature, source),
        );
    }

    fn open_feature(&self) {
        let source = self.feature_source.borrow().clone();
        if let Some(source) = source {
            *self.detail_source.borrow_mut() = Some(source);
            self.refresh_detail();
        }
    }

    /// Features the collection played last; without one (or when it is
    /// gone), the newest playlist, else the newest album with a cover.
    fn refresh_feature(&self) {
        let last = self.last_played.borrow().clone();
        let fallback = || {
            let playlist = self
                .playlists
                .borrow()
                .first()
                .map(|p| DetailSource::Playlist(p.id));
            playlist.or_else(|| {
                let recent = self.recent.borrow();
                recent
                    .iter()
                    .find(|album| album.cover.is_some())
                    .or_else(|| recent.first())
                    .map(|album| DetailSource::Album(album.key.clone()))
            })
        };
        let from_history = last
            .as_ref()
            .and_then(|source| self.collection(source).map(|view| (source.clone(), view)))
            .filter(|(_, view)| !view.tracks.is_empty());
        let (source, view, played_last) = match from_history {
            Some((source, view)) => (Some(source), Some(view), true),
            None => {
                let source = fallback();
                let view = source.as_ref().and_then(|s| self.collection(s));
                (source, view, false)
            }
        };

        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<LibraryState>();
        match (source, view) {
            (Some(source), Some(view)) => {
                let mut details = Vec::new();
                if played_last {
                    details.push(tr("Played last").to_owned());
                }
                details.extend(view.details);
                let image = view.cover.as_deref().and_then(load_cover);
                state.set_feature_title(view.title.into());
                state.set_feature_subtitle(details.join(" · ").into());
                state.set_feature_has_cover(image.is_some());
                state.set_feature_cover(image.unwrap_or_default());
                state.set_feature_track_count(i32::try_from(view.tracks.len()).unwrap_or(i32::MAX));
                self.feature_model.set_vec(
                    view.tracks
                        .iter()
                        .take(FEATURE_ROWS)
                        .map(|t| self.row(t))
                        .collect::<Vec<_>>(),
                );
                *self.feature.borrow_mut() = view.tracks;
                *self.feature_source.borrow_mut() = Some(source);
                state.set_has_feature(true);
            }
            _ => {
                self.feature_model.set_vec(Vec::new());
                self.feature.borrow_mut().clear();
                *self.feature_source.borrow_mut() = None;
                state.set_feature_track_count(0);
                state.set_has_feature(false);
            }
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

    /// The YouTube link of the playlist shown, when it was imported.
    fn detail_playlist_link(&self) -> Option<String> {
        let Some(DetailSource::Playlist(id)) = *self.detail_source.borrow() else {
            return None;
        };
        let source = self
            .library
            .borrow()
            .playlist_source(id)
            .unwrap_or_else(|e| {
                log::warn!("cannot read where playlist {id} came from: {e}");
                None
            })?;
        Some(playlist_link(&source))
    }

    /// Imports the playlist shown again from YouTube: new songs are
    /// downloaded, songs already there are skipped, and the order follows
    /// YouTube. The playlist's page shows the progress (so does Import).
    fn refresh_playlist(&self) {
        let Some(link) = self.detail_playlist_link() else {
            return;
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let import = window.global::<ImportState>();
        if matches!(
            import.get_phase(),
            ImportPhase::Listing | ImportPhase::Downloading
        ) {
            self.show_notice(tr("An import is already running.").to_owned());
            return;
        }
        window
            .global::<LibraryState>()
            .set_refreshing_link(link.as_str().into());
        import.set_url(link.as_str().into());
        import.invoke_start(link.into());
    }

    fn play_playlist(&self, index: i32) {
        if let Some(playlist) = self.playlist_at(index) {
            self.play_playlist_id(playlist.id);
        }
    }

    fn play_playlist_id(&self, id: i64) {
        let library = self.library.borrow();
        let tracks: Vec<TrackInfo> = library
            .playlist_tracks(id)
            .unwrap_or_default()
            .iter()
            .map(|record| library.track_info(record))
            .collect();
        drop(library);
        if !tracks.is_empty() {
            self.remember_played(Some(DetailSource::Playlist(id)));
            self.play(
                tracks,
                0,
                PlaySource::Collection(DetailSource::Playlist(id)),
            );
        }
    }

    /// Asks for an image and makes it the cover of the playlist shown.
    fn pick_playlist_cover(&self) {
        let Some(DetailSource::Playlist(id)) = self.detail_source.borrow().clone() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title(tr("Choose a cover"))
            .add_filter(tr("Images"), &["png", "jpg", "jpeg"]);
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        let Some(file) = dialog.pick_file() else {
            return;
        };
        let result = read_image_file(&file).and_then(|data| {
            self.library
                .borrow()
                .set_playlist_cover(id, &data)
                .map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            log::warn!("cannot use {} as a cover: {e}", file.display());
            self.show_error(trf("That image can't be used as a cover: {}", &[&e]));
            return;
        }
        self.playlist_cover_changed(id);
    }

    fn reset_playlist_cover(&self) {
        let Some(DetailSource::Playlist(id)) = self.detail_source.borrow().clone() else {
            return;
        };
        if let Err(e) = self.library.borrow().clear_playlist_cover(id) {
            log::warn!("cannot reset playlist cover: {e}");
            return;
        }
        self.playlist_cover_changed(id);
    }

    fn playlist_cover_changed(&self, id: i64) {
        self.reload_playlists();
        self.refresh_detail();
        if self.feature_source.borrow().as_ref() == Some(&DetailSource::Playlist(id)) {
            self.refresh_feature();
        }
    }

    fn show_error(&self, message: String) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<PlayerState>()
                .set_error_message(message.into());
        }
    }

    /// Orders every playlist page, and shows the open one again.
    fn sort_playlist(&self, sort: SongSort, descending: bool) {
        // The playlist's own order has no direction.
        let descending = descending && sort != SongSort::Custom;
        self.set_playlist_sort(sort, descending);
        self.refresh_detail();
    }

    /// Moves a song of the open playlist so it ends up at row `to`, and
    /// keeps the result as the playlist's order. A sorted page switches to
    /// the playlist's order, starting from the order on screen.
    fn move_playlist_song(&self, from: i32, to: i32) {
        let Some(DetailSource::Playlist(id)) = self.detail_source.borrow().clone() else {
            return;
        };
        let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
            return;
        };
        if !move_item(&mut self.detail.borrow_mut(), from, to) {
            return;
        }
        let row = self.detail_model.remove(from);
        self.detail_model.insert(to, row);
        let paths: Vec<PathBuf> = self
            .detail
            .borrow()
            .iter()
            .map(|t| t.path.clone())
            .collect();
        if let Err(e) = self.library.borrow_mut().set_playlist_order(id, &paths) {
            log::warn!("cannot save the playlist order: {e}");
        }
        if self.playlist_sort.get().0 != SongSort::Custom {
            self.set_playlist_sort(SongSort::Custom, false);
        }
        // The card shows the first song's cover.
        self.reload_playlists();
    }

    fn set_playlist_sort(&self, sort: SongSort, descending: bool) {
        self.playlist_sort.set((sort, descending));
        if let Err(e) = self
            .library
            .borrow()
            .set_session_value(PLAYLIST_SORT_KEY, &encode_sort(sort, descending))
        {
            log::warn!("cannot save the playlist order: {e}");
        }
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            state.set_playlist_sort(sort);
            state.set_playlist_sort_descending(descending);
        }
    }

    // ----- renaming ----------------------------------------------------------

    fn rename_song(&self, kind: SongListKind, index: i32) {
        let record = usize::try_from(index)
            .ok()
            .and_then(|i| self.list_record(kind, i));
        if let Some(record) = record {
            self.open_rename(
                RenameTarget::Song(record.path),
                tr("Rename song"),
                &record.title,
            );
        }
    }

    /// Renames the album or playlist shown in the detail page.
    fn rename_detail(&self) {
        let source = self.detail_source.borrow().clone();
        match source {
            Some(DetailSource::Album(key)) => {
                let name = key.album.clone();
                self.open_rename(RenameTarget::Album(key), tr("Rename album"), &name);
            }
            Some(DetailSource::Playlist(id)) => {
                let name = self
                    .playlists
                    .borrow()
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                self.open_rename(RenameTarget::Playlist(id), tr("Rename playlist"), &name);
            }
            _ => {}
        }
    }

    fn open_rename(&self, target: RenameTarget, heading: &str, value: &str) {
        *self.rename_target.borrow_mut() = Some(target);
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<RenameState>();
            state.set_heading(heading.into());
            state.set_value(value.into());
            state.set_open(true);
        }
    }

    fn close_rename(&self) {
        self.rename_target.borrow_mut().take();
        if let Some(window) = self.window.upgrade() {
            window.global::<RenameState>().set_open(false);
        }
    }

    /// Applies a new name: the index changes at once, the music files are
    /// written on a worker thread (song and album names live in the files,
    /// so every player sees them; playlist names live only in the index).
    fn commit_rename(&self, text: &str) {
        let target = self.rename_target.borrow_mut().take();
        self.close_rename();
        let name = text.trim();
        let Some(target) = target else {
            return;
        };
        if name.is_empty() {
            return;
        }
        match target {
            RenameTarget::Song(path) => {
                if let Err(e) = self.library.borrow().set_track_title(&path, name) {
                    log::warn!("cannot rename {}: {e}", path.display());
                    return;
                }
                self.reload();
                self.write_tags(vec![TagWrite {
                    path,
                    field: TextField::Title,
                    value: name.to_owned(),
                }]);
            }
            RenameTarget::Album(key) => {
                if key.album == name {
                    return;
                }
                let paths = match self.library.borrow().set_album_name(&key, name) {
                    Ok(paths) => paths,
                    Err(e) => {
                        log::warn!("cannot rename album {}: {e}", key.album);
                        return;
                    }
                };
                let renamed = DetailSource::Album(AlbumKey {
                    album_artist: key.album_artist.clone(),
                    album: name.to_owned(),
                });
                let old = DetailSource::Album(key);
                if self.detail_source.borrow().as_ref() == Some(&old) {
                    *self.detail_source.borrow_mut() = Some(renamed.clone());
                }
                if self.last_played.borrow().as_ref() == Some(&old) {
                    self.last_played.borrow_mut().take();
                    self.remember_played(Some(renamed));
                }
                self.reload();
                self.write_tags(
                    paths
                        .into_iter()
                        .map(|path| TagWrite {
                            path,
                            field: TextField::Album,
                            value: name.to_owned(),
                        })
                        .collect(),
                );
            }
            RenameTarget::NewPlaylist(song) => {
                let id = match self.library.borrow().create_playlist(name) {
                    Ok(id) => id,
                    Err(e) => {
                        log::warn!("cannot create playlist {name}: {e}");
                        return;
                    }
                };
                match song {
                    Some(path) => self.add_song_to_playlist(&path, id, name),
                    None => {
                        self.reload_playlists();
                        // Made from the Playlists view: open it to fill it.
                        *self.detail_source.borrow_mut() = Some(DetailSource::Playlist(id));
                        self.refresh_detail();
                        self.show_notice(trf("Playlist {} created", &[&name]));
                    }
                }
            }
            RenameTarget::Playlist(id) => {
                if let Err(e) = self.library.borrow().rename_playlist(id, name) {
                    log::warn!("cannot rename playlist {id}: {e}");
                    return;
                }
                self.reload_playlists();
                self.refresh_detail();
                self.refresh_feature();
            }
        }
    }

    // ----- move to an album / change artist --------------------------------

    fn assign_song(&self, list: SongListKind, index: i32, kind: AssignKind) {
        let record = usize::try_from(index)
            .ok()
            .and_then(|i| self.list_record(list, i));
        if let Some(record) = record {
            let subject = if record.artist.is_empty() {
                record.title.clone()
            } else {
                format!("{} · {}", record.title, record.artist)
            };
            self.open_assign(kind, vec![record], false, subject);
        }
    }

    /// Every song of the album page at once.
    fn assign_detail(&self, kind: AssignKind) {
        let tracks = self.detail.borrow().clone();
        if tracks.is_empty() {
            return;
        }
        let title = self
            .window
            .upgrade()
            .map(|w| w.global::<LibraryState>().get_detail_title().to_string())
            .unwrap_or_default();
        let count = count_label(tracks.len() as u32, "song", "songs");
        self.open_assign(kind, tracks, true, format!("{title} · {count}"));
    }

    fn open_assign(
        &self,
        kind: AssignKind,
        tracks: Vec<TrackRecord>,
        from_detail: bool,
        subject: String,
    ) {
        let library = self.library.borrow();
        let all: Vec<AssignChoice> = match kind {
            AssignKind::Artist => library
                .artists()
                .unwrap_or_default()
                .into_iter()
                .filter(|artist| !artist.name.is_empty())
                .map(AssignChoice::Artist)
                .collect(),
            _ => library
                .albums()
                .unwrap_or_default()
                .into_iter()
                .filter(|album| !album.key.album.is_empty())
                .map(AssignChoice::Album)
                .collect(),
        };
        drop(library);
        *self.assign.borrow_mut() = Some(AssignJob {
            kind,
            tracks,
            from_detail,
            all,
            shown: Vec::new(),
        });
        self.filter_assign("");
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<AssignState>();
            state.set_kind(kind);
            state.set_heading(
                match kind {
                    AssignKind::Artist => tr("Change artist"),
                    _ => tr("Move to an album"),
                }
                .into(),
            );
            state.set_subject(subject.into());
            state.set_open(true);
        }
    }

    /// Narrows the choices to the text typed; a name nothing has exactly
    /// is offered as a new album or artist.
    fn filter_assign(&self, text: &str) {
        let mut job = self.assign.borrow_mut();
        let Some(job) = job.as_mut() else {
            return;
        };
        let typed = text.trim();
        let query = typed.to_lowercase();
        job.shown = (0..job.all.len())
            .filter(|&i| job.all[i].matches(&query))
            .collect();
        // Names starting with the text first, the rest after.
        job.shown
            .sort_by_key(|&i| !job.all[i].name().to_lowercase().starts_with(&query));
        self.assign_model
            .set_items(job.shown.iter().map(|&i| job.all[i].card()).collect());
        let exists = job
            .all
            .iter()
            .any(|choice| choice.name().eq_ignore_ascii_case(typed));
        if let Some(window) = self.window.upgrade() {
            let new_name = if typed.is_empty() || exists {
                ""
            } else {
                typed
            };
            window.global::<AssignState>().set_new_name(new_name.into());
        }
    }

    fn close_assign(&self) {
        self.assign.borrow_mut().take();
        self.assign_model.set_items(Vec::new());
        if let Some(window) = self.window.upgrade() {
            window.global::<AssignState>().set_open(false);
        }
    }

    fn pick_assign(&self, index: i32) {
        let choice = {
            let job = self.assign.borrow();
            job.as_ref().and_then(|job| {
                let i = *job.shown.get(usize::try_from(index).ok()?)?;
                job.all.get(i).cloned()
            })
        };
        match choice {
            Some(AssignChoice::Album(album)) => self.apply_album(Some(album.key), ""),
            Some(AssignChoice::Artist(artist)) => self.apply_artist(&artist.name),
            None => {}
        }
    }

    /// A name typed that is not in the library yet.
    fn create_assign(&self, text: &str) {
        let name = text.trim();
        if name.is_empty() {
            return;
        }
        let kind = self.assign.borrow().as_ref().map(|job| job.kind);
        match kind {
            Some(AssignKind::Artist) => self.apply_artist(name),
            Some(_) => self.apply_album(None, name),
            None => {}
        }
    }

    /// Moves the songs into `key`, or with `None` into a new album called
    /// `name` (each song keeps its album artist).
    fn apply_album(&self, key: Option<AlbumKey>, name: &str) {
        let Some(job) = self.assign.borrow_mut().take() else {
            return;
        };
        self.close_assign();
        let mut writes = Vec::new();
        let mut destination = None;
        {
            let library = self.library.borrow();
            for track in &job.tracks {
                let target = key.clone().unwrap_or_else(|| AlbumKey {
                    album_artist: track.album_artist.clone(),
                    album: name.to_owned(),
                });
                if let Err(e) = library.set_track_album(&track.path, &target) {
                    log::warn!("cannot move {}: {e}", track.path.display());
                    continue;
                }
                writes.push(TagWrite {
                    path: track.path.clone(),
                    field: TextField::Album,
                    value: target.album.clone(),
                });
                writes.push(TagWrite {
                    path: track.path.clone(),
                    field: TextField::AlbumArtist,
                    value: target.album_artist.clone(),
                });
                destination.get_or_insert(target);
            }
        }
        let Some(destination) = destination else {
            return;
        };
        let album = destination.album.clone();
        if job.from_detail {
            *self.detail_source.borrow_mut() = Some(DetailSource::Album(destination));
        }
        self.reload();
        self.refresh_detail();
        self.write_tags(writes);
        self.show_notice(trf("Moved to {}", &[&album]));
    }

    fn apply_artist(&self, name: &str) {
        let Some(job) = self.assign.borrow_mut().take() else {
            return;
        };
        self.close_assign();
        let mut writes = Vec::new();
        {
            let library = self.library.borrow();
            for track in &job.tracks {
                let follows = match library.set_track_artist(&track.path, name) {
                    Ok(follows) => follows,
                    Err(e) => {
                        log::warn!("cannot credit {}: {e}", track.path.display());
                        continue;
                    }
                };
                writes.push(TagWrite {
                    path: track.path.clone(),
                    field: TextField::Artist,
                    value: name.to_owned(),
                });
                if follows {
                    writes.push(TagWrite {
                        path: track.path.clone(),
                        field: TextField::AlbumArtist,
                        value: name.to_owned(),
                    });
                }
            }
        }
        if writes.is_empty() {
            return;
        }
        if job.from_detail {
            *self.detail_source.borrow_mut() = Some(DetailSource::Artist(name.to_owned()));
        }
        self.reload();
        self.refresh_detail();
        self.write_tags(writes);
        self.show_notice(trf("Credited to {}", &[&name]));
    }

    /// Writes new names into the music files; the song that is playing
    /// waits until it stops.
    fn write_tags(&self, writes: Vec<TagWrite>) {
        let current = self.current_path.borrow().clone();
        let (later, now): (Vec<TagWrite>, Vec<TagWrite>) = writes
            .into_iter()
            .partition(|w| Some(&w.path) == current.as_ref());
        self.pending_tags.borrow_mut().extend(later);
        spawn_tag_writes(now);
    }

    /// Records the files the worker wrote, so the next scan skips them, and
    /// reports the first failure.
    fn tag_writes_done(&self, results: Vec<(PathBuf, Result<(), String>)>) {
        let mut failed = None;
        {
            let library = self.library.borrow();
            for (path, result) in results {
                match result {
                    Ok(()) => {
                        if let Err(e) = library.refresh_file_stamp(&path) {
                            log::warn!("cannot update {}: {e}", path.display());
                        }
                    }
                    Err(e) => {
                        log::warn!("cannot write tags to {}: {e}", path.display());
                        failed.get_or_insert((path, e));
                    }
                }
            }
        }
        if let Some((path, e)) = failed {
            let file = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.show_error(trf("Could not save the new name in {}: {}", &[&file, &e]));
        }
    }

    /// Writes the names still waiting for their song. Call once playback
    /// has stopped, when the app closes.
    pub fn flush_tag_writes(&self) {
        let pending: Vec<TagWrite> = self.pending_tags.borrow_mut().drain(..).collect();
        let library = self.library.borrow();
        for write in pending {
            match write_text_tag(&write.path, write.field, &write.value) {
                Ok(()) => {
                    let _ = library.refresh_file_stamp(&write.path);
                }
                Err(e) => log::warn!("cannot write tags to {}: {e}", write.path.display()),
            }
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
        self.refresh_feature();
    }

    fn reload_playlists(&self) {
        let playlists = self.library.borrow().playlists().unwrap_or_else(|e| {
            log::warn!("cannot load playlists: {e}");
            Vec::new()
        });
        self.playlists_model
            .set_items(playlists.iter().map(playlist_card).collect());
        *self.playlists.borrow_mut() = playlists;
        self.rebuild_shelf();
        self.show_playing_from();
    }

    // ----- favorites -------------------------------------------------------

    /// Called by the player bridge whenever the current track changes.
    pub fn on_track_changed(&self, track: Option<&TrackInfo>) {
        let new = track.map(|t| t.path.clone());
        let old = self.current_path.replace(new.clone());
        // Names given to the song that was playing can go to its file now.
        let ready: Vec<TagWrite> = {
            let mut pending = self.pending_tags.borrow_mut();
            let (ready, keep) = pending
                .drain(..)
                .partition(|w| Some(&w.path) != new.as_ref());
            *pending = keep;
            ready
        };
        spawn_tag_writes(ready);
        if old != new {
            // Move the gold "playing" mark in every list.
            let changed: Vec<PathBuf> = old.into_iter().chain(new).collect();
            self.update_rows(|record| changed.contains(&record.path));
        }
        self.sync_current_favorite();
    }

    /// Rebuilds the rows matching `pick` in every visible song list.
    fn update_rows(&self, pick: impl Fn(&TrackRecord) -> bool) {
        for (records, model) in [
            (&self.songs, &self.songs_model),
            (&self.search_results, &self.search_model),
            (&self.detail, &self.detail_model),
            (&self.favorites, &self.favorites_model),
            (&self.feature, &self.feature_model),
        ] {
            let rows = model.row_count();
            for (row, record) in records.borrow().iter().enumerate().take(rows) {
                if pick(record) {
                    model.set_row_data(row, self.row(record));
                }
            }
        }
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
        self.update_rows(|record| record.path == path);
        self.sync_current_favorite();
    }

    fn reload_favorites(&self) {
        let favorites = self.library.borrow().favorite_tracks().unwrap_or_else(|e| {
            log::warn!("cannot load favorites: {e}");
            Vec::new()
        });
        *self.favorite_paths.borrow_mut() = favorites.iter().map(|t| t.path.clone()).collect();
        self.favorites_model
            .set_vec(favorites.iter().map(|t| self.row(t)).collect::<Vec<_>>());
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
        let current = self.current_path.borrow().as_deref() == Some(track.path.as_path());
        song_row(
            track,
            self.favorite_paths.borrow().contains(&track.path),
            current,
        )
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
            state.set_detail_custom_cover(false);
            state.set_detail_imported(false);
            state.set_detail_link(SharedString::default());
        }
    }

    fn shuffle_detail(&self) {
        let tracks = self.list_tracks(SongListKind::Detail);
        if tracks.is_empty() {
            return;
        }
        let start = pseudo_random(tracks.len());
        let source = self.detail_source.borrow().clone();
        self.remember_played(source.clone());
        self.shuffle(
            tracks,
            start,
            PlaySource::of_list(SongListKind::Detail, source),
        );
    }

    fn pick_files(&self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(tr("Add music"))
            .add_filter(tr("Audio"), SUPPORTED_EXTENSIONS);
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

    fn albumless(&self) -> AlbumlessSongs {
        self.config.borrow().library.albumless
    }

    fn set_albumless(&self, choice: UiAlbumless) {
        let albumless = match choice {
            UiAlbumless::Artist => AlbumlessSongs::Artist,
            UiAlbumless::Hidden => AlbumlessSongs::Hidden,
            _ => AlbumlessSongs::Unknown,
        };
        self.config.borrow_mut().library.albumless = albumless;
        self.save_config();
        if let Some(window) = self.window.upgrade() {
            window.global::<LibraryState>().set_albumless(choice);
        }
        self.reload();
        self.refresh_detail();
        self.show_playing_from();
    }

    fn set_album_view(&self, view: UiView) {
        self.config.borrow_mut().library.album_view = core_view(view);
        self.save_config();
        if let Some(window) = self.window.upgrade() {
            window.global::<LibraryState>().set_album_view(view);
        }
    }

    fn set_artist_view(&self, view: UiView) {
        self.config.borrow_mut().library.artist_view = core_view(view);
        self.save_config();
        if let Some(window) = self.window.upgrade() {
            window.global::<LibraryState>().set_artist_view(view);
        }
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
                    state.set_scan_status(tr("Looking for music…").into());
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
                state.set_scan_status(tr("Looking for music…").into());
            }
            ScanPhase::Reading => {
                let fraction = if progress.total == 0 {
                    1.0
                } else {
                    progress.done as f32 / progress.total as f32
                };
                state.set_scan_progress(fraction);
                state.set_scan_status(
                    trf("Reading tags {} / {}", &[&progress.done, &progress.total]).into(),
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
                Ok(report) if report.cancelled => tr("Scan cancelled").to_owned(),
                Ok(_) => trf(
                    "{} in your library",
                    &[&count_label(
                        state.get_track_count().max(0) as u32,
                        "song",
                        "songs",
                    )],
                ),
                Err(e) => trf("Scan failed: {}", &[e]),
            };
            state.set_scan_status(status.into());
            if let Err(e) = &result {
                window
                    .global::<PlayerState>()
                    .set_error_message(trf("Library scan failed: {}", &[e]).into());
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

    /// Rebuilds the texts made in Rust (counts, "Unknown artist", status)
    /// after the interface language changed.
    fn relabel(&self) {
        self.reload();
        self.refresh_detail();
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            if !state.get_scanning() {
                state.set_scan_status(
                    trf(
                        "{} in your library",
                        &[&count_label(
                            state.get_track_count().max(0) as u32,
                            "song",
                            "songs",
                        )],
                    )
                    .into(),
                );
            }
        }
    }

    fn reload(&self) {
        self.reload_favorites();
        self.reload_playlists();
        let library = self.library.borrow();
        match library.tracks() {
            Ok(tracks) => {
                let tracks = self.order_songs(tracks);
                self.songs_model
                    .set_vec(tracks.iter().map(|t| self.row(t)).collect::<Vec<_>>());
                *self.songs.borrow_mut() = tracks;
            }
            Err(e) => log::warn!("cannot load songs: {e}"),
        }
        let albumless = self.albumless();
        match library.albums() {
            Ok(albums) => {
                let albums = arrange_albums(albums, albumless);
                self.albums_model.set_items(
                    albums
                        .iter()
                        .map(|album| CardItem::album(album, albumless))
                        .collect(),
                );
                *self.albums.borrow_mut() = albums;
            }
            Err(e) => log::warn!("cannot load albums: {e}"),
        }
        match library.recent_albums(RECENT_ALBUMS) {
            Ok(mut recent) => {
                if albumless == AlbumlessSongs::Hidden {
                    recent.retain(|album| !album.key.album.is_empty());
                }
                *self.recent.borrow_mut() = recent;
                self.rebuild_shelf();
            }
            Err(e) => log::warn!("cannot load recent albums: {e}"),
        }
        match library.artists() {
            Ok(artists) => {
                self.artists_model
                    .set_vec(artists.iter().map(artist_row).collect::<Vec<_>>());
                self.artist_cards
                    .set_items(artists.iter().map(artist_card).collect());
                *self.artists.borrow_mut() = artists;
            }
            Err(e) => log::warn!("cannot load artists: {e}"),
        }
        drop(library);
        self.refresh_feature();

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

    /// Looks up a collection; `None` when it no longer exists.
    fn collection(&self, source: &DetailSource) -> Option<CollectionView> {
        let library = self.library.borrow();
        let first_cover = |tracks: &[TrackRecord]| {
            tracks
                .iter()
                .find_map(|t| t.cover.as_deref())
                .map(|name| library.cover_path(name))
        };
        let mut details = Vec::new();
        let (kind, title, tracks, cover, custom_cover) = match source {
            DetailSource::Album(key) => {
                let tracks = library.album_tracks(key).unwrap_or_default();
                if tracks.is_empty() {
                    return None;
                }
                details.push(or_unknown(&key.album_artist, UNKNOWN_ARTIST).to_owned());
                if let Some(year) = tracks.iter().find_map(|t| t.year) {
                    details.push(year.to_string());
                }
                let cover = first_cover(&tracks);
                (
                    DetailKind::Album,
                    album_title(key, self.albumless()),
                    tracks,
                    cover,
                    false,
                )
            }
            DetailSource::Artist(name) => {
                let tracks = library.artist_tracks(name).unwrap_or_default();
                if tracks.is_empty() {
                    return None;
                }
                details.push(tr("Artist").to_owned());
                let cover = first_cover(&tracks);
                (
                    DetailKind::Artist,
                    or_unknown(name, UNKNOWN_ARTIST).to_owned(),
                    tracks,
                    cover,
                    false,
                )
            }
            DetailSource::Playlist(id) => {
                let playlists = self.playlists.borrow();
                let summary = playlists.iter().find(|p| p.id == *id)?;
                let mut tracks = library.playlist_tracks(*id).unwrap_or_default();
                let (sort, descending) = self.playlist_sort.get();
                sort_tracks(&mut tracks, sort, descending);
                details.push(tr("Playlist").to_owned());
                (
                    DetailKind::Playlist,
                    summary.name.clone(),
                    tracks,
                    summary
                        .cover
                        .as_deref()
                        .map(|name| library.cover_path(name)),
                    summary.custom_cover,
                )
            }
        };
        details.push(count_label(tracks.len() as u32, "song", "songs"));
        let total_ms: u64 = tracks.iter().filter_map(|t| t.duration_ms).sum();
        if total_ms > 0 {
            details.push(format_duration_ms(Some(total_ms)));
        }
        Some(CollectionView {
            kind,
            title,
            details,
            tracks,
            cover,
            custom_cover,
        })
    }

    fn refresh_detail(&self) {
        let Some(source) = self.detail_source.borrow().clone() else {
            return;
        };
        let Some(view) = self.collection(&source) else {
            // Deleted meanwhile.
            self.close_detail();
            return;
        };

        self.detail_model
            .set_vec(view.tracks.iter().map(|t| self.row(t)).collect::<Vec<_>>());
        *self.detail.borrow_mut() = view.tracks;

        if let Some(window) = self.window.upgrade() {
            let state = window.global::<LibraryState>();
            // Artist pages show no cover.
            let image = match view.kind {
                DetailKind::Artist => None,
                _ => view.cover.as_deref().and_then(load_cover),
            };
            state.set_detail_has_cover(image.is_some());
            state.set_detail_cover(image.unwrap_or_default());
            state.set_detail_custom_cover(view.custom_cover);
            let link = self.detail_playlist_link();
            state.set_detail_imported(link.is_some());
            state.set_detail_link(link.unwrap_or_default().into());
            state.set_detail_title(view.title.into());
            state.set_detail_subtitle(view.details.join(" · ").into());
            state.set_detail(view.kind);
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

    /// Plays `tracks` in their order from `start`. Shuffle goes off: a
    /// shuffle left on from before would otherwise reorder every list the
    /// user plays afterwards.
    fn play(&self, tracks: Vec<TrackInfo>, start: usize, source: PlaySource) {
        self.start_queue(tracks, start, false, source);
    }

    /// Plays `tracks` shuffled, starting with the one at `start`.
    fn shuffle(&self, tracks: Vec<TrackInfo>, start: usize, source: PlaySource) {
        self.start_queue(tracks, start, true, source);
    }

    fn start_queue(&self, tracks: Vec<TrackInfo>, start: usize, shuffle: bool, source: PlaySource) {
        self.send(PlayerCommand::SetShuffle(shuffle));
        self.send(PlayerCommand::SetQueue {
            tracks,
            start,
            position_secs: 0.0,
            play: true,
            shuffled: false,
            repeat: None,
        });
        self.set_playing_from(source);
    }

    fn set_playing_from(&self, source: PlaySource) {
        if self.playing_from.borrow().as_ref() != Some(&source) {
            if let Err(e) = self
                .library
                .borrow()
                .set_session_value(PLAYING_FROM_KEY, &source.encode())
            {
                log::warn!("cannot save where the queue came from: {e}");
            }
            *self.playing_from.borrow_mut() = Some(source);
        }
        self.show_playing_from();
    }

    /// Shows where the queue came from (the mini player and the expanded
    /// view name it). Called again when playlists load or are renamed.
    fn show_playing_from(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let (kind, name) = match self.playing_from.borrow().as_ref() {
            None | Some(PlaySource::Files) => (PlayFrom::None, String::new()),
            Some(PlaySource::Songs) => (PlayFrom::Songs, String::new()),
            Some(PlaySource::Favorites) => (PlayFrom::Favorites, String::new()),
            Some(PlaySource::Search) => (PlayFrom::Search, String::new()),
            Some(PlaySource::Collection(DetailSource::Album(key))) => {
                (PlayFrom::Album, album_title(key, self.albumless()))
            }
            Some(PlaySource::Collection(DetailSource::Artist(name))) => (
                PlayFrom::Artist,
                or_unknown(name, UNKNOWN_ARTIST).to_owned(),
            ),
            Some(PlaySource::Collection(DetailSource::Playlist(id))) => {
                let name = self
                    .playlists
                    .borrow()
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.name.clone());
                match name {
                    Some(name) => (PlayFrom::Playlist, name),
                    // Not loaded yet, or deleted.
                    None => (PlayFrom::None, String::new()),
                }
            }
        };
        let state = window.global::<PlayerState>();
        state.set_from_kind(kind);
        state.set_from_name(name.into());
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
            SongListKind::Feature => self.feature.borrow(),
        };
        records.iter().map(|r| library.track_info(r)).collect()
    }

    fn list_record(&self, kind: SongListKind, index: usize) -> Option<TrackRecord> {
        let records = match kind {
            SongListKind::All => self.songs.borrow(),
            SongListKind::Search => self.search_results.borrow(),
            SongListKind::Detail => self.detail.borrow(),
            SongListKind::Favorites => self.favorites.borrow(),
            SongListKind::Feature => self.feature.borrow(),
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
/// Writes new names into music files on a worker thread, then reports back.
fn spawn_tag_writes(writes: Vec<TagWrite>) {
    if writes.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let results: Vec<(PathBuf, Result<(), String>)> = writes
            .into_iter()
            .map(|w| {
                let result = write_text_tag(&w.path, w.field, &w.value).map_err(|e| e.to_string());
                (w.path, result)
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            with_library(|b| b.tag_writes_done(results));
        });
    });
}

fn call(weak: &Weak<LibraryBridge>, action: impl FnOnce(&LibraryBridge)) {
    if let Some(bridge) = weak.upgrade() {
        action(&bridge);
    }
}

fn song_row(track: &TrackRecord, favorite: bool, current: bool) -> SongRow {
    SongRow {
        title: SharedString::from(track.title.as_str()),
        artist: or_unknown(&track.artist, UNKNOWN_ARTIST).into(),
        album: or_unknown(&track.album, UNKNOWN_ALBUM).into(),
        duration: format_duration_ms(track.duration_ms).into(),
        favorite,
        current,
    }
}

/// Orders the Songs view and playlist pages. Names compare without case. The user's own order
/// is kept by [`apply_custom_order`] instead, so `Custom` leaves `tracks` as
/// they are.
fn sort_tracks(tracks: &mut [TrackRecord], sort: SongSort, descending: bool) {
    let lower = |text: &str| text.to_lowercase();
    match sort {
        SongSort::Custom => return,
        SongSort::Title => tracks.sort_by_cached_key(|t| (lower(&t.title), lower(&t.artist))),
        SongSort::Artist => tracks.sort_by_cached_key(|t| {
            (
                lower(&t.artist),
                lower(&t.album),
                t.disc_no.unwrap_or(0),
                t.track_no.unwrap_or(0),
                lower(&t.title),
            )
        }),
        SongSort::Album => tracks.sort_by_cached_key(|t| {
            (
                lower(&t.album),
                t.disc_no.unwrap_or(0),
                t.track_no.unwrap_or(0),
                lower(&t.title),
            )
        }),
        SongSort::Added => tracks.sort_by_key(|t| t.added_at),
        SongSort::Length => tracks.sort_by_key(|t| t.duration_ms.unwrap_or(0)),
    }
    if descending {
        tracks.reverse();
    }
}

fn encode_sort(sort: SongSort, descending: bool) -> String {
    let name = match sort {
        SongSort::Title => "title",
        SongSort::Artist => "artist",
        SongSort::Album => "album",
        SongSort::Added => "added",
        SongSort::Length => "length",
        SongSort::Custom => "custom",
    };
    format!("{name}:{}", if descending { "desc" } else { "asc" })
}

fn decode_sort(text: &str) -> Option<(SongSort, bool)> {
    let (name, direction) = text.split_once(':')?;
    let sort = match name {
        "title" => SongSort::Title,
        "artist" => SongSort::Artist,
        "album" => SongSort::Album,
        "added" => SongSort::Added,
        "length" => SongSort::Length,
        "custom" => SongSort::Custom,
        _ => return None,
    };
    Some((sort, direction == "desc"))
}

/// Card of a playlist ("78 songs · Playlist").
fn playlist_card(playlist: &PlaylistSummary) -> CardItem {
    CardItem {
        title: playlist.name.clone(),
        subtitle: count_label(playlist.track_count, "song", "songs"),
        detail: tr("Playlist").to_owned(),
        cover: playlist.cover.clone(),
    }
}

/// Reads an image chosen by the user, refusing very large files.
fn read_image_file(path: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_COVER_FILE_BYTES {
        return Err("the file is too large".to_owned());
    }
    std::fs::read(path).map_err(|e| e.to_string())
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
        detail: artist_detail(artist).into(),
        initial: initial(name).into(),
    }
}

/// Grid tile of an artist: the cover of one of their songs.
fn artist_card(artist: &ArtistSummary) -> CardItem {
    CardItem {
        title: or_unknown(&artist.name, UNKNOWN_ARTIST).to_owned(),
        subtitle: artist_detail(artist),
        detail: String::new(),
        cover: artist.cover.clone(),
    }
}

/// "2 albums · 14 songs".
fn artist_detail(artist: &ArtistSummary) -> String {
    format!(
        "{} · {}",
        count_label(artist.album_count, "album", "albums"),
        count_label(artist.track_count, "song", "songs")
    )
}

/// Albums as the Albums view lists them: songs without an album left out,
/// or sorted by the artist name they are shown under.
fn arrange_albums(mut albums: Vec<AlbumSummary>, albumless: AlbumlessSongs) -> Vec<AlbumSummary> {
    match albumless {
        AlbumlessSongs::Unknown => {}
        AlbumlessSongs::Hidden => albums.retain(|album| !album.key.album.is_empty()),
        AlbumlessSongs::Artist => albums.sort_by_cached_key(|album| {
            let name = if album.key.album.is_empty() {
                &album.key.album_artist
            } else {
                &album.key.album
            };
            name.to_lowercase()
        }),
    }
    albums
}

fn ui_albumless(albumless: AlbumlessSongs) -> UiAlbumless {
    match albumless {
        AlbumlessSongs::Unknown => UiAlbumless::Unknown,
        AlbumlessSongs::Artist => UiAlbumless::Artist,
        AlbumlessSongs::Hidden => UiAlbumless::Hidden,
    }
}

fn ui_view(view: ViewMode) -> UiView {
    match view {
        ViewMode::Grid => UiView::Grid,
        ViewMode::List => UiView::List,
    }
}

fn core_view(view: UiView) -> ViewMode {
    match view {
        UiView::List => ViewMode::List,
        _ => ViewMode::Grid,
    }
}

/// Link to import a playlist again: its saved source is a YouTube
/// playlist ID, or the whole link when the ID was unknown.
fn playlist_link(source: &str) -> String {
    if source.starts_with("http://") || source.starts_with("https://") {
        source.to_owned()
    } else {
        format!("https://www.youtube.com/playlist?list={source}")
    }
}

/// Small non-cryptographic random index (shuffle start).
fn pseudo_random(len: usize) -> usize {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize);
    if len == 0 { 0 } else { nanos % len }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, artist: &str, added_at: i64, duration_ms: u64) -> TrackRecord {
        TrackRecord {
            id: added_at,
            path: PathBuf::from(format!("C:/m/{title}.mp3")),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: String::new(),
            album_artist: String::new(),
            track_no: None,
            disc_no: None,
            year: None,
            genre: String::new(),
            duration_ms: Some(duration_ms),
            cover: None,
            added_at,
        }
    }

    fn titles(tracks: &[TrackRecord]) -> Vec<&str> {
        tracks.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn songs_sort_by_each_order() {
        let mut tracks = vec![
            track("beta", "Zed", 2, 300),
            track("Alpha", "amy", 3, 100),
            track("gamma", "Bob", 1, 200),
        ];
        sort_tracks(&mut tracks, SongSort::Title, false);
        assert_eq!(titles(&tracks), ["Alpha", "beta", "gamma"]);
        sort_tracks(&mut tracks, SongSort::Artist, false);
        assert_eq!(titles(&tracks), ["Alpha", "gamma", "beta"]);
        sort_tracks(&mut tracks, SongSort::Added, true);
        assert_eq!(titles(&tracks), ["Alpha", "beta", "gamma"]);
        sort_tracks(&mut tracks, SongSort::Length, false);
        assert_eq!(titles(&tracks), ["Alpha", "gamma", "beta"]);
    }

    #[test]
    fn song_order_round_trips_through_the_session() {
        for sort in [
            SongSort::Title,
            SongSort::Artist,
            SongSort::Album,
            SongSort::Added,
            SongSort::Length,
            SongSort::Custom,
        ] {
            for descending in [false, true] {
                assert_eq!(
                    decode_sort(&encode_sort(sort, descending)),
                    Some((sort, descending))
                );
            }
        }
        assert_eq!(decode_sort("nonsense"), None);
    }

    #[test]
    fn collections_round_trip_through_the_session() {
        for source in [
            DetailSource::Album(AlbumKey {
                album_artist: "Ana".into(),
                album: "Olas".into(),
            }),
            DetailSource::Artist("Beto".into()),
            DetailSource::Playlist(7),
        ] {
            assert_eq!(DetailSource::decode(&source.encode()), Some(source));
        }
        assert_eq!(DetailSource::decode("playlist\u{1f}x"), None);
    }

    #[test]
    fn imported_playlists_link_back_to_youtube() {
        assert_eq!(
            playlist_link("PLabc"),
            "https://www.youtube.com/playlist?list=PLabc"
        );
        let link = "https://music.youtube.com/watch?v=x&list=RD1";
        assert_eq!(playlist_link(link), link);
    }

    #[test]
    fn playing_from_round_trips_through_the_session() {
        for source in [
            PlaySource::Songs,
            PlaySource::Favorites,
            PlaySource::Search,
            PlaySource::Files,
            PlaySource::Collection(DetailSource::Playlist(3)),
            PlaySource::Collection(DetailSource::Artist("Beto".into())),
        ] {
            assert_eq!(PlaySource::decode(&source.encode()), Some(source));
        }
        assert_eq!(PlaySource::decode("nonsense"), None);
        assert_eq!(
            PlaySource::of_list(SongListKind::Detail, None),
            PlaySource::Files
        );
    }
}
