//! Playback preferences chosen in Settings: the crossfade between songs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use music_core::Config;
use music_core::config::{MAX_CROSSFADE_SECS, MIN_CROSSFADE_SECS, PlaybackConfig};
use music_core::playback::PlayerCommand;
use slint::ComponentHandle;

use crate::{AppWindow, PlayerState};

struct PlaybackSettings {
    window: slint::Weak<AppWindow>,
    config: Rc<RefCell<Config>>,
    config_file: PathBuf,
    commands: Sender<PlayerCommand>,
}

/// Shows and applies the saved preferences, and follows their changes.
pub fn install(
    window: &AppWindow,
    config: Rc<RefCell<Config>>,
    config_file: PathBuf,
    commands: Sender<PlayerCommand>,
) {
    let settings = Rc::new(PlaybackSettings {
        window: window.as_weak(),
        config,
        config_file,
        commands,
    });
    let state = window.global::<PlayerState>();
    state.set_crossfade_min(MIN_CROSSFADE_SECS as i32);
    state.set_crossfade_max(MAX_CROSSFADE_SECS as i32);
    settings.apply();

    let shared = settings.clone();
    state.on_set_crossfade(move |enabled| shared.change(|playback| playback.crossfade = enabled));
    state.on_set_crossfade_secs(move |secs| {
        settings.change(|playback| playback.crossfade_secs = u32::try_from(secs).unwrap_or(0));
    });
}

impl PlaybackSettings {
    /// Edits the preferences, saves them and applies them right away.
    fn change(&self, edit: impl FnOnce(&mut PlaybackConfig)) {
        {
            let mut config = self.config.borrow_mut();
            edit(&mut config.playback);
            config.sanitize();
            crate::system::save_config(&config, &self.config_file);
        }
        self.apply();
    }

    fn apply(&self) {
        let playback = self.config.borrow().playback.clone();
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<PlayerState>();
            state.set_crossfade(playback.crossfade);
            state.set_crossfade_secs(playback.crossfade_secs as i32);
        }
        let secs = playback.active_crossfade_secs();
        if self
            .commands
            .send(PlayerCommand::SetCrossfade(secs))
            .is_err()
        {
            log::warn!("player thread is not running");
        }
    }
}
