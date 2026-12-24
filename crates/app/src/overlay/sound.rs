//! Sound statistics for skins that ask for them (`NowPlaying.wants-sound`).
//!
//! Nothing runs for a skin that does not ask: no timer here and no work in
//! the audio callback. For one that does, values are measured and sent only
//! while a song plays and the overlay is shown.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

use music_core::audio::levels::{SoundLevels, SoundStats, StatsTracker};
use slint::{ModelRc, Timer, TimerMode, VecModel};
use slint_interpreter::{ComponentInstance, Value};

use super::skins::GLOBAL;

/// Updates a second when the skin does not say, and the most it may ask.
const DEFAULT_FPS: i32 = 24;
pub const MAX_FPS: i32 = 30;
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
    levels: Arc<SoundLevels>,
    timer: Timer,
    fps: Cell<i32>,
    tracker: RefCell<StatsTracker>,
    last_at: Cell<Option<Instant>>,
    /// Values last sent to the skin.
    sent: RefCell<SoundStats>,
}

impl SoundFeed {
    pub fn new(levels: Arc<SoundLevels>) -> Self {
        Self {
            levels,
            timer: Timer::default(),
            fps: Cell::new(0),
            tracker: RefCell::default(),
            last_at: Cell::new(None),
            sent: RefCell::default(),
        }
    }

    /// Starts or stops the updates to match the skin's wish and the song.
    /// `on_tick` runs at the skin's rate while they are on.
    pub fn sync(&self, target: &dyn SoundTarget, active: bool, on_tick: impl Fn() + 'static) {
        let Some(fps) = target.wanted_fps().filter(|_| active) else {
            self.stop(Some(target));
            return;
        };
        if self.timer.running() && self.fps.get() == fps {
            return;
        }
        self.fps.set(fps);
        self.levels.set_enabled(true);
        self.last_at.set(Some(Instant::now()));
        let interval = Duration::from_millis(1000 / fps as u64);
        self.timer.start(TimerMode::Repeated, interval, on_tick);
    }

    /// Stops measuring and, given the skin, sends it silence.
    pub fn stop(&self, target: Option<&dyn SoundTarget>) {
        let was_on = self.timer.running() || self.levels.is_enabled();
        self.timer.stop();
        self.levels.set_enabled(false);
        self.tracker.borrow_mut().clear();
        self.last_at.set(None);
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

    /// Measures the sound played since the last tick and sends it.
    pub fn tick(&self, target: &dyn SoundTarget) {
        let now = Instant::now();
        let dt = self
            .last_at
            .replace(Some(now))
            .map_or(1.0 / DEFAULT_FPS as f32, |last| (now - last).as_secs_f32());
        let raw = self.levels.take();
        let stats = self.tracker.borrow_mut().update(&raw, dt);
        self.push(target, stats);
    }

    fn push(&self, target: &dyn SoundTarget, next: SoundStats) {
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
        self.levels.set_enabled(false);
    }
}
