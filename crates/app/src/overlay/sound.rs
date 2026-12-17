//! Sound statistics for skins that ask for them (`NowPlaying.wants-sound`).
//!
//! Nothing runs for a skin that does not ask: no timer here and no work in
//! the audio callback. For one that does, values are measured and sent only
//! while a song plays and the overlay is shown. The measuring itself is
//! shared with the OBS files ([`SoundHub`]).

use std::cell::RefCell;
use std::rc::Rc;

use music_core::audio::levels::SoundStats;
use slint::{ModelRc, VecModel};
use slint_interpreter::{ComponentInstance, Value};

use super::skins::GLOBAL;
use crate::sound_hub::{self, Listener, SoundHub};

/// Updates a second when the skin does not say.
const DEFAULT_FPS: u32 = 24;
/// Changes smaller than this are not sent (no redraw for nothing).
const MIN_CHANGE: f32 = 0.004;

pub struct SoundFeed {
    hub: Rc<SoundHub>,
    /// Values last sent to the skin.
    sent: RefCell<SoundStats>,
}

impl SoundFeed {
    pub fn new(hub: Rc<SoundHub>) -> Self {
        Self {
            hub,
            sent: RefCell::default(),
        }
    }

    /// Starts or stops the updates to match the skin's wish and the song.
    /// `on_stats` gets the values at the skin's rate while they are on, and
    /// passes them to [`push`](Self::push).
    pub fn sync(
        &self,
        instance: &ComponentInstance,
        active: bool,
        on_stats: impl Fn(&SoundStats) + 'static,
    ) {
        let wants = matches!(
            instance.get_global_property(GLOBAL, "wants-sound"),
            Ok(Value::Bool(true))
        );
        if !(wants && active) {
            self.stop(Some(instance));
            return;
        }
        let fps = match instance.get_global_property(GLOBAL, "sound-fps") {
            // Saturating float-to-int cast, then the hub's own limits.
            Ok(Value::Number(n)) if n.is_finite() => (n.max(1.0) as u32).min(sound_hub::MAX_FPS),
            _ => DEFAULT_FPS,
        };
        self.hub.listen(Listener::Overlay, fps, on_stats);
    }

    /// Stops the updates and, given the skin, sends it silence.
    pub fn stop(&self, instance: Option<&ComponentInstance>) {
        let was_on = self.hub.stop(Listener::Overlay);
        if was_on && let Some(instance) = instance {
            self.push(instance, SoundStats::default());
        }
        if instance.is_none() {
            *self.sent.borrow_mut() = SoundStats::default();
        }
    }

    /// A new skin starts from its sample values: replace them with
    /// silence before it is shown.
    pub fn start_skin(&self, instance: &ComponentInstance) {
        let wants = matches!(
            instance.get_global_property(GLOBAL, "wants-sound"),
            Ok(Value::Bool(true))
        );
        if wants {
            *self.sent.borrow_mut() = SoundStats {
                level: 1.0,
                bass: 1.0,
                mid: 1.0,
                treble: 1.0,
                bands: [1.0; 8],
                beat: 1.0,
            };
            self.push(instance, SoundStats::default());
        }
    }

    /// Sends the skin the values that changed.
    pub fn push(&self, instance: &ComponentInstance, next: SoundStats) {
        let mut sent = self.sent.borrow_mut();
        let set = |name: &str, value: Value| {
            if let Err(e) = instance.set_global_property(GLOBAL, name, value) {
                log::debug!("overlay property {name}: {e}");
            }
        };
        // A value that reached 0 is always sent, so the skin settles.
        let changed =
            |old: f32, new: f32| (new - old).abs() >= MIN_CHANGE || (new == 0.0 && old != 0.0);
        for (name, value, old) in [
            ("level", next.level, sent.level),
            ("bass", next.bass, sent.bass),
            ("mid", next.mid, sent.mid),
            ("treble", next.treble, sent.treble),
            ("beat", next.beat, sent.beat),
        ] {
            if changed(old, value) {
                set(name, Value::Number(f64::from(value)));
            }
        }
        if next
            .bands
            .iter()
            .zip(&sent.bands)
            .any(|(new, old)| changed(*old, *new))
        {
            let bands: Vec<Value> = next
                .bands
                .iter()
                .map(|band| Value::Number(f64::from(*band)))
                .collect();
            set("bands", Value::Model(ModelRc::new(VecModel::from(bands))));
        }
        *sent = next;
    }
}

impl Drop for SoundFeed {
    fn drop(&mut self) {
        self.hub.stop(Listener::Overlay);
    }
}
