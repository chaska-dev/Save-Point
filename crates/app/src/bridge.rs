//! Glue between the Slint UI and the player thread.
//!
//! UI callbacks become [`PlayerCommand`]s. Player events arrive on the player
//! thread, are queued in a channel, and the UI thread is woken with
//! `invoke_from_event_loop` to apply them. The playback position is polled
//! with a timer only while something is playing.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use music_core::files::collect_audio_files;
use music_core::model::{SUPPORTED_EXTENSIONS, TrackInfo};
use music_core::playback::{
    NowPlaying, PlaybackState, Player, PlayerCommand, PlayerEvent, QueueSnapshot,
    RepeatMode as CoreRepeat,
};
use slint::{ComponentHandle, Model, SharedString, Timer, TimerMode, VecModel};

use crate::media_controls::SystemMediaControls;
use crate::{AppWindow, PlayerState, QueueRow, RepeatMode};

/// How often the position is refreshed while playing.
const POSITION_REFRESH: Duration = Duration::from_millis(250);

/// Delay before re-reading the position after a seek.
const SEEK_SETTLE: Duration = Duration::from_millis(80);

/// How long an error message stays visible.
const ERROR_VISIBLE: Duration = Duration::from_secs(6);

thread_local! {
    static BRIDGE: RefCell<Option<Rc<UiBridge>>> = const { RefCell::new(None) };
}

pub struct UiBridge {
    window: slint::Weak<AppWindow>,
    player: Player,
    events: Receiver<PlayerEvent>,
    queue_model: Rc<VecModel<QueueRow>>,
    media: RefCell<Option<SystemMediaControls>>,
    position_timer: Timer,
    error_timer: Timer,
    state: Cell<PlaybackState>,
    volume: Cell<f32>,
    muted: Cell<bool>,
    repeat: Cell<CoreRepeat>,
}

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

        let queue_model = Rc::new(VecModel::<QueueRow>::default());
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

    /// Replaces the queue with the given files/folders and starts playing.
    pub fn open_paths(&self, paths: &[PathBuf]) {
        let tracks = tracks_from_paths(paths);
        if tracks.is_empty() {
            return;
        }
        self.player.send(PlayerCommand::SetQueue {
            tracks,
            start: 0,
            position_secs: 0.0,
            play: true,
        });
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
        state.on_add_files(with(&weak, |b| b.pick_files()));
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
            }
            PlayerEvent::Track(now_playing) => {
                self.show_track(&state, now_playing.as_ref());
                if let Some(media) = self.media.borrow_mut().as_mut() {
                    media.set_track(now_playing.as_ref());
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
                state.set_duration(now.duration_secs.unwrap_or(0.0) as f32);
                state.set_current_index(index_to_i32(now.index));
            }
            None => {
                state.set_has_track(false);
                state.set_title(SharedString::default());
                state.set_subtitle(SharedString::default());
                state.set_duration(0.0);
                state.set_position(0.0);
                state.set_current_index(-1);
            }
        }
    }

    fn show_queue(&self, state: &PlayerState<'_>, snapshot: QueueSnapshot) {
        let rows: Vec<QueueRow> = snapshot.items.iter().map(queue_row).collect();
        self.queue_model.set_vec(rows);
        state.set_current_index(snapshot.current.map_or(-1, index_to_i32));
        state.set_shuffle(snapshot.shuffle);
        self.repeat.set(snapshot.repeat);
        state.set_repeat(match snapshot.repeat {
            CoreRepeat::Off => RepeatMode::Off,
            CoreRepeat::All => RepeatMode::All,
            CoreRepeat::One => RepeatMode::One,
        });
        debug_assert_eq!(self.queue_model.row_count(), snapshot.items.len());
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
        state.set_position(self.player.position_secs() as f32);
        if let Some(duration) = self.player.duration_secs() {
            state.set_duration(duration as f32);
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

    fn pick_files(&self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Add music")
            .add_filter("Audio", SUPPORTED_EXTENSIONS);
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        if let Some(files) = dialog.pick_files() {
            let tracks = tracks_from_paths(&files);
            if !tracks.is_empty() {
                self.player.send(PlayerCommand::Append(tracks));
            }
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

/// Wraps a bridge action into a UI callback holding only a weak reference.
fn with(weak: &Weak<UiBridge>, action: impl Fn(&UiBridge) + 'static) -> impl Fn() + 'static {
    let weak = weak.clone();
    move || {
        if let Some(bridge) = weak.upgrade() {
            action(&bridge);
        }
    }
}

fn tracks_from_paths(paths: &[PathBuf]) -> Vec<TrackInfo> {
    collect_audio_files(paths)
        .into_iter()
        .map(TrackInfo::from_path)
        .collect()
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

/// "Artist — Album", whichever parts are known.
fn subtitle(track: &TrackInfo) -> String {
    match (track.artist.as_deref(), track.album.as_deref()) {
        (Some(artist), Some(album)) => format!("{artist} — {album}"),
        (Some(artist), None) => artist.to_owned(),
        (None, Some(album)) => album.to_owned(),
        (None, None) => String::new(),
    }
}

fn index_to_i32(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// Formats seconds as `m:ss`, or `h:mm:ss` from one hour on.
pub fn format_time(secs: f64) -> String {
    let total = if secs.is_finite() && secs > 0.0 {
        secs.floor() as u64
    } else {
        0
    };
    let (hours, minutes, seconds) = (total / 3600, (total / 60) % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(9.9), "0:09");
        assert_eq!(format_time(65.0), "1:05");
        assert_eq!(format_time(3_725.0), "1:02:05");
        assert_eq!(format_time(-3.0), "0:00");
        assert_eq!(format_time(f64::NAN), "0:00");
    }

    #[test]
    fn subtitle_joins_known_parts() {
        let mut track = TrackInfo::from_path("x.mp3");
        assert_eq!(subtitle(&track), "");
        track.artist = Some("A".into());
        assert_eq!(subtitle(&track), "A");
        track.album = Some("B".into());
        assert_eq!(subtitle(&track), "A — B");
    }
}
