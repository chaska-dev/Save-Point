//! Glue between the Slint UI and the player thread.
//!
//! UI callbacks become [`PlayerCommand`]s. Player events arrive on the player
//! thread, are queued in a channel, and the UI thread is woken with
//! `invoke_from_event_loop` to apply them. The playback position is polled
//! with a timer only while something is playing.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use music_core::library::SessionState;
use music_core::library::covers::load_large_cover;
use music_core::model::TrackInfo;
use music_core::playback::{
    NowPlaying, PlaybackState, Player, PlayerCommand, PlayerEvent, QueueSnapshot,
    RepeatMode as CoreRepeat,
};
use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelTracker, Rgb8Pixel, SharedPixelBuffer,
    SharedString, Timer, TimerMode,
};

use crate::covers::load_cover;
use crate::format::{format_time, subtitle};
use crate::media_controls::SystemMediaControls;
use crate::{AppWindow, PlayerState, QueueRow, RepeatMode};

/// How often the position is refreshed while playing.
const POSITION_REFRESH: Duration = Duration::from_millis(250);

/// Delay before re-reading the position after a seek.
const SEEK_SETTLE: Duration = Duration::from_millis(80);

/// How long an error message stays visible.
const ERROR_VISIBLE: Duration = Duration::from_secs(6);

/// Largest edge of the cover decoded for the expanded now playing, in
/// pixels (sharp at the view's largest size on a 150 % display).
const LARGE_COVER_EDGE: u32 = 640;

thread_local! {
    static BRIDGE: RefCell<Option<Rc<UiBridge>>> = const { RefCell::new(None) };
}

pub struct UiBridge {
    window: slint::Weak<AppWindow>,
    player: Player,
    events: Receiver<PlayerEvent>,
    queue_model: Rc<QueueModel>,
    media: RefCell<Option<SystemMediaControls>>,
    position_timer: Timer,
    error_timer: Timer,
    state: Cell<PlaybackState>,
    volume: Cell<f32>,
    muted: Cell<bool>,
    repeat: Cell<CoreRepeat>,
    current_index: Cell<Option<usize>>,
    shuffle: Cell<bool>,
    /// Notified on the UI thread whenever the current track changes.
    track_listener: RefCell<Option<TrackListener>>,
    /// Notified on the UI thread whenever playback starts, pauses or stops.
    state_listener: RefCell<Option<StateListener>>,
    /// Notified on the UI thread with every position refresh.
    position_listener: RefCell<Option<PositionListener>>,
    /// File of the song that is playing.
    current_path: RefCell<Option<PathBuf>>,
    /// Latest large-cover load; older loads that finish late are dropped.
    large_cover_request: Cell<u64>,
}

/// Callback for current-track changes (e.g. to refresh the favorite heart).
pub type TrackListener = Box<dyn Fn(Option<&TrackInfo>)>;

/// Callback for playback state changes (e.g. to hide the OBS overlay).
pub type StateListener = Box<dyn Fn(PlaybackState)>;

/// Callback for position refreshes: position and length in seconds (e.g.
/// to keep the OBS overlay's progress bar in step after a seek).
pub type PositionListener = Box<dyn Fn(f64, Option<f64>)>;

impl UiBridge {
    /// Starts the player and connects it to `window`.
    pub fn install(window: &AppWindow, volume: f32) -> std::io::Result<Rc<Self>> {
        let (sender, events) = mpsc::channel();
        let player = Player::spawn(volume, move |event| {
            if sender.send(event).is_ok() {
                let _ = slint::invoke_from_event_loop(|| {
                    BRIDGE.with(|cell| {
                        let bridge = cell.borrow().clone();
                        if let Some(bridge) = bridge {
                            bridge.drain_events();
                        }
                    });
                });
            }
        })?;

        let queue_model = Rc::new(QueueModel::default());
        let state = window.global::<PlayerState>();
        state.set_queue(queue_model.clone().into());
        state.set_volume(volume);

        let bridge = Rc::new(Self {
            window: window.as_weak(),
            player,
            events,
            queue_model,
            media: RefCell::new(None),
            position_timer: Timer::default(),
            error_timer: Timer::default(),
            state: Cell::new(PlaybackState::Stopped),
            volume: Cell::new(volume),
            muted: Cell::new(false),
            repeat: Cell::new(CoreRepeat::Off),
            current_index: Cell::new(None),
            shuffle: Cell::new(false),
            track_listener: RefCell::new(None),
            state_listener: RefCell::new(None),
            position_listener: RefCell::new(None),
            current_path: RefCell::new(None),
            large_cover_request: Cell::new(0),
        });
        bridge.wire_callbacks(window);
        BRIDGE.with(|cell| *cell.borrow_mut() = Some(bridge.clone()));
        Ok(bridge)
    }

    /// Hooks up OS media keys / overlay. Call after the window is shown.
    pub fn attach_media_controls(&self, hwnd: Option<*mut std::ffi::c_void>) {
        let controls = SystemMediaControls::new(hwnd, self.player.command_sender());
        *self.media.borrow_mut() = controls;
    }

    /// Registers the listener for current-track changes.
    pub fn set_track_listener(&self, listener: TrackListener) {
        *self.track_listener.borrow_mut() = Some(listener);
    }

    /// Registers the listener for playback state changes.
    pub fn set_state_listener(&self, listener: StateListener) {
        *self.state_listener.borrow_mut() = Some(listener);
    }

    /// Registers the listener for position refreshes.
    pub fn set_position_listener(&self, listener: PositionListener) {
        *self.position_listener.borrow_mut() = Some(listener);
    }

    /// Sound statistics of what is playing (off until a skin asks).
    pub fn sound_levels(&self) -> std::sync::Arc<music_core::audio::levels::SoundLevels> {
        self.player.sound_levels()
    }

    /// A command channel for other parts of the UI (e.g. the library).
    pub fn command_sender(&self) -> std::sync::mpsc::Sender<PlayerCommand> {
        self.player.command_sender()
    }

    /// Queue, position and modes to restore at the next start.
    pub fn session_state(&self) -> SessionState {
        SessionState {
            queue: self.queue_model.paths(),
            current: self.current_index.get(),
            position_secs: self.player.position_secs(),
            shuffle: self.shuffle.get(),
            repeat: self.repeat.get(),
        }
    }

    /// Linear volume as chosen by the user (ignores mute).
    pub fn volume(&self) -> f32 {
        self.volume.get()
    }

    /// Releases the bridge so the player thread stops with it.
    pub fn uninstall() {
        BRIDGE.with(|cell| cell.borrow_mut().take());
    }

    fn wire_callbacks(self: &Rc<Self>, window: &AppWindow) {
        let state = window.global::<PlayerState>();
        let weak = Rc::downgrade(self);

        state.on_toggle_play(with(&weak, |b| b.player.send(PlayerCommand::TogglePlay)));
        state.on_next(with(&weak, |b| b.player.send(PlayerCommand::Next)));
        state.on_previous(with(&weak, |b| b.player.send(PlayerCommand::Previous)));
        state.on_toggle_shuffle(with(&weak, |b| {
            if let Some(window) = b.window.upgrade() {
                let enabled = !window.global::<PlayerState>().get_shuffle();
                b.player.send(PlayerCommand::SetShuffle(enabled));
            }
        }));
        state.on_cycle_repeat(with(&weak, |b| {
            b.player
                .send(PlayerCommand::SetRepeat(b.repeat.get().cycled()));
        }));
        state.on_clear_queue(with(&weak, |b| b.player.send(PlayerCommand::Clear)));
        state.on_toggle_mute(with(&weak, |b| {
            b.muted.set(!b.muted.get());
            b.apply_volume();
        }));
        state.on_dismiss_error(with(&weak, |b| b.clear_error()));

        let w = weak.clone();
        state.on_seek(move |secs| {
            if let Some(b) = w.upgrade() {
                b.seek(f64::from(secs));
            }
        });
        let w = weak.clone();
        state.on_set_volume(move |volume| {
            if let Some(b) = w.upgrade() {
                b.volume.set(volume.clamp(0.0, 1.0));
                b.muted.set(false);
                b.apply_volume();
            }
        });
        let w = weak.clone();
        state.on_play_index(move |index| {
            if let (Some(b), Ok(index)) = (w.upgrade(), usize::try_from(index)) {
                b.player.send(PlayerCommand::PlayIndex(index));
            }
        });
        let w = weak.clone();
        state.on_remove_index(move |index| {
            if let (Some(b), Ok(index)) = (w.upgrade(), usize::try_from(index)) {
                b.player.send(PlayerCommand::Remove(index));
            }
        });
        let w = weak.clone();
        state.on_move_item(move |from, to| {
            if let (Some(b), Ok(from), Ok(to)) =
                (w.upgrade(), usize::try_from(from), usize::try_from(to))
            {
                b.player.send(PlayerCommand::Move { from, to });
            }
        });
        state.on_format_time(|secs| format_time(f64::from(secs)).into());
        state.on_expanded_changed(with(&weak, |b| b.refresh_large_cover()));
    }

    /// Loads the large cover of the song that is playing while the expanded
    /// now playing or the mini player is shown (decoded on a worker
    /// thread), and frees it when neither is.
    fn refresh_large_cover(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<PlayerState>();
        let request = self.large_cover_request.get().wrapping_add(1);
        self.large_cover_request.set(request);
        state.set_has_large_cover(false);
        state.set_large_cover(Image::default());
        if !(state.get_expanded() || state.get_mini()) {
            return;
        }
        let Some(path) = self.current_path.borrow().clone() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("large-cover".into())
            .spawn(move || {
                let Some(cover) = load_large_cover(&path, LARGE_COVER_EDGE) else {
                    return;
                };
                let buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                    &cover.pixels,
                    cover.width,
                    cover.height,
                );
                let _ = slint::invoke_from_event_loop(move || {
                    BRIDGE.with(|cell| {
                        let bridge = cell.borrow().clone();
                        if let Some(bridge) = bridge {
                            bridge.show_large_cover(request, buffer);
                        }
                    });
                });
            });
        if let Err(e) = spawned {
            log::warn!("cannot load the large cover: {e}");
        }
    }

    fn show_large_cover(&self, request: u64, buffer: SharedPixelBuffer<Rgb8Pixel>) {
        if request != self.large_cover_request.get() {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<PlayerState>();
            if state.get_expanded() || state.get_mini() {
                state.set_large_cover(Image::from_rgb8(buffer));
                state.set_has_large_cover(true);
            }
        }
    }

    fn drain_events(&self) {
        while let Ok(event) = self.events.try_recv() {
            self.apply_event(event);
        }
    }

    fn apply_event(&self, event: PlayerEvent) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<PlayerState>();
        match event {
            PlayerEvent::State(playback) => {
                self.state.set(playback);
                state.set_playing(playback == PlaybackState::Playing);
                if playback == PlaybackState::Playing {
                    if !self.position_timer.running() {
                        let weak = self.self_weak();
                        self.position_timer.start(
                            TimerMode::Repeated,
                            POSITION_REFRESH,
                            move || {
                                if let Some(b) = weak.upgrade() {
                                    b.refresh_position();
                                }
                            },
                        );
                    }
                } else {
                    self.position_timer.stop();
                }
                self.refresh_position();
                self.sync_media_state();
                if let Some(listener) = self.state_listener.borrow().as_ref() {
                    listener(playback);
                }
            }
            PlayerEvent::Track(now_playing) => {
                self.show_track(&state, now_playing.as_ref());
                if let Some(media) = self.media.borrow_mut().as_mut() {
                    media.set_track(now_playing.as_ref());
                }
                if let Some(listener) = self.track_listener.borrow().as_ref() {
                    listener(now_playing.as_ref().map(|now| &now.track));
                }
                self.sync_media_state();
            }
            PlayerEvent::Queue(snapshot) => self.show_queue(&state, snapshot),
            PlayerEvent::Error(message) => self.show_error(&state, message),
        }
    }

    fn show_track(&self, state: &PlayerState<'_>, now_playing: Option<&NowPlaying>) {
        match now_playing {
            Some(now) => {
                state.set_has_track(true);
                state.set_title(now.track.title.as_str().into());
                state.set_subtitle(subtitle(&now.track).into());
                state.set_artist(now.track.artist.as_deref().unwrap_or_default().into());
                state.set_album(now.track.album.as_deref().unwrap_or_default().into());
                state.set_duration(now.duration_secs.unwrap_or(0.0) as f32);
                state.set_current_index(index_to_i32(now.index));
                self.current_index.set(Some(now.index));
                let cover = now.track.cover.as_deref().and_then(load_cover);
                state.set_has_cover(cover.is_some());
                state.set_cover(cover.unwrap_or_default());
                *self.current_path.borrow_mut() = Some(now.track.path.clone());
            }
            None => {
                state.set_has_track(false);
                state.set_title(SharedString::default());
                state.set_subtitle(SharedString::default());
                state.set_artist(SharedString::default());
                state.set_album(SharedString::default());
                state.set_duration(0.0);
                state.set_position(0.0);
                state.set_current_index(-1);
                state.set_has_cover(false);
                state.set_cover(slint::Image::default());
                self.current_index.set(None);
                *self.current_path.borrow_mut() = None;
            }
        }
        self.refresh_large_cover();
    }

    fn show_queue(&self, state: &PlayerState<'_>, snapshot: QueueSnapshot) {
        let count = snapshot.items.len();
        self.queue_model.set(snapshot.items);
        state.set_current_index(snapshot.current.map_or(-1, index_to_i32));
        state.set_shuffle(snapshot.shuffle);
        self.current_index.set(snapshot.current);
        self.shuffle.set(snapshot.shuffle);
        self.repeat.set(snapshot.repeat);
        state.set_repeat(match snapshot.repeat {
            CoreRepeat::Off => RepeatMode::Off,
            CoreRepeat::All => RepeatMode::All,
            CoreRepeat::One => RepeatMode::One,
        });
        debug_assert_eq!(self.queue_model.row_count(), count);
    }

    fn show_error(&self, state: &PlayerState<'_>, message: String) {
        state.set_error_message(message.into());
        let weak = self.self_weak();
        self.error_timer
            .start(TimerMode::SingleShot, ERROR_VISIBLE, move || {
                if let Some(b) = weak.upgrade() {
                    b.clear_error();
                }
            });
    }

    fn clear_error(&self) {
        self.error_timer.stop();
        if let Some(window) = self.window.upgrade() {
            window
                .global::<PlayerState>()
                .set_error_message(SharedString::default());
        }
    }

    fn refresh_position(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<PlayerState>();
        let position = self.player.position_secs();
        let duration = self.player.duration_secs();
        state.set_position(position as f32);
        if let Some(duration) = duration {
            state.set_duration(duration as f32);
        }
        if let Some(listener) = self.position_listener.borrow().as_ref() {
            listener(position, duration);
        }
    }

    fn seek(&self, secs: f64) {
        self.player.send(PlayerCommand::Seek(secs));
        if let Some(window) = self.window.upgrade() {
            window.global::<PlayerState>().set_position(secs as f32);
        }
        let weak = self.self_weak();
        Timer::single_shot(SEEK_SETTLE, move || {
            if let Some(b) = weak.upgrade() {
                b.refresh_position();
                b.sync_media_state();
            }
        });
    }

    fn apply_volume(&self) {
        let effective = if self.muted.get() {
            0.0
        } else {
            self.volume.get()
        };
        self.player.send(PlayerCommand::SetVolume(effective));
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<PlayerState>();
            state.set_volume(self.volume.get());
            state.set_muted(self.muted.get());
        }
    }

    fn sync_media_state(&self) {
        if let Some(media) = self.media.borrow_mut().as_mut() {
            media.set_state(self.state.get(), self.player.position_secs());
        }
    }

    fn self_weak(&self) -> Weak<Self> {
        BRIDGE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(Rc::downgrade)
                .unwrap_or_default()
        })
    }
}

/// The queue as the UI shows it. Songs are shared with the player, and a row
/// is only written out when it comes into view.
#[derive(Default)]
struct QueueModel {
    items: RefCell<Vec<Arc<TrackInfo>>>,
    notify: ModelNotify,
}

impl QueueModel {
    fn set(&self, items: Vec<Arc<TrackInfo>>) {
        *self.items.borrow_mut() = items;
        self.notify.reset();
    }

    fn paths(&self) -> Vec<PathBuf> {
        self.items.borrow().iter().map(|t| t.path.clone()).collect()
    }
}

impl Model for QueueModel {
    type Data = QueueRow;

    fn row_count(&self) -> usize {
        self.items.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<QueueRow> {
        self.items.borrow().get(row).map(|track| queue_row(track))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

/// Wraps a bridge action into a UI callback holding only a weak reference.
fn with(weak: &Weak<UiBridge>, action: impl Fn(&UiBridge) + 'static) -> impl Fn() + 'static {
    let weak = weak.clone();
    move || {
        if let Some(bridge) = weak.upgrade() {
            action(&bridge);
        }
    }
}

fn queue_row(track: &TrackInfo) -> QueueRow {
    QueueRow {
        title: track.title.as_str().into(),
        subtitle: subtitle(track).into(),
        duration: track
            .duration_secs
            .map(format_time)
            .unwrap_or_default()
            .into(),
    }
}

fn index_to_i32(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}
