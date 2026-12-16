//! Low-level audio pipeline: decode (symphonia) -> resample (rubato) ->
//! lock-free ring buffer (rtrb) -> device output (cpal).
//!
//! Everything downstream of the decoder works on interleaved stereo `f32`
//! at the output device's sample rate.

pub mod decoder;
pub mod levels;
pub mod output;
pub mod resampler;

/// Channels used inside the pipeline (sources are up/down-mixed to stereo).
pub const PIPELINE_CHANNELS: usize = 2;

/// Errors of the audio pipeline. None of them are fatal for the app.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("cannot open {path}: {message}")]
    Open {
        path: std::path::PathBuf,
        message: String,
    },

    #[error("unsupported audio: {0}")]
    Unsupported(String),

    #[error("decode failed: {0}")]
    Decode(String),

    #[error("seek failed: {0}")]
    Seek(String),

    #[error("resampler error: {0}")]
    Resample(String),

    #[error("no audio output device available")]
    NoDevice,

    #[error("audio output error: {0}")]
    Output(String),
}
