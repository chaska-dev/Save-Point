//! Error types shared across the core crate.

use std::path::PathBuf;

/// Result alias used throughout the core crate.
pub type Result<T> = std::result::Result<T, CoreError>;

/// Every recoverable failure the core can report. Nothing in the core panics
/// on bad input; callers decide how to surface these errors.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid config file {path}: {message}")]
    ConfigParse { path: PathBuf, message: String },

    #[error("cannot serialize config: {0}")]
    ConfigSerialize(String),

    #[error("this system has no standard {0} directory")]
    MissingDirectory(&'static str),
}

impl CoreError {
    /// Wraps an I/O error together with the path that caused it.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
