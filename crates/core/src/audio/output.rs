//! Audio device output (cpal) fed through a lock-free ring buffer (rtrb).
//!
//! The device callback never allocates or locks. It applies volume with a
//! short ramp (no clicks on pause/resume/volume changes), fades out before
//! pausing, and counts consumed frames so the player can report an exact
//! playback position.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use super::levels::{LevelMeter, SoundLevels};
use super::{AudioError, PIPELINE_CHANNELS};

/// Ring buffer length in seconds of audio.
const RING_SECONDS: f64 = 0.3;

/// Duration of the gain ramp used for volume changes and pause fades.
const GAIN_RAMP_SECONDS: f32 = 0.012;

/// How long `flush` waits for the device callback to drain the ring.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(250);

/// State shared between the player thread and the device callback.
/// Survives device re-opens so volume and counters are preserved.
#[derive(Debug, Default)]
pub struct OutputShared {
    /// Target gain as `f32` bits.
    gain_bits: AtomicU32,
    /// When set, the callback fades out and then outputs silence without
    /// consuming audio.
    paused: AtomicBool,
    /// Set by the callback once a pause fade-out has fully completed.
    silent: AtomicBool,
    /// Asks the callback to drop everything currently buffered.
    flush_requested: AtomicBool,
    /// Frames taken out of the ring (played or flushed).
    consumed_frames: AtomicU64,
    /// Set by the error callback when the stream died (device unplugged,
    /// default device changed...). The player then re-opens the output.
    failed: AtomicBool,
    /// Sound statistics for overlay skins; measured only while enabled.
    levels: Arc<SoundLevels>,
}

impl OutputShared {
    pub fn new(gain: f32, levels: Arc<SoundLevels>) -> Arc<Self> {
        let shared = Self {
            levels,
            ..Self::default()
        };
        shared.set_gain(gain);
        Arc::new(shared)
    }

    pub fn set_gain(&self, gain: f32) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        if !paused {
            self.silent.store(false, Ordering::Release);
        }
        self.paused.store(paused, Ordering::Release);
    }

    /// True once a pause has faded out completely.
    pub fn is_silent(&self) -> bool {
        self.silent.load(Ordering::Acquire)
    }

    pub fn consumed_frames(&self) -> u64 {
        self.consumed_frames.load(Ordering::Acquire)
    }

    fn gain(&self) -> f32 {
        f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
    }
}

pub struct AudioOutput {
    stream: cpal::Stream,
    producer: rtrb::Producer<f32>,
    shared: Arc<OutputShared>,
    sample_rate: u32,
    written_frames: u64,
    running: bool,
}

impl AudioOutput {
    /// Opens the system's default output device.
    pub fn open(shared: Arc<OutputShared>) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
        let supported = device
            .default_output_config()
            .map_err(|e| AudioError::Output(e.to_string()))?;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let sample_rate = config.sample_rate;

        let capacity =
            ((f64::from(sample_rate) * RING_SECONDS) as usize).max(1024) * PIPELINE_CHANNELS;
        let (producer, consumer) = rtrb::RingBuffer::<f32>::new(capacity);

        shared.failed.store(false, Ordering::Release);
        shared.flush_requested.store(false, Ordering::Release);

        let stream = match sample_format {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, consumer, shared.clone()),
            SampleFormat::F64 => build_stream::<f64>(&device, &config, consumer, shared.clone()),
            SampleFormat::I16 => build_stream::<i16>(&device, &config, consumer, shared.clone()),
            SampleFormat::I32 => build_stream::<i32>(&device, &config, consumer, shared.clone()),
            SampleFormat::U16 => build_stream::<u16>(&device, &config, consumer, shared.clone()),
            SampleFormat::U8 => build_stream::<u8>(&device, &config, consumer, shared.clone()),
            SampleFormat::I8 => build_stream::<i8>(&device, &config, consumer, shared.clone()),
            SampleFormat::I24 => {
                build_stream::<cpal::I24>(&device, &config, consumer, shared.clone())
            }
            other => {
                return Err(AudioError::Output(format!(
                    "unsupported device sample format {other:?}"
                )));
            }
        }?;

        log::info!(
            "audio output: {} Hz, {} ch, {sample_format:?}",
            sample_rate,
            config.channels
        );

        let written_frames = shared.consumed_frames();
        Ok(Self {
            stream,
            producer,
            shared,
            sample_rate,
            written_frames,
            running: false,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Whole frames that can be written right now.
    pub fn free_frames(&self) -> usize {
        self.producer.slots() / PIPELINE_CHANNELS
    }

    /// Writes as many whole frames of `samples` as fit. Returns the number
    /// of frames written.
    pub fn write(&mut self, samples: &[f32]) -> usize {
        let frames = (samples.len() / PIPELINE_CHANNELS).min(self.free_frames());
        let (written, _) = self
            .producer
            .push_partial_slice(&samples[..frames * PIPELINE_CHANNELS]);
        let written_frames = written.len() / PIPELINE_CHANNELS;
        self.written_frames += written_frames as u64;
        written_frames
    }

    /// Total frames written since the shared counters started.
    pub fn written_frames(&self) -> u64 {
        self.written_frames
    }

    /// Frames written but not yet played.
    pub fn buffered_frames(&self) -> u64 {
        self.written_frames
            .saturating_sub(self.shared.consumed_frames())
    }

    /// Drops all buffered audio. Returns false if the device did not respond
    /// in time (the caller should then re-open the output).
    pub fn flush(&mut self) -> bool {
        self.set_running(true);
        self.shared.flush_requested.store(true, Ordering::Release);
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        while self.shared.flush_requested.load(Ordering::Acquire) {
            if Instant::now() > deadline || self.has_failed() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Starts or stops the device stream (stopping saves CPU while idle).
    pub fn set_running(&mut self, running: bool) {
        if running == self.running {
            return;
        }
        let result = if running {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        match result {
            Ok(()) => self.running = running,
            Err(e) => {
                log::warn!(
                    "cannot {} audio stream: {e}",
                    if running { "start" } else { "stop" }
                );
                self.shared.failed.store(true, Ordering::Release);
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn has_failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut consumer: rtrb::Consumer<f32>,
    shared: Arc<OutputShared>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let ramp_step = 1.0 / (config.sample_rate as f32 * GAIN_RAMP_SECONDS).max(1.0);
    let mut gain = 0.0f32;
    let mut meter = LevelMeter::new(config.sample_rate);
    let error_shared = shared.clone();

    let data_callback = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        if shared.flush_requested.load(Ordering::Acquire) {
            let available = consumer.slots();
            if let Ok(chunk) = consumer.read_chunk(available) {
                chunk.commit_all();
            }
            shared
                .consumed_frames
                .fetch_add((available / PIPELINE_CHANNELS) as u64, Ordering::AcqRel);
            shared.flush_requested.store(false, Ordering::Release);
        }

        let paused = shared.paused.load(Ordering::Acquire);
        let target = if paused { 0.0 } else { shared.gain() };
        let mut consumed = 0u64;
        // One flag read per callback when no skin wants sound statistics.
        let metering = shared.levels.is_enabled();

        for frame in data.chunks_mut(channels) {
            let delta = (target - gain).clamp(-ramp_step, ramp_step);
            gain += delta;

            let hold = paused && gain <= 0.0;
            let (left, right) = if hold {
                (0.0, 0.0)
            } else {
                match (consumer.pop(), consumer.pop()) {
                    (Ok(l), Ok(r)) => {
                        consumed += 1;
                        // Measured before the volume, so the statistics do
                        // not depend on how loud the user plays.
                        if metering {
                            meter.push((l + r) * 0.5);
                        }
                        (l * gain, r * gain)
                    }
                    // Underrun: play silence until data arrives.
                    _ => (0.0, 0.0),
                }
            };

            match frame {
                [mono] => *mono = T::from_sample((left + right) * 0.5),
                [l, r, rest @ ..] => {
                    *l = T::from_sample(left);
                    *r = T::from_sample(right);
                    for sample in rest {
                        *sample = T::from_sample(0.0f32);
                    }
                }
                [] => {}
            }
        }

        if consumed > 0 {
            shared.consumed_frames.fetch_add(consumed, Ordering::AcqRel);
        }
        if metering {
            meter.publish(&shared.levels);
        } else {
            meter.reset();
        }
        if paused && gain <= 0.0 {
            shared.silent.store(true, Ordering::Release);
        }
    };

    let error_callback = move |error: cpal::Error| {
        if matches!(error.kind(), cpal::ErrorKind::Xrun) {
            return;
        }
        log::warn!("audio stream error: {error}");
        error_shared.failed.store(true, Ordering::Release);
    };

    device
        .build_output_stream(*config, data_callback, error_callback, None)
        .map_err(|e| AudioError::Output(e.to_string()))
}
