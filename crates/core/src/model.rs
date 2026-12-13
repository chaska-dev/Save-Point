//! Basic data types shared between modules.

use std::path::{Path, PathBuf};

/// Stable identifier of a track in the library database.
pub type TrackId = i64;

/// What the player needs to know about a track. Library metadata is
/// optional so files outside the library (e.g. opened from the command line)
/// can be played too.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackInfo {
    pub path: PathBuf,
    pub track_id: Option<TrackId>,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
    /// Cached cover thumbnail, if the library has one.
    pub cover: Option<PathBuf>,
}

impl TrackInfo {
    /// Builds a track from a bare path, using the file stem as title.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let title = file_title(&path);
        Self {
            path,
            title,
            ..Self::default()
        }
    }
}

/// Human-readable title derived from a file name.
pub fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// File extensions the player can decode (lowercase, without dot).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "mp4", "aac",
];

/// True when the path has a supported audio extension.
pub fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            SUPPORTED_EXTENSIONS
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(ext))
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_comes_from_file_stem() {
        let track = TrackInfo::from_path("D:/Music/01 - Intro.flac");
        assert_eq!(track.title, "01 - Intro");
    }

    #[test]
    fn extension_check_ignores_case() {
        assert!(is_supported_audio(Path::new("a.MP3")));
        assert!(is_supported_audio(Path::new("b.flac")));
        assert!(is_supported_audio(Path::new("d.opus")));
        assert!(!is_supported_audio(Path::new("c.txt")));
        assert!(!is_supported_audio(Path::new("no_extension")));
    }
}
