//! UI-independent core of the music player.
//!
//! Everything here must stay free of UI dependencies so it can be tested
//! quickly and reused by any front end.

pub mod audio;
pub mod config;
pub mod error;
pub mod extensions;
pub mod files;
pub mod importer;
pub mod library;
pub mod model;
pub mod now_playing;
pub mod paths;
pub mod playback;
pub mod update;

#[cfg(test)]
mod test_util;

pub use config::Config;
pub use error::{CoreError, Result};
pub use paths::AppPaths;
