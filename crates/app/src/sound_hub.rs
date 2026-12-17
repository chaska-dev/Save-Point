//! One feed of sound statistics for everything that shows them: the
//! desktop overlay's skin and the OBS `sound.json` file.
//!
//! The audio callback keeps the loudest sound since it was last asked
//! ([`SoundLevels::take`] starts over on every call), so there must be a
//! single reader. This is it: one timer and one smoothing for every
//! listener, each served at its own rate.
//!
//! Nothing runs while nobody listens: no timer here and no work in the
//! audio callback.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use music_core::audio::levels::{SoundLevels, SoundStats, StatsTracker};
use slint::{Timer, TimerMode};

/// The most updates a second any listener gets.
pub const MAX_FPS: u32 = 30;

/// Who wants the statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// A desktop overlay skin that set `wants-sound`.
    Overlay,
    /// The `sound.json` file for OBS overlays.
    Obs,
}

const LISTENERS: usize = 2;

impl Listener {
    fn index(self) -> usize {
        match self {
            Listener::Overlay => 0,
            Listener::Obs => 1,
        }
    }
}

type OnStats = Rc<dyn Fn(&SoundStats)>;

struct Slot {
    fps: u32,
    /// Updates owed: grows by `fps * dt` on every tick, one is spent per
    /// update. Lets a 24-a-second listener share a 30-a-second timer.
    owed: f32,
    on_stats: OnStats,
}

pub struct SoundHub {
    levels: Arc<SoundLevels>,
    timer: Timer,
    /// Rate the timer runs at: the fastest listener's.
    rate: Cell<u32>,
    tracker: RefCell<StatsTracker>,
    last_at: Cell<Option<Instant>>,
    slots: RefCell<[Option<Slot>; LISTENERS]>,
    self_weak: Weak<Self>,
}

impl SoundHub {
    pub fn new(levels: Arc<SoundLevels>) -> Rc<Self> {
        Rc::new_cyclic(|self_weak| Self {
            levels,
            timer: Timer::default(),
            rate: Cell::new(0),
            tracker: RefCell::default(),
            last_at: Cell::new(None),
            slots: RefCell::default(),
            self_weak: self_weak.clone(),
        })
    }

    /// Starts sending `who` the statistics `fps` times a second (1 to
    /// [`MAX_FPS`]), or changes its rate. Cheap when nothing changes, so it
    /// can be called on every refresh; a listener already in keeps its
    /// first `on_stats`.
    pub fn listen(&self, who: Listener, fps: u32, on_stats: impl Fn(&SoundStats) + 'static) {
        let fps = fps.clamp(1, MAX_FPS);
        {
            let mut slots = self.slots.borrow_mut();
            match &mut slots[who.index()] {
                Some(slot) if slot.fps == fps => return,
                Some(slot) => slot.fps = fps,
                empty => {
                    *empty = Some(Slot {
                        fps,
                        // The first update goes out on the first tick.
                        owed: 1.0,
                        on_stats: Rc::new(on_stats),
                    });
                }
            }
        }
        self.retime();
    }

    /// Stops sending `who` anything. Returns whether it was listening.
    /// With nobody left, the measuring stops too.
    pub fn stop(&self, who: Listener) -> bool {
        let was = self.slots.borrow_mut()[who.index()].take().is_some();
        if was {
            self.retime();
        }
        was
    }

    /// Runs the timer at the fastest listener's rate, or stops everything.
    fn retime(&self) {
        let rate = self
            .slots
            .borrow()
            .iter()
            .flatten()
            .map(|slot| slot.fps)
            .max()
            .unwrap_or(0);
        if rate == 0 {
            self.timer.stop();
            self.rate.set(0);
            self.levels.set_enabled(false);
            self.tracker.borrow_mut().clear();
            self.last_at.set(None);
            return;
        }
        if rate == self.rate.get() && self.timer.running() {
            return;
        }
        if !self.levels.is_enabled() {
            self.levels.set_enabled(true);
            self.last_at.set(Some(Instant::now()));
        }
        self.rate.set(rate);
        let weak = self.self_weak.clone();
        let interval = Duration::from_millis(1000 / u64::from(rate));
        self.timer.start(TimerMode::Repeated, interval, move || {
            if let Some(hub) = weak.upgrade() {
                hub.tick();
            }
        });
    }

    /// Measures the sound played since the last tick and hands it to every
    /// listener that is due.
    fn tick(&self) {
        let now = Instant::now();
        let dt = self.last_at.replace(Some(now)).map_or_else(
            || 1.0 / self.rate.get().max(1) as f32,
            |last| (now - last).as_secs_f32(),
        );
        self.deliver(dt);
    }

    /// One tick, `dt` seconds after the last.
    fn deliver(&self, dt: f32) {
        let raw = self.levels.take();
        let stats = self.tracker.borrow_mut().update(&raw, dt);
        // Callbacks run after the borrow ends: they may stop a listener.
        let mut due: [Option<OnStats>; LISTENERS] = Default::default();
        for (slot, out) in self.slots.borrow_mut().iter_mut().zip(&mut due) {
            let Some(slot) = slot else { continue };
            slot.owed = (slot.owed + slot.fps as f32 * dt).min(2.0);
            if slot.owed >= 1.0 {
                slot.owed -= 1.0;
                *out = Some(slot.on_stats.clone());
            }
        }
        for on_stats in due.iter().flatten() {
            on_stats(&stats);
        }
    }
}

impl Drop for SoundHub {
    fn drop(&mut self) {
        self.levels.set_enabled(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter() -> (Rc<Cell<u32>>, impl Fn(&SoundStats) + 'static) {
        let count = Rc::new(Cell::new(0));
        let inner = count.clone();
        (count, move |_: &SoundStats| inner.set(inner.get() + 1))
    }

    #[test]
    fn each_listener_gets_its_own_rate_from_one_timer() {
        let levels = Arc::new(SoundLevels::default());
        let hub = SoundHub::new(levels.clone());
        let (overlay, on_overlay) = counter();
        let (obs, on_obs) = counter();
        hub.listen(Listener::Overlay, 30, on_overlay);
        hub.listen(Listener::Obs, 24, on_obs);
        assert!(levels.is_enabled());
        assert_eq!(hub.rate.get(), 30);
        for _ in 0..30 {
            hub.deliver(1.0 / 30.0);
        }
        assert_eq!(overlay.get(), 30);
        assert!((23..=25).contains(&obs.get()), "{}", obs.get());
    }

    #[test]
    fn measuring_stops_with_the_last_listener() {
        let levels = Arc::new(SoundLevels::default());
        let hub = SoundHub::new(levels.clone());
        let (_, on_overlay) = counter();
        let (obs, on_obs) = counter();
        hub.listen(Listener::Overlay, 30, on_overlay);
        hub.listen(Listener::Obs, 24, on_obs);
        assert!(hub.stop(Listener::Overlay));
        assert!(!hub.stop(Listener::Overlay));
        // The timer slows to the one left, which still gets everything.
        assert_eq!(hub.rate.get(), 24);
        assert!(levels.is_enabled());
        for _ in 0..24 {
            hub.deliver(1.0 / 24.0);
        }
        assert_eq!(obs.get(), 24);
        assert!(hub.stop(Listener::Obs));
        assert!(!levels.is_enabled());
        assert_eq!(hub.rate.get(), 0);
    }
}
