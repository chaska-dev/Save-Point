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

/// Updates a second when the skin does not say, and the most it may ask.
const DEFAULT_FPS: i32 = 24;
pub const MAX_FPS: i32 = sound_hub::MAX_FPS as i32;
/// Changes smaller than this are not sent (no redraw for nothing).
const MIN_CHANGE: f32 = 0.004;

/// What draws the statistics: a Slint skin or an HTML page.
pub trait SoundTarget {
    /// Updates a second it asked for; `None` when it does not use them.
    fn wanted_fps(&self) -> Option<i32>;
    /// Sends the values that changed.
    fn send(&self, old: &SoundStats, next: &SoundStats);
}

impl SoundTarget for ComponentInstance {
    fn wanted_fps(&self) -> Option<i32> {
        if !matches!(
            self.get_global_property(GLOBAL, "wants-sound"),
            Ok(Value::Bool(true))
        ) {
            return None;
        }
        Some(match self.get_global_property(GLOBAL, "sound-fps") {
            Ok(Value::Number(n)) if n.is_finite() => (n as i32).clamp(1, MAX_FPS),
            _ => DEFAULT_FPS,
        })
    }

    fn send(&self, old: &SoundStats, next: &SoundStats) {
        let set = |name: &str, value: Value| {
            if let Err(e) = self.set_global_property(GLOBAL, name, value) {
                log::debug!("overlay property {name}: {e}");
            }
        };
        for (name, value, old) in [
            ("level", next.level, old.level),
            ("bass", next.bass, old.bass),
            ("mid", next.mid, old.mid),
            ("treble", next.treble, old.treble),
            ("beat", next.beat, old.beat),
        ] {
            if changed(old, value) {
                set(name, Value::Number(f64::from(value)));
            }
        }
        if bands_changed(old, next) {
            let bands: Vec<Value> = next
                .bands
                .iter()
                .map(|band| Value::Number(f64::from(*band)))
                .collect();
            set("bands", Value::Model(ModelRc::new(VecModel::from(bands))));
        }
    }
}

/// A value that reached 0 is always sent, so the skin settles.
fn changed(old: f32, new: f32) -> bool {
    (new - old).abs() >= MIN_CHANGE || (new == 0.0 && old != 0.0)
}

fn bands_changed(old: &SoundStats, next: &SoundStats) -> bool {
    next.bands
        .iter()
        .zip(&old.bands)
        .any(|(new, old)| changed(*old, *new))
}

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
        target: &dyn SoundTarget,
        active: bool,
        on_stats: impl Fn(&SoundStats) + 'static,
    ) {
        let Some(fps) = target.wanted_fps().filter(|_| active) else {
            self.stop(Some(target));
            return;
        };
        self.hub
            .listen(Listener::Overlay, fps.unsigned_abs(), on_stats);
    }

    /// Stops the updates and, given the skin, sends it silence.
    pub fn stop(&self, target: Option<&dyn SoundTarget>) {
        let was_on = self.hub.stop(Listener::Overlay);
        if was_on && let Some(target) = target {
            self.push(target, SoundStats::default());
        }
        if target.is_none() {
            *self.sent.borrow_mut() = SoundStats::default();
        }
    }

    /// A new skin starts from its sample values: replace them with
    /// silence before it is shown.
    pub fn start_skin(&self, instance: &ComponentInstance) {
        if instance.wanted_fps().is_some() {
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
    pub fn push(&self, target: &dyn SoundTarget, next: SoundStats) {
        let mut sent = self.sent.borrow_mut();
        let same = [
            (sent.level, next.level),
            (sent.bass, next.bass),
            (sent.mid, next.mid),
            (sent.treble, next.treble),
            (sent.beat, next.beat),
        ]
        .into_iter()
        .all(|(old, new)| !changed(old, new));
        if same && !bands_changed(&sent, &next) {
            return;
        }
        target.send(&sent, &next);
        *sent = next;
    }
}

impl Drop for SoundFeed {
    fn drop(&mut self) {
        self.hub.stop(Listener::Overlay);
    }
}
