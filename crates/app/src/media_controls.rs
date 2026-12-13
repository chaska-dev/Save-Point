//! System media controls: hardware media keys, the Windows media overlay
//! (SMTC) and MPRIS on Linux, via souvlaki.
//!
//! Failures here are logged and otherwise ignored; the player works fine
//! without system integration.

use std::sync::mpsc::Sender;
use std::time::Duration;

use music_core::playback::{NowPlaying, PlaybackState, PlayerCommand};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

/// Step used for "seek forward/backward" requests without an amount.
const SEEK_STEP_SECS: f64 = 10.0;

/// Identifier on the session bus (Linux).
const DBUS_NAME: &str = "music_player";

/// Name shown in the system overlay.
const DISPLAY_NAME: &str = "Save Point";

pub struct SystemMediaControls {
    controls: MediaControls,
}

impl SystemMediaControls {
    /// Creates the controls and routes their events to the player.
    /// `hwnd` is required on Windows and ignored elsewhere.
    pub fn new(
        hwnd: Option<*mut std::ffi::c_void>,
        commands: Sender<PlayerCommand>,
    ) -> Option<Self> {
        // souvlaki panics on Windows without a window handle.
        if cfg!(windows) && hwnd.is_none() {
            log::warn!("media controls skipped: no native window handle");
            return None;
        }
        let config = PlatformConfig {
            display_name: DISPLAY_NAME,
            dbus_name: DBUS_NAME,
            hwnd,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(controls) => controls,
            Err(e) => {
                log::warn!("media controls unavailable: {e:?}");
                return None;
            }
        };
        let attached = controls.attach(move |event| {
            if let Some(command) = command_for(event) {
                let _ = commands.send(command);
            }
        });
        if let Err(e) = attached {
            log::warn!("cannot attach media controls: {e:?}");
            return None;
        }
        Some(Self { controls })
    }

    pub fn set_track(&mut self, now_playing: Option<&NowPlaying>) {
        // souvlaki loads `file://` URLs itself.
        let cover_url = now_playing
            .and_then(|now| now.track.cover.as_ref())
            .filter(|path| path.is_file())
            .map(|path| format!("file://{}", path.display()));
        let result = match now_playing {
            Some(now) => self.controls.set_metadata(MediaMetadata {
                title: Some(&now.track.title),
                artist: now.track.artist.as_deref(),
                album: now.track.album.as_deref(),
                cover_url: cover_url.as_deref(),
                duration: now
                    .duration_secs
                    .filter(|secs| secs.is_finite() && *secs >= 0.0)
                    .map(Duration::from_secs_f64),
            }),
            None => self.controls.set_metadata(MediaMetadata::default()),
        };
        if let Err(e) = result {
            log::debug!("media controls metadata: {e:?}");
        }
    }

    pub fn set_state(&mut self, state: PlaybackState, position_secs: f64) {
        let progress = Some(MediaPosition(Duration::from_secs_f64(
            position_secs.max(0.0),
        )));
        let playback = match state {
            PlaybackState::Playing => MediaPlayback::Playing { progress },
            PlaybackState::Paused => MediaPlayback::Paused { progress },
            PlaybackState::Stopped => MediaPlayback::Stopped,
        };
        if let Err(e) = self.controls.set_playback(playback) {
            log::debug!("media controls playback: {e:?}");
        }
    }
}

fn command_for(event: MediaControlEvent) -> Option<PlayerCommand> {
    Some(match event {
        MediaControlEvent::Play => PlayerCommand::Play,
        MediaControlEvent::Pause => PlayerCommand::Pause,
        MediaControlEvent::Toggle => PlayerCommand::TogglePlay,
        MediaControlEvent::Next => PlayerCommand::Next,
        MediaControlEvent::Previous => PlayerCommand::Previous,
        MediaControlEvent::Stop => PlayerCommand::Stop,
        MediaControlEvent::Seek(direction) => {
            PlayerCommand::SeekBy(signed(direction, SEEK_STEP_SECS))
        }
        MediaControlEvent::SeekBy(direction, amount) => {
            PlayerCommand::SeekBy(signed(direction, amount.as_secs_f64()))
        }
        MediaControlEvent::SetPosition(MediaPosition(position)) => {
            PlayerCommand::Seek(position.as_secs_f64())
        }
        _ => return None,
    })
}

fn signed(direction: SeekDirection, secs: f64) -> f64 {
    match direction {
        SeekDirection::Forward => secs,
        SeekDirection::Backward => -secs,
    }
}
