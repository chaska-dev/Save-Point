//! Keeps the OBS "now playing" files up to date.
//!
//! On by default; the files go to `obs` next to the program, where the
//! installer puts `widget.html`. While enabled, one worker thread owns the output folder
//! and sleeps on a channel; the UI thread sends it the song to show whenever
//! the track or the playback state changes, and after a seek (the overlay
//! moves its progress bar on its own in between). Bursts (skipping through
//! songs) collapse into a single write of the latest song.
//!
//! With "Sound data for overlays" on (off by default), the sound statistics
//! also go to `sound.json`, 24 times a second while a song plays, for
//! overlays that draw an equalizer. The timer is the shared [`SoundHub`];
//! the writing happens on the same worker thread. Paused or stopped, one
//! last write of silence, then nothing.
//!
//! With "OBS on another PC" on (off by default), [`server`] also offers the
//! folder to the local network, and Settings shows an address instead of a
//! path.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use music_core::Config;
use music_core::audio::levels::SoundStats;
use music_core::model::TrackInfo;
use music_core::now_playing::server::{self, Server};
use music_core::now_playing::shot::{self, ShotError};
use music_core::now_playing::{self, NowPlaying, NowPlayingWriter, Timing, WIDGET_FILE};
use music_core::playback::PlaybackState;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};

use crate::i18n::{tr, trf};
use crate::sound_hub::{Listener, SoundHub};
use crate::{AppWindow, ObsState, obs_import, overlay_files};

/// How far (ms) the overlay's own clock may stray from the player before
/// the files are rewritten: more means a seek, not timer jitter.
const DRIFT_MS: i64 = 1500;
/// Shown instead of this PC's address until the user clicks it.
const MASKED_ADDRESS: &str = "•••.•••.•••.•••";
/// `sound.json` writes a second while a song plays.
const SOUND_FPS: u32 = 24;
/// Failed `sound.json` writes in a row (a second's worth) before it is
/// worth a warning: a reader holding the file now and then skips a frame.
const SOUND_FAILURES_TO_WARN: u32 = SOUND_FPS;

/// Work for the writer thread.
enum Job {
    /// Show this song (`None`: nothing, the overlay hides), laid out with
    /// the format, at this point of playback.
    Show(Option<NowPlaying>, String, Option<Timing>),
    /// Write the overlays and their guide; `true` replaces the user's
    /// copies of the bundled overlays.
    InstallWidgets(bool),
    /// Whether `sound.json` is kept up to date, as `nowplaying.json` tells
    /// the overlays from its next write on.
    SoundData(bool),
    /// Write `sound.json`: these statistics while playing (`true`), or
    /// silence.
    Sound(SoundStats, bool),
}

/// What the files hold, apart from the moving position.
type Shown = (Option<NowPlaying>, String, bool);

struct Worker {
    jobs: Sender<Job>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(folder: PathBuf, window: slint::Weak<AppWindow>) -> Option<Self> {
        let (jobs, inbox) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("obs-writer".into())
            .spawn(move || run_worker(NowPlayingWriter::new(folder), &inbox, &window));
        match thread {
            Ok(thread) => Some(Self {
                jobs,
                thread: Some(thread),
            }),
            Err(e) => {
                log::warn!("cannot start the OBS writer: {e}");
                None
            }
        }
    }

    fn send(&self, job: Job) {
        // Fails only if the thread is gone; it already logged why.
        let _ = self.jobs.send(job);
    }

    /// Hides the song, then waits for the thread to finish writing.
    fn stop(mut self) {
        self.send(Job::Show(None, String::new(), None));
        let thread = self.thread.take();
        drop(self);
        if let Some(thread) = thread
            && thread.join().is_err()
        {
            log::warn!("the OBS writer stopped with a panic");
        }
    }
}

fn run_worker(
    mut writer: NowPlayingWriter,
    inbox: &Receiver<Job>,
    window: &slint::Weak<AppWindow>,
) {
    let mut failing = false;
    let mut sound_failures = 0_u32;
    while let Ok(first) = inbox.recv() {
        // Only the newest song and sound matter; widget installs all run.
        let mut show = None;
        let mut sound = None;
        let mut install = Vec::new();
        for job in std::iter::once(first).chain(inbox.try_iter()) {
            match job {
                Job::Show(now, format, timing) => show = Some((now, format, timing)),
                Job::InstallWidgets(overwrite) => install.push(overwrite),
                Job::SoundData(on) => writer.set_sound(on),
                Job::Sound(stats, playing) => sound = Some((stats, playing)),
            }
        }
        if let Some((stats, playing)) = sound {
            // A missed frame is harmless (the next one follows at once):
            // only a second of failures in a row is logged as a warning, and
            // nothing is shown in Settings.
            match writer.write_sound(&stats, playing) {
                Ok(()) => sound_failures = 0,
                Err(e) => {
                    sound_failures = sound_failures.saturating_add(1);
                    if sound_failures == SOUND_FAILURES_TO_WARN {
                        log::warn!("cannot write sound.json: {e}");
                    } else {
                        log::debug!("sound.json frame skipped: {e}");
                    }
                }
            }
        }
        let mut result = Ok(());
        for overwrite in install {
            result = result.and(writer.install_widgets(overwrite).map(|_| ()));
        }
        if let Some((now, format, timing)) = show {
            result = result.and(writer.write(now.as_ref(), &format, timing.as_ref()));
        }
        match result {
            Ok(()) if failing => {
                failing = false;
                post_status(window, String::new());
            }
            Ok(()) => {}
            Err(e) => {
                log::warn!("cannot write OBS files: {e}");
                failing = true;
                post_status(
                    window,
                    trf("Cannot write to {}: {}", &[&writer.folder().display(), &e]),
                );
            }
        }
    }
}

fn post_status(window: &slint::Weak<AppWindow>, status: String) {
    let window = window.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = window.upgrade() {
            window.global::<ObsState>().set_status(status.into());
        }
    });
}

pub struct ObsBridge {
    window: slint::Weak<AppWindow>,
    /// Sound statistics, shared with the desktop overlay.
    sound: Rc<SoundHub>,
    self_weak: Weak<Self>,
    config: Rc<RefCell<Config>>,
    config_path: PathBuf,
    /// Folder used when the user did not pick one.
    default_folder: PathBuf,
    worker: RefCell<Option<Worker>>,
    /// Offers the folder to OBS on another PC, when wanted.
    server: RefCell<Option<Server>>,
    /// Current song, whatever the settings.
    track: RefCell<Option<NowPlaying>>,
    playing: Cell<bool>,
    /// Latest position (seconds) and the wall clock (ms) when it was read.
    position: Cell<(f64, u64)>,
    /// Song length in seconds, when known.
    duration: Cell<Option<f64>>,
    /// Last song sent, to skip identical writes.
    sent: RefCell<Option<Shown>>,
    /// Timing in the last write, to notice seeks.
    sent_timing: Cell<Option<Timing>>,
    /// Cache folder with the pictures of the user's own overlays.
    shots: PathBuf,
    /// A picture is being taken (one at a time).
    shooting: Cell<bool>,
}

impl ObsBridge {
    pub fn install(
        window: &AppWindow,
        config: Rc<RefCell<Config>>,
        config_path: PathBuf,
        data_dir: &Path,
        cache_dir: &Path,
        sound: Rc<SoundHub>,
    ) -> Rc<Self> {
        let bridge = Rc::new_cyclic(|self_weak| Self {
            window: window.as_weak(),
            sound,
            self_weak: self_weak.clone(),
            config,
            config_path,
            default_folder: program_folder_default(data_dir),
            worker: RefCell::new(None),
            server: RefCell::new(None),
            track: RefCell::new(None),
            playing: Cell::new(false),
            position: Cell::new((0.0, 0)),
            duration: Cell::new(None),
            sent: RefCell::new(None),
            sent_timing: Cell::new(None),
            shots: cache_dir.join("obs-previews"),
            shooting: Cell::new(false),
        });

        let state = window.global::<ObsState>();
        bridge.show_settings();
        let weak = Rc::downgrade(&bridge);
        let w = weak.clone();
        state.on_set_enabled(move |on| call(&w, |b| b.set_enabled(on)));
        let w = weak.clone();
        state.on_choose_folder(move || call(&w, |b| b.choose_folder()));
        let w = weak.clone();
        state.on_open_folder(move || call(&w, |b| b.open_folder()));
        let w = weak.clone();
        state.on_set_style(move |file| call(&w, |b| b.set_style(file.as_str())));
        let w = weak.clone();
        state.on_refresh_styles(move || {
            call(&w, |b| {
                b.show_settings();
                b.show_shot(false);
            });
        });
        let w = weak.clone();
        state.on_retake_shot(move || call(&w, |b| b.show_shot(true)));
        let w = weak.clone();
        state.on_shot_done(move |file, error| {
            call(&w, |b| b.shot_done(file.as_str(), error.clone()));
        });
        let w = weak.clone();
        state.on_import_styles(move || call(&w, |b| b.import_styles()));
        let w = weak.clone();
        state.on_delete_style(move || call(&w, |b| b.delete_style()));
        let w = weak.clone();
        state.on_set_format(move |format| call(&w, |b| b.set_format(format.as_str())));
        let w = weak.clone();
        state.on_set_hide_when_paused(move |on| call(&w, |b| b.set_hide_when_paused(on)));
        let w = weak.clone();
        state.on_set_sound_data(move |on| call(&w, |b| b.set_sound_data(on)));
        let w = weak.clone();
        state.on_set_network(move |on| call(&w, |b| b.set_network(on)));
        let w = weak.clone();
        state.on_set_address(move |ip| call(&w, |b| b.set_address(ip.as_str())));
        let w = weak;
        state.on_restore_widget(move || call(&w, |b| b.restore_widget()));

        if bridge.config.borrow().obs.enabled {
            bridge.start_worker();
        }
        bridge
    }

    /// Called whenever the current track changes.
    pub fn on_track_changed(&self, track: Option<&TrackInfo>) {
        *self.track.borrow_mut() = track.map(|t| NowPlaying {
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            cover: t.cover.clone(),
        });
        // A new song starts at the top; the player's own length, when it
        // arrives, replaces the library's.
        self.position.set((0.0, now_playing::wall_clock_ms()));
        self.duration
            .set(track.and_then(|t| t.duration_secs).filter(|d| *d > 0.0));
        self.publish(false);
        self.sync_sound();
    }

    /// Called whenever playback starts, pauses or stops.
    pub fn on_state_changed(&self, state: PlaybackState) {
        self.playing.set(state == PlaybackState::Playing);
        self.publish(false);
        self.sync_sound();
    }

    /// Called with every position refresh. Rewrites the files only when the
    /// overlay's clock is off (a seek) or the length became known.
    pub fn on_position(&self, position: f64, duration: Option<f64>) {
        let at_ms = now_playing::wall_clock_ms();
        self.position.set((position, at_ms));
        if let Some(duration) = duration.filter(|d| *d > 0.0) {
            self.duration.set(Some(duration));
        }
        let Some(sent) = self.sent_timing.get() else {
            return;
        };
        let moved = if sent.playing {
            i64::try_from(at_ms.saturating_sub(sent.at_ms)).unwrap_or(i64::MAX)
        } else {
            0
        };
        let expected = i64::try_from(sent.position_ms)
            .unwrap_or(i64::MAX)
            .saturating_add(moved);
        let actual = i64::try_from(secs_to_ms(position)).unwrap_or(i64::MAX);
        let length_known = sent.duration_ms.is_none() && self.duration.get().is_some();
        if (expected - actual).abs() > DRIFT_MS || length_known {
            self.publish(true);
        }
    }

    /// Hides the song and stops the writer (on exit).
    pub fn shutdown(&self) {
        self.stop_sound();
        if let Some(worker) = self.worker.borrow_mut().take() {
            worker.stop();
        }
        if let Some(server) = self.server.borrow_mut().take() {
            server.finish();
        }
    }

    /// Sends the song to show, unless it is what the files already hold
    /// and `force` is off.
    fn publish(&self, force: bool) {
        let worker = self.worker.borrow();
        let Some(worker) = worker.as_ref() else {
            return;
        };
        let config = self.config.borrow();
        let playing = self.playing.get();
        let hidden = config.obs.hide_when_paused && !playing;
        let now = if hidden {
            None
        } else {
            self.track.borrow().clone()
        };
        let shown: Shown = (now, config.obs.format.clone(), playing);
        drop(config);
        if !force && self.sent.borrow().as_ref() == Some(&shown) {
            return;
        }
        let timing = shown.0.as_ref().map(|_| self.timing());
        self.sent_timing.set(timing);
        *self.sent.borrow_mut() = Some(shown.clone());
        worker.send(Job::Show(shown.0, shown.1, timing));
    }

    /// Keeps `sound.json` fed while it is wanted and a song plays; silences
    /// it once otherwise.
    fn sync_sound(&self) {
        let active = self.worker.borrow().is_some()
            && self.config.borrow().obs.sound_data
            && self.playing.get()
            && self.track.borrow().is_some();
        if !active {
            self.stop_sound();
            return;
        }
        let weak = self.self_weak.clone();
        self.sound.listen(Listener::Obs, SOUND_FPS, move |stats| {
            if let Some(bridge) = weak.upgrade()
                && let Some(worker) = bridge.worker.borrow().as_ref()
            {
                worker.send(Job::Sound(*stats, true));
            }
        });
    }

    /// Stops the `sound.json` updates, with a last write of silence.
    fn stop_sound(&self) {
        if self.sound.stop(Listener::Obs)
            && let Some(worker) = self.worker.borrow().as_ref()
        {
            worker.send(Job::Sound(SoundStats::default(), false));
        }
    }

    /// Where playback is now, from the latest position sample.
    fn timing(&self) -> Timing {
        let (position, at_ms) = self.position.get();
        Timing {
            position_ms: secs_to_ms(position),
            duration_ms: self.duration.get().map(secs_to_ms),
            playing: self.playing.get(),
            at_ms,
        }
    }

    fn folder(&self) -> PathBuf {
        self.config
            .borrow()
            .obs
            .resolved_folder(&self.default_folder)
    }

    fn start_worker(&self) {
        let Some(worker) = Worker::start(self.folder(), self.window.clone()) else {
            return;
        };
        worker.send(Job::InstallWidgets(false));
        worker.send(Job::SoundData(self.config.borrow().obs.sound_data));
        *self.worker.borrow_mut() = Some(worker);
        self.sync_server();
        *self.sent.borrow_mut() = None;
        self.sent_timing.set(None);
        self.publish(false);
        self.sync_sound();
    }

    fn stop_worker(&self) {
        self.stop_sound();
        let worker = self.worker.borrow_mut().take();
        if let Some(worker) = worker {
            worker.stop();
        }
        self.set_ui(|state| state.set_status("".into()));
        self.sync_server();
    }

    /// Opens or closes the port for OBS on another PC, as the settings say.
    fn sync_server(&self) {
        // The old one goes first: it may serve another folder, and the port
        // must be free.
        drop(self.server.borrow_mut().take());
        let (wanted, port) = {
            let config = self.config.borrow();
            (config.obs.network, config.obs.port)
        };
        if !wanted || self.worker.borrow().is_none() {
            return;
        }
        match Server::start(self.folder(), port) {
            Ok(server) => *self.server.borrow_mut() = Some(server),
            Err(e) => {
                log::warn!("cannot open port {port} for OBS: {e}");
                self.set_ui(|state| {
                    state.set_status(trf("Cannot open port {}: {}", &[&port, &e]).into());
                });
            }
        }
    }

    /// Picks which of this PC's addresses is offered for OBS.
    fn set_address(&self, address: &str) {
        self.update_config(|config| config.obs.address = address.parse().ok());
        self.show_settings();
    }

    fn set_network(&self, on: bool) {
        self.update_config(|config| config.obs.network = on);
        self.set_ui(|state| state.set_status("".into()));
        self.sync_server();
        self.show_settings();
    }

    fn set_enabled(&self, on: bool) {
        self.update_config(|config| config.obs.enabled = on);
        if on {
            self.start_worker();
        } else {
            self.stop_worker();
        }
        self.show_settings();
    }

    fn set_format(&self, format: &str) {
        self.update_config(|config| {
            config.obs.format = format.to_owned();
            config.sanitize();
        });
        self.show_settings();
        self.publish(false);
    }

    fn set_hide_when_paused(&self, on: bool) {
        self.update_config(|config| config.obs.hide_when_paused = on);
        self.show_settings();
        self.publish(false);
    }

    fn set_sound_data(&self, on: bool) {
        self.update_config(|config| config.obs.sound_data = on);
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.send(Job::SoundData(on));
        }
        self.show_settings();
        // Rewrites nowplaying.json even if the song is the same, so the
        // overlays learn whether to read sound.json.
        self.publish(true);
        self.sync_sound();
    }

    /// Picks the overlay whose path is offered for OBS.
    fn set_style(&self, file: &str) {
        self.update_config(|config| config.obs.style = file.to_owned());
        self.show_settings();
        self.show_shot(false);
    }

    fn import_styles(&self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(tr("Import OBS overlays"))
            .add_filter(tr("OBS overlays"), &["html", "zip"]);
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        let Some(sources) = dialog.pick_files() else {
            return;
        };
        let folder = self.folder();
        let mut names = Vec::new();
        let mut problem = None;
        for source in &sources {
            match obs_import::import(source, &folder) {
                Ok(added) => names.extend(added),
                Err(e) => {
                    log::warn!("cannot import {}: {e:?}", source.display());
                    problem = Some(e.text());
                }
            }
        }
        if let Some(name) = names.first() {
            self.set_style(name);
        }
        let notice = problem.unwrap_or_else(|| trf("Imported: {}", &[&names.join(", ")]));
        self.set_ui(|state| state.set_notice(notice.into()));
    }

    /// Sends the user's overlay in use to the Recycle Bin. Only its page:
    /// other overlays may share its pictures.
    fn delete_style(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let name = window.global::<ObsState>().get_style();
        let folder = self.folder();
        if !now_playing::own_widgets(&folder).contains(&name.to_string()) {
            return;
        }
        let notice = match overlay_files::recycle(&folder.join(name.as_str())) {
            Ok(()) => {
                self.set_style(WIDGET_FILE);
                trf("{} is in the Recycle Bin.", &[&name])
            }
            Err(e) => {
                log::warn!("cannot delete {name}: {e}");
                trf("Could not delete {}: {}", &[&name, &e])
            }
        };
        self.set_ui(|state| state.set_notice(notice.into()));
    }

    /// Shows the picture of the user's overlay in use, taking it first when
    /// there is none of its current version or `retake` asks for a new one.
    fn show_shot(&self, retake: bool) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ObsState>();
        let style = state.get_style();
        state.set_shot_ready(false);
        state.set_shot(Image::default());
        state.set_shot_error("".into());
        if now_playing::WIDGETS.iter().any(|(file, _)| style == *file) {
            state.set_shot_busy(false);
            return;
        }
        let overlay = self.folder().join(style.as_str());
        if !retake
            && let Some(path) = shot::shot_path(&overlay, &self.shots)
            && path.is_file()
            && let Ok(image) = Image::load_from_path(&path)
        {
            state.set_shot(image);
            state.set_shot_ready(true);
            state.set_shot_busy(false);
            return;
        }
        state.set_shot_busy(true);
        if self.shooting.get() {
            // `shot_done` looks at the style again.
            return;
        }
        // The song on screen, else a made-up one.
        let song = self.track.borrow().clone().unwrap_or_else(|| NowPlaying {
            title: tr("Song title").into(),
            artist: Some(tr("Artist").into()),
            ..NowPlaying::default()
        });
        let shots = self.shots.clone();
        // The bridge lives on this thread only: the window calls it back.
        let window = self.window.clone();
        let taken = overlay.clone();
        let spawned = std::thread::Builder::new()
            .name("obs-preview".into())
            .spawn(move || {
                let result = shot::take_shot(&taken, &shots, &song).map(|_| ());
                let _ = window.upgrade_in_event_loop(move |window| {
                    let error = match result {
                        Ok(()) => String::new(),
                        Err(e) => {
                            log::warn!("no picture of {}: {e:?}", taken.display());
                            shot_error_text(&e)
                        }
                    };
                    let file = taken.file_name().unwrap_or_default().to_string_lossy();
                    window
                        .global::<ObsState>()
                        .invoke_shot_done(file.as_ref().into(), error.into());
                });
            });
        match spawned {
            Ok(_) => self.shooting.set(true),
            Err(e) => {
                state.set_shot_busy(false);
                state.set_shot_error(trf("Could not take the picture: {}", &[&e]).into());
            }
        }
    }

    /// A picture of `file` was taken, or not (`error`).
    fn shot_done(&self, file: &str, error: SharedString) {
        self.shooting.set(false);
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ObsState>();
        if state.get_style() == file && !error.is_empty() {
            state.set_shot_busy(false);
            state.set_shot_error(error);
        } else {
            // Ready, or another style was picked meanwhile.
            self.show_shot(false);
        }
    }

    fn choose_folder(&self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(tr("Folder for OBS files"))
            .set_directory(self.folder());
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        let Some(folder) = dialog.pick_folder() else {
            return;
        };
        if folder == self.folder() {
            return;
        }
        let running = self.worker.borrow().is_some();
        if running {
            // Clear the old folder so a source still pointing at it goes blank.
            self.stop_worker();
        }
        self.update_config(|config| config.obs.folder = Some(folder));
        if running {
            self.start_worker();
        }
        self.show_settings();
    }

    fn open_folder(&self) {
        let folder = self.folder();
        if let Err(e) = std::fs::create_dir_all(&folder) {
            self.set_ui(|state| {
                state.set_status(trf("Cannot create {}: {}", &[&folder.display(), &e]).into());
            });
            return;
        }
        if let Err(e) = open_in_file_manager(&folder) {
            log::warn!("cannot open {}: {e}", folder.display());
        }
    }

    fn restore_widget(&self) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.send(Job::InstallWidgets(true));
            self.set_ui(|state| state.set_notice(tr("Widgets restored.").into()));
        }
    }

    fn update_config(&self, change: impl FnOnce(&mut Config)) {
        let mut config = self.config.borrow_mut();
        change(&mut config);
        if let Err(e) = config.save(&self.config_path) {
            log::warn!("cannot save config: {e}");
        }
    }

    fn show_settings(&self) {
        let config = self.config.borrow();
        let obs = &config.obs;
        let folder = obs.resolved_folder(&self.default_folder);
        let (enabled, format, hide) = (obs.enabled, obs.format.clone(), obs.hide_when_paused);
        let sound = obs.sound_data;
        let (network, picked) = (obs.network, obs.address);
        let chosen = obs.style.clone();
        drop(config);
        let own = now_playing::own_widgets(&folder);
        // A style that was deleted gives way to the default one.
        let known =
            own.contains(&chosen) || now_playing::WIDGETS.iter().any(|(file, _)| *file == chosen);
        let style = if known {
            chosen
        } else {
            WIDGET_FILE.to_owned()
        };
        // What to paste into OBS: an address while the port is open, else a path.
        let port = self.server.borrow().as_ref().map(Server::port);
        let addresses = port.map(|_| server::local_addresses()).unwrap_or_default();
        // One that is gone (another network, a new address) gives way to the
        // default one.
        let chosen = picked
            .filter(|ip| addresses.contains(ip))
            .or_else(|| addresses.first().copied());
        let address = port
            .zip(chosen)
            .map(|(port, ip)| server::overlay_url(ip, port, &style));
        let chosen: SharedString = chosen.map(|ip| ip.to_string()).unwrap_or_default().into();
        let addresses: Vec<SharedString> =
            addresses.iter().map(|ip| ip.to_string().into()).collect();
        let by_address = address.is_some();
        // Same port and file, without the numbers of the PC.
        let masked_path = address
            .as_deref()
            .map(|address| address.replacen(chosen.as_str(), MASKED_ADDRESS, 1))
            .unwrap_or_default();
        let widget_path = address.unwrap_or_else(|| folder.join(&style).display().to_string());
        let own: Vec<SharedString> = own.into_iter().map(SharedString::from).collect();
        self.set_ui(|state| {
            state.set_enabled(enabled);
            state.set_folder(folder.display().to_string().into());
            state.set_widget_path(widget_path.into());
            state.set_by_address(by_address);
            state.set_masked_path(masked_path.into());
            state.set_network(network);
            state.set_addresses(ModelRc::new(VecModel::from(addresses)));
            state.set_address(chosen);
            state.set_style(style.into());
            state.set_own_styles(ModelRc::new(VecModel::from(own)));
            state.set_format(format.into());
            state.set_hide_when_paused(hide);
            state.set_sound_data(sound);
            state.set_notice("".into());
        });
    }

    fn set_ui(&self, apply: impl FnOnce(&ObsState<'_>)) {
        if let Some(window) = self.window.upgrade() {
            apply(&window.global::<ObsState>());
        }
    }
}

impl Drop for ObsBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// `obs` next to the program when writable, else in the data folder.
fn program_folder_default(data_dir: &Path) -> PathBuf {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    now_playing::default_folder(exe_dir, data_dir)
}

fn shot_error_text(error: &ShotError) -> String {
    match error {
        ShotError::NoBrowser => {
            tr("The picture needs Edge, Chrome or Brave, and none is installed.").into()
        }
        ShotError::Blank => tr("This style drew nothing.").into(),
        ShotError::Failed(reason) => trf("Could not take the picture: {}", &[reason]),
    }
}

/// Seconds to whole milliseconds; negative or broken values give 0.
fn secs_to_ms(secs: f64) -> u64 {
    if secs.is_finite() && secs > 0.0 {
        // Saturating float-to-int cast; song lengths are far below the limit.
        (secs * 1000.0).round() as u64
    } else {
        0
    }
}

fn call(bridge: &Weak<ObsBridge>, action: impl FnOnce(&ObsBridge)) {
    if let Some(bridge) = bridge.upgrade() {
        action(&bridge);
    }
}

#[cfg(windows)]
fn open_in_file_manager(folder: &Path) -> std::io::Result<()> {
    // Explorer returns exit code 1 even on success: only spawning matters.
    std::process::Command::new("explorer")
        .arg(folder)
        .spawn()
        .map(|_| ())
}

#[cfg(not(windows))]
fn open_in_file_manager(folder: &Path) -> std::io::Result<()> {
    std::process::Command::new("xdg-open")
        .arg(folder)
        .spawn()
        .map(|_| ())
}
