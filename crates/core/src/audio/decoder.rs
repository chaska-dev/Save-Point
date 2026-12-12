//! File decoding with symphonia, producing interleaved stereo `f32`.
//!
//! Corrupt packets are skipped; only a long run of failures (or an
//! unrecoverable error) aborts the track. Nothing here panics on bad input,
//! and the player additionally isolates decoder panics with `catch_unwind`.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use super::AudioError;

/// Consecutive undecodable packets tolerated before giving up on a file.
const MAX_CONSECUTIVE_ERRORS: u32 = 64;

/// Gain applied when folding a center channel into left and right (-3 dB).
const CENTER_MIX_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Built-in symphonia codecs plus the pure-Rust Opus decoder. Opus sits at
/// the fallback tier so a future first-party symphonia decoder wins.
fn codecs() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        registry
    })
}

/// Streams decoded audio from one file.
pub struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    sample_rate: Option<u32>,
    duration_secs: Option<f64>,
    /// Frames still to drop after an accurate seek landed early.
    skip_frames: usize,
    consecutive_errors: u32,
    planar: Vec<Vec<f32>>,
}

impl TrackDecoder {
    /// Opens and probes a file. Fails cleanly on missing, unreadable,
    /// corrupt or unsupported files.
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let open_error = |message: String| AudioError::Open {
            path: path.to_path_buf(),
            message,
        };

        let file = File::open(path).map_err(|e| open_error(e.to_string()))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }

        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| open_error(e.to_string()))?;

        let track = format
            .default_track(TrackType::Audio)
            .or_else(|| format.first_track_known_codec(TrackType::Audio))
            .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .ok_or_else(|| AudioError::Unsupported("unknown codec".into()))?;

        let decoder = codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| AudioError::Unsupported(e.to_string()))?;

        let sample_rate = params.sample_rate;
        let time_base = track.time_base;
        let duration_secs = track
            .duration
            .zip(time_base)
            .and_then(|(duration, tb)| tb.calc_duration(duration))
            .map(|time| time.as_secs_f64())
            .or_else(|| {
                track
                    .num_frames
                    .zip(sample_rate)
                    .map(|(frames, rate)| frames as f64 / f64::from(rate))
            });
        let track_id = track.id;

        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            sample_rate,
            duration_secs,
            skip_frames: 0,
            consecutive_errors: 0,
            planar: Vec::new(),
        })
    }

    /// Sample rate declared by the container, if known before decoding.
    pub fn sample_rate(&self) -> Option<u32> {
        self.sample_rate
    }

    /// Total duration, if the container declares it.
    pub fn duration_secs(&self) -> Option<f64> {
        self.duration_secs
    }

    /// Decodes the next packet and appends it to `out` as interleaved
    /// stereo. Returns the sample rate of the appended audio, or `None` at
    /// the end of the stream.
    pub fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<Option<u32>, AudioError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(None),
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(SymphoniaError::DecodeError(message)) => {
                    self.note_error(message)?;
                    continue;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }

            let buffer = match self.decoder.decode(&packet) {
                Ok(buffer) => buffer,
                Err(SymphoniaError::DecodeError(message)) => {
                    self.note_error(message)?;
                    continue;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            self.consecutive_errors = 0;

            let frames = buffer.frames();
            if frames == 0 {
                continue;
            }
            let rate = buffer.spec().rate();
            buffer.copy_to_vecs_planar::<f32>(&mut self.planar);

            let skip = self.skip_frames.min(frames);
            self.skip_frames -= skip;
            if skip == frames {
                continue;
            }
            mix_to_stereo(&self.planar, skip, frames, out);
            self.sample_rate.get_or_insert(rate);
            return Ok(Some(rate));
        }
    }

    /// Seeks to `secs` and returns the position actually reached.
    pub fn seek(&mut self, secs: f64) -> Result<f64, AudioError> {
        let target = secs.max(0.0);
        let time = Time::try_from_secs_f64(target)
            .ok_or_else(|| AudioError::Seek(format!("invalid position {target}")))?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| AudioError::Seek(e.to_string()))?;
        self.decoder.reset();

        let required = self.ts_to_secs(seeked.required_ts);
        let actual = self.ts_to_secs(seeked.actual_ts);
        self.skip_frames = match (required, actual, self.sample_rate) {
            (Some(required), Some(actual), Some(rate)) if required > actual => {
                ((required - actual) * f64::from(rate)).round() as usize
            }
            _ => 0,
        };
        Ok(required.unwrap_or(target))
    }

    fn ts_to_secs(&self, ts: Timestamp) -> Option<f64> {
        self.time_base
            .and_then(|tb| tb.calc_time(ts))
            .map(|time| time.as_secs_f64())
    }

    fn note_error(&mut self, message: &str) -> Result<(), AudioError> {
        self.consecutive_errors += 1;
        log::debug!("skipping undecodable packet: {message}");
        if self.consecutive_errors > MAX_CONSECUTIVE_ERRORS {
            Err(AudioError::Decode(format!(
                "too many consecutive errors (last: {message})"
            )))
        } else {
            Ok(())
        }
    }
}

/// Appends frames `start..end` of planar audio to `out` as interleaved
/// stereo. Mono is duplicated; multichannel (FL, FR, FC, ...) is folded down.
fn mix_to_stereo(planes: &[Vec<f32>], start: usize, end: usize, out: &mut Vec<f32>) {
    out.reserve((end - start) * 2);
    match planes {
        [] => {}
        [mono] => {
            for &sample in &mono[start..end] {
                out.extend_from_slice(&[sample, sample]);
            }
        }
        [left, right] => {
            for i in start..end {
                out.extend_from_slice(&[left[i], right[i]]);
            }
        }
        [left, right, center, ..] => {
            let norm = 1.0 / (1.0 + CENTER_MIX_GAIN);
            for i in start..end {
                let c = center[i] * CENTER_MIX_GAIN;
                out.extend_from_slice(&[(left[i] + c) * norm, (right[i] + c) * norm]);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    /// Writes a 16-bit PCM WAV file with a sine tone and returns its path.
    pub(crate) fn write_test_wav(name: &str, rate: u32, channels: u16, secs: f32) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join(name);

        let frames = (rate as f32 * secs) as u32;
        let data_len = frames * u32::from(channels) * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let t = i as f32 / rate as f32;
            let value = ((t * 440.0 * std::f32::consts::TAU).sin() * 0.5 * i16::MAX as f32) as i16;
            for _ in 0..channels {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let mut file = File::create(&path).expect("create wav");
        file.write_all(&bytes).expect("write wav");
        path
    }

    fn decode_all(decoder: &mut TrackDecoder) -> (Vec<f32>, Option<u32>) {
        let mut out = Vec::new();
        let mut rate = None;
        while let Some(r) = decoder.next_chunk(&mut out).expect("decode") {
            rate = Some(r);
        }
        (out, rate)
    }

    #[test]
    fn decodes_whole_wav_file() {
        let path = write_test_wav("whole.wav", 44_100, 2, 1.0);
        let mut decoder = TrackDecoder::open(&path).expect("open");
        assert_eq!(decoder.sample_rate(), Some(44_100));
        let duration = decoder.duration_secs().expect("duration");
        assert!((duration - 1.0).abs() < 0.01, "duration {duration}");
        let (samples, rate) = decode_all(&mut decoder);
        assert_eq!(rate, Some(44_100));
        assert_eq!(samples.len(), 44_100 * 2);
        assert!(samples.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn mono_is_duplicated_to_stereo() {
        let path = write_test_wav("mono.wav", 22_050, 1, 0.5);
        let mut decoder = TrackDecoder::open(&path).expect("open");
        let (samples, _) = decode_all(&mut decoder);
        assert_eq!(samples.len(), 11_025 * 2);
        assert!(samples.chunks(2).all(|frame| frame[0] == frame[1]));
    }

    #[test]
    fn seek_lands_near_target() {
        let path = write_test_wav("seek.wav", 48_000, 2, 2.0);
        let mut decoder = TrackDecoder::open(&path).expect("open");
        let reached = decoder.seek(1.5).expect("seek");
        assert!((reached - 1.5).abs() < 0.01, "reached {reached}");
        let (samples, _) = decode_all(&mut decoder);
        let remaining_secs = samples.len() as f64 / 2.0 / 48_000.0;
        assert!(
            (remaining_secs - 0.5).abs() < 0.02,
            "remaining {remaining_secs}"
        );
    }

    #[test]
    fn decodes_ogg_opus_file() {
        // One second of 440 Hz stereo (amplitude 1/8) encoded with libopus.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio/fixtures/tone.opus");
        let mut decoder = TrackDecoder::open(&path).expect("open");
        let (samples, rate) = decode_all(&mut decoder);
        assert_eq!(rate, Some(48_000));
        let secs = samples.len() as f64 / 2.0 / 48_000.0;
        assert!((secs - 1.0).abs() < 0.03, "decoded {secs} s");
        let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        assert!(peak > 0.05 && peak < 0.2, "peak {peak}");
    }

    #[test]
    fn missing_file_is_an_error() {
        let result = TrackDecoder::open(Path::new("Z:/definitely/not/here.mp3"));
        assert!(matches!(result, Err(AudioError::Open { .. })));
    }

    #[test]
    fn garbage_file_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join("music-core-tests");
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(format!("garbage-{}.mp3", std::process::id()));
        let noise: Vec<u8> = (0..4096u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        std::fs::write(&path, noise).expect("write");
        let result = std::panic::catch_unwind(|| {
            // Either it fails to open or decoding ends/fails cleanly.
            if let Ok(mut decoder) = TrackDecoder::open(&path) {
                let mut out = Vec::new();
                for _ in 0..10_000 {
                    if !matches!(decoder.next_chunk(&mut out), Ok(Some(_))) {
                        break;
                    }
                }
            }
        });
        assert!(result.is_ok(), "decoder panicked on garbage input");
    }

    #[test]
    fn truncated_wav_does_not_panic() {
        let path = write_test_wav("truncated.wav", 44_100, 2, 1.0);
        let bytes = std::fs::read(&path).expect("read");
        let cut = path.with_file_name("truncated-cut.wav");
        std::fs::write(&cut, &bytes[..bytes.len() / 3]).expect("write");
        let mut decoder = TrackDecoder::open(&cut).expect("open");
        let mut out = Vec::new();
        while let Ok(Some(_)) = decoder.next_chunk(&mut out) {}
        assert!(!out.is_empty());
    }
}
