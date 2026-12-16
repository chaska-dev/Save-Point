//! Sound statistics for overlay skins: how loud the music is overall and in
//! eight frequency bands, from bass to treble, plus a pulse on bass hits.
//!
//! Off by default and free while off: the device callback only reads one
//! flag. When a skin asks for them, the callback runs the samples it plays
//! through eight band-pass filters (no FFT) and keeps the loudest block of
//! each band since the UI last looked. The UI turns those raw energies into
//! smoothed values from 0 to 1 with [`StatsTracker`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Number of frequency bands.
pub const BANDS: usize = 8;
/// Centre of each band in Hz, roughly 1.3 octaves apart.
pub const BAND_CENTERS: [f32; BANDS] =
    [60.0, 150.0, 400.0, 1000.0, 2400.0, 5000.0, 9000.0, 14000.0];
/// Bandwidth of the filters (lower is wider).
const BAND_Q: f32 = 1.0;
/// Bands summed into bass, mid and treble.
const BASS: std::ops::Range<usize> = 0..2;
const MID: std::ops::Range<usize> = 2..5;
const TREBLE: std::ops::Range<usize> = 5..8;

/// Loudness mapped to 0..1: `FLOOR_DB` and below is 0, `CEIL_DB` and above
/// is 1 (dB relative to full scale, before the player's volume).
const FLOOR_DB: f32 = -48.0;
const CEIL_DB: f32 = 0.0;
/// Seconds a value takes to fall most of the way back down.
const RELEASE_SECS: f32 = 0.25;
/// Share of the way a rising value moves at once (rises are fast).
const ATTACK: f32 = 0.7;
/// A bass hit is bass energy this many times its recent average...
const BEAT_RATIO: f32 = 1.6;
/// ...above this loudness...
const BEAT_FLOOR_DB: f32 = -45.0;
/// ...and at least this long after the previous one.
const BEAT_GAP_SECS: f32 = 0.25;
/// Seconds of bass the average follows, and the pulse's fade.
const BEAT_AVERAGE_SECS: f32 = 1.0;
const BEAT_FADE_SECS: f32 = 0.15;

/// Raw energies (mean square): overall, then one per band.
pub type RawLevels = [f32; BANDS + 1];

/// Shared between the device callback and the UI.
#[derive(Debug, Default)]
pub struct SoundLevels {
    enabled: AtomicBool,
    /// Loudest block since the last [`take`](Self::take), as `f32` bits
    /// (non-negative floats order the same as their bits).
    peaks: [AtomicU32; BANDS + 1],
}

impl SoundLevels {
    /// Turns the measuring on or off. Off, the callback does no work.
    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        if !on {
            self.take();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// The loudest energies since the last call, then starts over.
    pub fn take(&self) -> RawLevels {
        let mut raw = [0.0; BANDS + 1];
        for (value, peak) in raw.iter_mut().zip(&self.peaks) {
            *value = f32::from_bits(peak.swap(0, Ordering::Relaxed));
        }
        raw
    }

    fn offer(&self, block: &RawLevels) {
        for (value, peak) in block.iter().zip(&self.peaks) {
            if value.is_finite() && *value > 0.0 {
                peak.fetch_max(value.to_bits(), Ordering::Relaxed);
            }
        }
    }
}

/// One band-pass filter (RBJ biquad, 0 dB peak gain).
#[derive(Debug, Clone, Copy, Default)]
struct BandPass {
    b0: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    /// False when the band lies above what the sample rate can carry.
    active: bool,
}

impl BandPass {
    fn new(center: f32, q: f32, sample_rate: f32) -> Self {
        if center >= sample_rate * 0.45 {
            return Self::default();
        }
        let w0 = std::f32::consts::TAU * center / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b2: -alpha / a0,
            a1: -2.0 * w0.cos() / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
            active: true,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        // Transposed direct form II (b1 is 0 for a band-pass).
        let y = self.b0 * x + self.z1;
        self.z1 = -self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Lives in the device callback: filters the samples it plays and hands
/// each block's energies to [`SoundLevels`]. Never allocates.
#[derive(Debug)]
pub struct LevelMeter {
    filters: [BandPass; BANDS],
    sums: RawLevels,
    count: u32,
    /// Filters hold state from an earlier run.
    dirty: bool,
}

impl LevelMeter {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1) as f32;
        Self {
            filters: BAND_CENTERS.map(|center| BandPass::new(center, BAND_Q, rate)),
            sums: [0.0; BANDS + 1],
            count: 0,
            dirty: false,
        }
    }

    /// Adds one mono sample.
    #[inline]
    pub fn push(&mut self, sample: f32) {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        self.sums[0] += sample * sample;
        for (sum, filter) in self.sums[1..].iter_mut().zip(&mut self.filters) {
            if filter.active {
                let y = filter.run(sample);
                *sum += y * y;
            }
        }
        self.count += 1;
        self.dirty = true;
    }

    /// Ends a block: passes its energies on and starts the next.
    pub fn publish(&mut self, shared: &SoundLevels) {
        if self.count > 0 {
            let n = self.count as f32;
            shared.offer(&self.sums.map(|sum| sum / n));
        }
        self.sums = [0.0; BANDS + 1];
        self.count = 0;
    }

    /// Clears the filters (after measuring was off, so old sound does not
    /// ring into the new).
    pub fn reset(&mut self) {
        if self.dirty {
            for filter in &mut self.filters {
                filter.z1 = 0.0;
                filter.z2 = 0.0;
            }
            self.sums = [0.0; BANDS + 1];
            self.count = 0;
            self.dirty = false;
        }
    }
}

/// What a skin gets: every value from 0 (silent) to 1 (very loud).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SoundStats {
    pub level: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// From bass (60 Hz) to treble (14 kHz).
    pub bands: [f32; BANDS],
    /// Jumps to 1 on a bass hit, then fades back to 0.
    pub beat: f32,
}

/// Turns raw energies into smoothed [`SoundStats`] (UI side).
#[derive(Debug, Default)]
pub struct StatsTracker {
    stats: SoundStats,
    bass_average: f32,
    since_beat: f32,
}

impl StatsTracker {
    /// Folds in the energies measured over the last `dt` seconds.
    pub fn update(&mut self, raw: &RawLevels, dt: f32) -> SoundStats {
        let dt = dt.clamp(0.001, 1.0);
        let fall = 1.0 - (-dt / RELEASE_SECS).exp();
        let follow = |current: f32, target: f32| {
            let share = if target > current { ATTACK } else { fall };
            current + (target - current) * share
        };

        let bands_raw = &raw[1..];
        let sum = |range: std::ops::Range<usize>| bands_raw[range].iter().sum::<f32>();
        let bass_raw = sum(BASS);

        let s = &mut self.stats;
        s.level = follow(s.level, to_unit(raw[0]));
        s.bass = follow(s.bass, to_unit(bass_raw));
        s.mid = follow(s.mid, to_unit(sum(MID)));
        s.treble = follow(s.treble, to_unit(sum(TREBLE)));
        for (band, energy) in s.bands.iter_mut().zip(bands_raw) {
            *band = follow(*band, to_unit(*energy));
        }

        self.since_beat += dt;
        let hit = bass_raw > self.bass_average * BEAT_RATIO
            && to_db(bass_raw) > BEAT_FLOOR_DB
            && self.since_beat >= BEAT_GAP_SECS;
        if hit {
            s.beat = 1.0;
            self.since_beat = 0.0;
        } else {
            s.beat *= (-dt / BEAT_FADE_SECS).exp();
        }
        self.bass_average +=
            (bass_raw - self.bass_average) * (1.0 - (-dt / BEAT_AVERAGE_SECS).exp());
        *s
    }

    /// Everything back to silence.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn to_db(energy: f32) -> f32 {
    10.0 * energy.max(1e-12).log10()
}

fn to_unit(energy: f32) -> f32 {
    ((to_db(energy) - FLOOR_DB) / (CEIL_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn measure(freq: f32, amplitude: f32) -> RawLevels {
        let shared = SoundLevels::default();
        shared.set_enabled(true);
        let mut meter = LevelMeter::new(RATE);
        // Half a second, so the filters settle; the last block is measured.
        for block in 0..50 {
            for i in 0..480 {
                let t = (block * 480 + i) as f32 / RATE as f32;
                meter.push(amplitude * (std::f32::consts::TAU * freq * t).sin());
            }
            if block < 49 {
                meter.publish(&SoundLevels::default());
            }
        }
        meter.publish(&shared);
        shared.take()
    }

    fn loudest_band(raw: &RawLevels) -> usize {
        (0..BANDS)
            .max_by(|&a, &b| raw[a + 1].total_cmp(&raw[b + 1]))
            .unwrap()
    }

    #[test]
    fn a_tone_lands_in_its_own_band() {
        for (band, center) in BAND_CENTERS.iter().enumerate() {
            let raw = measure(*center, 0.5);
            assert_eq!(loudest_band(&raw), band, "{center} Hz");
        }
    }

    #[test]
    fn overall_energy_is_the_mean_square() {
        let raw = measure(1000.0, 0.5);
        // A sine of amplitude A has a mean square of A² / 2.
        assert!((raw[0] - 0.125).abs() < 0.01, "{}", raw[0]);
    }

    #[test]
    fn take_starts_over_and_off_measures_nothing() {
        let shared = SoundLevels::default();
        shared.set_enabled(true);
        let mut meter = LevelMeter::new(RATE);
        meter.push(0.5);
        meter.publish(&shared);
        assert!(shared.take()[0] > 0.0);
        assert_eq!(shared.take(), [0.0; BANDS + 1]);
        meter.push(0.5);
        meter.publish(&shared);
        shared.set_enabled(false);
        assert_eq!(shared.take(), [0.0; BANDS + 1]);
        assert!(!shared.is_enabled());
    }

    #[test]
    fn bass_heavy_sound_reads_as_bass() {
        let mut tracker = StatsTracker::default();
        let raw = measure(60.0, 0.5);
        let stats = tracker.update(&raw, 1.0 / 24.0);
        assert!(stats.bass > stats.treble + 0.3, "{stats:?}");
        assert!(stats.level > 0.5, "{stats:?}");
    }

    #[test]
    fn values_stay_between_zero_and_one_and_fall_in_silence() {
        let mut tracker = StatsTracker::default();
        let loud = [1.0; BANDS + 1];
        let stats = tracker.update(&loud, 0.04);
        for value in [stats.level, stats.bass, stats.mid, stats.treble, stats.beat] {
            assert!((0.0..=1.0).contains(&value));
        }
        let mut last = stats.level;
        for _ in 0..30 {
            let next = tracker.update(&[0.0; BANDS + 1], 0.04).level;
            assert!(next <= last);
            last = next;
        }
        assert!(last < 0.05);
    }

    #[test]
    fn a_bass_hit_after_quiet_is_a_beat() {
        let mut tracker = StatsTracker::default();
        let quiet = measure(60.0, 0.01);
        for _ in 0..30 {
            tracker.update(&quiet, 0.04);
        }
        let hit = measure(60.0, 0.8);
        assert_eq!(tracker.update(&hit, 0.04).beat, 1.0);
        // Too soon for another one: the pulse fades instead.
        assert!(tracker.update(&hit, 0.04).beat < 1.0);
    }
}
