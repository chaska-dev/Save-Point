//! Decoding of one queue entry, and the mix of two of them while one song
//! turns into the next.
//!
//! The engine writes a single stream to the device. During a crossfade that
//! stream is the outgoing song going down plus the incoming one coming up;
//! everything here works on plain sample buffers, without a device.

use std::f32::consts::FRAC_PI_2;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::audio::decoder::TrackDecoder;
use crate::audio::resampler::StreamResampler;
use crate::audio::{AudioError, PIPELINE_CHANNELS};
use crate::model::TrackInfo;

/// Below this the overlap is pointless and songs simply follow each other.
const MIN_FADE_SECS: f64 = 0.1;

/// A file being decoded and converted to the device's sample rate.
pub(super) struct Source {
    /// Queue entry this file belongs to.
    pub uid: u64,
    /// Set once the engine has tried to open what comes after this file.
    pub followed: bool,
    decoder: TrackDecoder,
    resampler: Option<StreamResampler>,
    output_rate: u32,
    /// Track position at which decoding started (non-zero after a seek).
    base_secs: f64,
    /// Where the track ends, if known.
    end_secs: Option<f64>,
    decoded: Vec<f32>,
    /// Converted audio nobody has taken yet.
    ready: Vec<f32>,
    ready_offset: usize,
    taken_frames: u64,
    decoder_done: bool,
}

impl Source {
    pub fn new(
        uid: u64,
        decoder: TrackDecoder,
        base_secs: f64,
        library_secs: Option<f64>,
        output_rate: u32,
    ) -> Self {
        // Some files declare a length that is too short. Trusting the longer
        // one never cuts a song: at worst it ends before its fade starts.
        let end_secs = match (decoder.duration_secs(), library_secs) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        Self {
            uid,
            followed: false,
            decoder,
            resampler: None,
            output_rate,
            base_secs,
            end_secs,
            decoded: Vec::new(),
            ready: Vec::new(),
            ready_offset: 0,
            taken_frames: 0,
            decoder_done: false,
        }
    }

    pub fn end_secs(&self) -> Option<f64> {
        self.end_secs
    }

    /// Track position of the next frame to be taken.
    pub fn position_secs(&self) -> f64 {
        self.base_secs + self.taken_frames as f64 / f64::from(self.output_rate)
    }

    /// True once every frame has been taken.
    pub fn is_finished(&self) -> bool {
        self.decoder_done && self.ready_frames() == 0
    }

    pub fn ready_frames(&self) -> usize {
        (self.ready.len() - self.ready_offset) / PIPELINE_CHANNELS
    }

    /// Decodes until `frames` are ready or the file ends.
    pub fn fill(&mut self, frames: usize) {
        while self.ready_frames() < frames && !self.decoder_done {
            if self.ready_offset > 0 {
                self.ready.drain(..self.ready_offset);
                self.ready_offset = 0;
            }
            self.decode_chunk();
        }
    }

    /// Takes up to `frames` ready frames, as interleaved samples.
    pub fn take(&mut self, frames: usize) -> &[f32] {
        let frames = frames.min(self.ready_frames());
        let start = self.ready_offset;
        self.ready_offset += frames * PIPELINE_CHANNELS;
        self.taken_frames += frames as u64;
        &self.ready[start..self.ready_offset]
    }

    fn decode_chunk(&mut self) {
        self.decoded.clear();
        let (decoder, decoded) = (&mut self.decoder, &mut self.decoded);
        let result = catch_unwind(AssertUnwindSafe(|| decoder.next_chunk(decoded)))
            .unwrap_or_else(|_| Err(AudioError::Decode("decoder panicked".into())));

        match result {
            Ok(Some(rate)) => {
                if self.resampler.as_ref().map(|r| r.input_rate()) != Some(rate) {
                    if let Some(old) = &mut self.resampler {
                        let _ = old.flush(&mut self.ready);
                    }
                    match StreamResampler::new(rate, self.output_rate) {
                        Ok(resampler) => self.resampler = Some(resampler),
                        Err(e) => {
                            log::warn!("resampler: {e}");
                            self.decoder_done = true;
                            return;
                        }
                    }
                }
                if let Some(resampler) = &mut self.resampler
                    && let Err(e) = resampler.process(&self.decoded, &mut self.ready)
                {
                    log::warn!("resampling failed: {e}");
                    self.decoder_done = true;
                }
            }
            Ok(None) | Err(_) => {
                if let Err(e) = &result {
                    log::warn!("decoding stopped early: {e}");
                }
                if let Some(resampler) = &mut self.resampler {
                    let _ = resampler.flush(&mut self.ready);
                }
                self.decoder_done = true;
            }
        }
    }
}

/// The song on its way out and how far its fade has gone.
pub(super) struct Fade {
    outgoing: Source,
    done: u64,
    total: u64,
}

impl Fade {
    /// Fades `outgoing` out over what is left of it.
    pub fn new(outgoing: Source) -> Self {
        let left = outgoing.end_secs().unwrap_or(0.0) - outgoing.position_secs();
        let total = (left * f64::from(outgoing.output_rate)).round().max(1.0) as u64;
        Self {
            outgoing,
            done: 0,
            total,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.done >= self.total
    }

    /// Appends up to `frames` mixed frames to `out`. Returns false when the
    /// incoming song has nothing left to mix.
    pub fn mix(&mut self, incoming: &mut Source, frames: usize, out: &mut Vec<f32>) -> bool {
        let left = usize::try_from(self.total - self.done).unwrap_or(usize::MAX);
        let frames = frames.min(left);
        incoming.fill(frames);
        self.outgoing.fill(frames);

        let rising = incoming.take(frames);
        let frames = rising.len() / PIPELINE_CHANNELS;
        // Shorter than `rising` if the file ended before its declared length.
        let falling = self.outgoing.take(frames);
        for (index, frame) in rising.as_chunks::<PIPELINE_CHANNELS>().0.iter().enumerate() {
            let progress = (self.done + index as u64) as f32 / self.total as f32;
            let (down, up) = gains(progress);
            for (channel, sample) in frame.iter().enumerate() {
                let old = falling
                    .get(index * PIPELINE_CHANNELS + channel)
                    .copied()
                    .unwrap_or(0.0);
                out.push(old * down + sample * up);
            }
        }
        self.done += frames as u64;
        frames > 0
    }
}

/// Outgoing and incoming gain at `progress` (0..=1). Equal power: two
/// different songs keep the same loudness throughout, where straight lines
/// would dip in the middle.
fn gains(progress: f32) -> (f32, f32) {
    let (up, down) = (progress.clamp(0.0, 1.0) * FRAC_PI_2).sin_cos();
    (down, up)
}

/// Length of the overlap: what the user asked for, but at most half of
/// either song, so a short one is still heard on its own.
pub(super) fn fade_secs(setting: f64, outgoing_secs: f64, incoming_secs: f64) -> f64 {
    setting.min(outgoing_secs / 2.0).min(incoming_secs / 2.0)
}

/// Seconds until the overlap starts (0 when it is due), or `None` when what
/// is left of the song is too short for one.
pub(super) fn secs_until_fade(position: f64, end: f64, fade: f64) -> Option<f64> {
    if fade < MIN_FADE_SECS || end - position < MIN_FADE_SECS {
        return None;
    }
    Some((end - fade - position).max(0.0))
}

/// True for two songs of one album. The folder is compared too, because
/// different albums share names such as "Greatest Hits".
pub(super) fn same_album(a: &TrackInfo, b: &TrackInfo) -> bool {
    let name = |track: &TrackInfo| {
        track
            .album
            .as_deref()
            .map(|album| album.trim().to_lowercase())
            .filter(|album| !album.is_empty())
    };
    name(a).is_some() && name(a) == name(b) && a.path.parent() == b.path.parent()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::test_util::temp_dir;
    use std::path::Path;

    pub const RATE: u32 = 8_000;

    /// Writes a 16-bit stereo WAV holding one constant level.
    pub fn write_wav(path: &Path, rate: u32, secs: f64, level: f32) {
        let frames = (secs * f64::from(rate)).round() as u32;
        let data_len = frames * 4;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        let sample = ((level * f32::from(i16::MAX)) as i16).to_le_bytes();
        for _ in 0..frames * 2 {
            bytes.extend_from_slice(&sample);
        }
        std::fs::write(path, bytes).expect("write wav");
    }

    fn source(dir: &Path, uid: u64, secs: f64, level: f32, declared: Option<f64>) -> Source {
        let path = dir.join(format!("{uid}.wav"));
        write_wav(&path, RATE, secs, level);
        let decoder = TrackDecoder::open(&path).expect("open wav");
        Source::new(uid, decoder, 0.0, declared, RATE)
    }

    fn mix_all(fade: &mut Fade, incoming: &mut Source) -> Vec<f32> {
        let mut out = Vec::new();
        while !fade.is_finished() && fade.mix(incoming, 1000, &mut out) {}
        out
    }

    #[test]
    fn source_delivers_every_frame_once() {
        let dir = temp_dir("fade-source");
        let mut source = source(&dir, 1, 1.0, 0.5, None);
        let mut frames = 0;
        while !source.is_finished() {
            source.fill(300);
            frames += source.take(300).len() / PIPELINE_CHANNELS;
        }
        assert_eq!(frames, RATE as usize);
        assert!((source.position_secs() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mix_goes_from_one_song_to_the_other_without_a_dip() {
        let dir = temp_dir("fade-mix");
        let outgoing = source(&dir, 1, 1.0, 0.5, None);
        let mut incoming = source(&dir, 2, 3.0, 0.5, None);
        let mut fade = Fade::new(outgoing);
        let out = mix_all(&mut fade, &mut incoming);

        assert_eq!(out.len() / PIPELINE_CHANNELS, RATE as usize);
        assert!((out[0] - 0.5).abs() < 0.01);
        assert!((out[out.len() - 1] - 0.5).abs() < 0.01);
        // Same power as either song alone, or more, at every point.
        assert!(out.iter().all(|sample| *sample > 0.49));
        // The incoming song goes on right where the mix left it.
        assert!((incoming.position_secs() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mix_survives_an_outgoing_song_shorter_than_declared() {
        let dir = temp_dir("fade-short");
        let outgoing = source(&dir, 1, 0.5, 0.5, Some(1.0));
        let mut incoming = source(&dir, 2, 3.0, 0.5, None);
        let mut fade = Fade::new(outgoing);
        let out = mix_all(&mut fade, &mut incoming);
        assert_eq!(out.len() / PIPELINE_CHANNELS, RATE as usize);
        assert!(fade.is_finished());
    }

    #[test]
    fn mix_stops_when_the_incoming_song_runs_out() {
        let dir = temp_dir("fade-incoming");
        let outgoing = source(&dir, 1, 2.0, 0.5, None);
        let mut incoming = source(&dir, 2, 0.5, 0.5, None);
        let mut fade = Fade::new(outgoing);
        let out = mix_all(&mut fade, &mut incoming);
        assert_eq!(out.len() / PIPELINE_CHANNELS, RATE as usize / 2);
        assert!(!fade.is_finished());
    }

    #[test]
    fn gains_keep_constant_power() {
        for step in 0..=20 {
            let (down, up) = gains(step as f32 / 20.0);
            assert!((down * down + up * up - 1.0).abs() < 1e-5);
        }
        assert_eq!(gains(0.0), (1.0, 0.0));
    }

    #[test]
    fn overlap_is_at_most_half_of_the_shorter_song() {
        assert_eq!(fade_secs(10.0, 200.0, 180.0), 10.0);
        assert_eq!(fade_secs(10.0, 200.0, 12.0), 6.0);
        assert_eq!(fade_secs(10.0, 8.0, 180.0), 4.0);
    }

    #[test]
    fn overlap_starts_its_length_before_the_end() {
        assert_eq!(secs_until_fade(100.0, 200.0, 10.0), Some(90.0));
        // Sought into the last seconds: the overlap is due right away.
        assert_eq!(secs_until_fade(195.0, 200.0, 10.0), Some(0.0));
        assert_eq!(secs_until_fade(199.95, 200.0, 10.0), None);
        assert_eq!(secs_until_fade(0.0, 0.1, 0.05), None);
    }

    #[test]
    fn same_album_needs_name_and_folder() {
        let track = |path: &str, album: Option<&str>| TrackInfo {
            album: album.map(Into::into),
            ..TrackInfo::from_path(path)
        };
        let first = track("a/1.mp3", Some("Live"));
        assert!(same_album(&first, &track("a/2.mp3", Some("live "))));
        assert!(!same_album(&first, &track("b/2.mp3", Some("Live"))));
        assert!(!same_album(&first, &track("a/2.mp3", Some("Other"))));
        assert!(!same_album(
            &track("a/1.mp3", None),
            &track("a/2.mp3", None)
        ));
    }
}
