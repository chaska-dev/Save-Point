//! Streaming sample-rate conversion of interleaved stereo `f32`.
//!
//! Uses rubato's band-limited sinc resampler (high quality, no FFT library,
//! which keeps the binary small) and becomes a plain pass-through when the
//! rates already match. The
//! resampler's internal delay is trimmed so timing and track lengths stay
//! exact, which keeps gapless transitions clean.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters};

use super::{AudioError, PIPELINE_CHANNELS};

/// Input frames per processing chunk: low latency, good efficiency.
const CHUNK_FRAMES: usize = 1024;

/// The ratio never changes while a file plays.
const FIXED_RATIO: f64 = 1.0;

/// Upper bound of zero-fed rounds used to drain the delay line on flush.
const MAX_FLUSH_ROUNDS: usize = 8;

pub struct StreamResampler {
    input_rate: u32,
    output_rate: u32,
    inner: Option<Async<f32>>,
    /// Interleaved input not yet consumed by the resampler.
    pending: Vec<f32>,
    scratch: Vec<f32>,
    /// Output frames still to discard (resampler delay).
    skip_frames: usize,
    total_in_frames: u64,
    total_out_frames: u64,
}

impl StreamResampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Result<Self, AudioError> {
        if input_rate == 0 || output_rate == 0 {
            return Err(AudioError::Resample(format!(
                "invalid rates {input_rate} -> {output_rate}"
            )));
        }
        let inner = if input_rate == output_rate {
            None
        } else {
            Some(
                Async::<f32>::new_sinc(
                    f64::from(output_rate) / f64::from(input_rate),
                    FIXED_RATIO,
                    &SincInterpolationParameters::default(),
                    CHUNK_FRAMES,
                    PIPELINE_CHANNELS,
                    FixedAsync::Input,
                )
                .map_err(|e| AudioError::Resample(e.to_string()))?,
            )
        };
        let skip_frames = inner.as_ref().map_or(0, |r| r.output_delay());
        let scratch_len = inner.as_ref().map_or(0, |r| r.output_frames_max()) * PIPELINE_CHANNELS;
        Ok(Self {
            input_rate,
            output_rate,
            inner,
            pending: Vec::new(),
            scratch: vec![0.0; scratch_len],
            skip_frames,
            total_in_frames: 0,
            total_out_frames: 0,
        })
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    /// Resamples `input` and appends the result to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        self.total_in_frames += (input.len() / PIPELINE_CHANNELS) as u64;
        if self.inner.is_none() {
            out.extend_from_slice(input);
            self.total_out_frames += (input.len() / PIPELINE_CHANNELS) as u64;
            return Ok(());
        }
        self.pending.extend_from_slice(input);
        self.run(out, false)
    }

    /// Pushes out everything still buffered (call at the end of a track).
    pub fn flush(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        if self.inner.is_none() {
            return Ok(());
        }
        self.run(out, true)?;
        let expected = (self.total_in_frames as f64 * f64::from(self.output_rate)
            / f64::from(self.input_rate))
        .round() as u64;
        let mut rounds = 0;
        while self.total_out_frames < expected && rounds < MAX_FLUSH_ROUNDS {
            self.run_partial(0, out)?;
            rounds += 1;
        }
        if self.total_out_frames > expected {
            let extra = (self.total_out_frames - expected) as usize * PIPELINE_CHANNELS;
            out.truncate(out.len().saturating_sub(extra));
            self.total_out_frames = expected;
        }
        Ok(())
    }

    /// Drops buffered audio (after a seek or track change).
    pub fn reset(&mut self) {
        self.pending.clear();
        self.total_in_frames = 0;
        self.total_out_frames = 0;
        if let Some(inner) = &mut self.inner {
            inner.reset();
            self.skip_frames = inner.output_delay();
        }
    }

    /// Processes full chunks; with `finish`, also the trailing partial one.
    fn run(&mut self, out: &mut Vec<f32>, finish: bool) -> Result<(), AudioError> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok(());
        };
        let pending_frames = self.pending.len() / PIPELINE_CHANNELS;
        let mut offset = 0;
        loop {
            let needed = inner.input_frames_next();
            let available = pending_frames - offset;
            if available < needed {
                break;
            }
            let produced = {
                let input = InterleavedSlice::new(&self.pending, PIPELINE_CHANNELS, pending_frames)
                    .map_err(|e| AudioError::Resample(e.to_string()))?;
                let capacity = self.scratch.len() / PIPELINE_CHANNELS;
                let mut output =
                    InterleavedSlice::new_mut(&mut self.scratch, PIPELINE_CHANNELS, capacity)
                        .map_err(|e| AudioError::Resample(e.to_string()))?;
                let mut indexing = Indexing::new();
                indexing.input_offset = offset;
                let (consumed, produced) = inner
                    .process_into_buffer(&input, &mut output, Some(&indexing))
                    .map_err(|e| AudioError::Resample(e.to_string()))?;
                offset += consumed;
                produced
            };
            Self::emit(
                &self.scratch,
                produced,
                &mut self.skip_frames,
                &mut self.total_out_frames,
                out,
            );
        }
        self.pending.drain(..offset * PIPELINE_CHANNELS);
        if finish {
            let remaining = self.pending.len() / PIPELINE_CHANNELS;
            if remaining > 0 {
                self.run_partial(remaining, out)?;
                self.pending.clear();
            }
        }
        Ok(())
    }

    /// Feeds `frames` real frames from `pending` (zero-padded by rubato).
    fn run_partial(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<(), AudioError> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok(());
        };
        let needed = inner.input_frames_next();
        let mut padded = vec![0.0; needed * PIPELINE_CHANNELS];
        let real = frames.min(needed) * PIPELINE_CHANNELS;
        padded[..real].copy_from_slice(&self.pending[..real]);
        let input = InterleavedSlice::new(&padded, PIPELINE_CHANNELS, needed)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let capacity = self.scratch.len() / PIPELINE_CHANNELS;
        let mut output = InterleavedSlice::new_mut(&mut self.scratch, PIPELINE_CHANNELS, capacity)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let mut indexing = Indexing::new();
        indexing.partial_len = Some(frames.min(needed));
        let (_, produced) = inner
            .process_into_buffer(&input, &mut output, Some(&indexing))
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        Self::emit(
            &self.scratch,
            produced,
            &mut self.skip_frames,
            &mut self.total_out_frames,
            out,
        );
        Ok(())
    }

    fn emit(
        scratch: &[f32],
        produced: usize,
        skip_frames: &mut usize,
        total_out_frames: &mut u64,
        out: &mut Vec<f32>,
    ) {
        let skip = (*skip_frames).min(produced);
        *skip_frames -= skip;
        let kept = produced - skip;
        out.extend_from_slice(&scratch[skip * PIPELINE_CHANNELS..produced * PIPELINE_CHANNELS]);
        *total_out_frames += kept as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    fn resample_in_pieces(from: u32, to: u32, frames: usize, piece: usize) -> Vec<f32> {
        let mut resampler = StreamResampler::new(from, to).expect("new");
        let input = sine(from, frames);
        let mut out = Vec::new();
        for chunk in input.chunks(piece * PIPELINE_CHANNELS) {
            resampler.process(chunk, &mut out).expect("process");
        }
        resampler.flush(&mut out).expect("flush");
        out
    }

    #[test]
    fn same_rate_is_pass_through() {
        let input = sine(48_000, 1000);
        let mut resampler = StreamResampler::new(48_000, 48_000).expect("new");
        let mut out = Vec::new();
        resampler.process(&input, &mut out).expect("process");
        resampler.flush(&mut out).expect("flush");
        assert_eq!(out, input);
    }

    #[test]
    fn upsampling_keeps_exact_length() {
        let out = resample_in_pieces(44_100, 48_000, 44_100, 1152);
        assert_eq!(out.len() / PIPELINE_CHANNELS, 48_000);
    }

    #[test]
    fn downsampling_keeps_exact_length() {
        let out = resample_in_pieces(96_000, 48_000, 48_000, 700);
        assert_eq!(out.len() / PIPELINE_CHANNELS, 24_000);
    }

    #[test]
    fn output_stays_in_range_and_is_not_silent() {
        let out = resample_in_pieces(44_100, 48_000, 22_050, 512);
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.4 && peak < 0.6, "peak {peak}");
    }

    #[test]
    fn invalid_rate_is_an_error() {
        assert!(StreamResampler::new(0, 48_000).is_err());
    }
}
