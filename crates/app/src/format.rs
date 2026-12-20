//! Text formatting shared by the UI bridges.

use music_core::model::TrackInfo;

use crate::i18n::tr;

/// Shown when a track has no album tag (English key, see [`or_unknown`]).
pub const UNKNOWN_ALBUM: &str = "Unknown album";

/// Under an artist's name when it stands for their songs without an album.
pub const NO_ALBUM: &str = "No album";

/// Shown when a track has no artist tag.
pub const UNKNOWN_ARTIST: &str = "Unknown artist";

/// Formats seconds as `m:ss`, or `h:mm:ss` from one hour on.
pub fn format_time(secs: f64) -> String {
    let total = if secs.is_finite() && secs > 0.0 {
        secs.floor() as u64
    } else {
        0
    };
    let (hours, minutes, seconds) = (total / 3600, (total / 60) % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Formats an optional duration in milliseconds; empty when unknown.
pub fn format_duration_ms(ms: Option<u64>) -> String {
    ms.map(|ms| format_time(ms as f64 / 1000.0))
        .unwrap_or_default()
}

/// "Artist — Album", whichever parts are known.
pub fn subtitle(track: &TrackInfo) -> String {
    match (track.artist.as_deref(), track.album.as_deref()) {
        (Some(artist), Some(album)) => format!("{artist} — {album}"),
        (Some(artist), None) => artist.to_owned(),
        (None, Some(album)) => album.to_owned(),
        (None, None) => String::new(),
    }
}

/// The text itself, or `fallback` (translated) when empty.
pub fn or_unknown<'a>(text: &'a str, fallback: &'static str) -> &'a str {
    if text.is_empty() { tr(fallback) } else { text }
}

/// "1 song" / "12 songs", with the word translated.
pub fn count_label(count: u32, singular: &'static str, plural: &'static str) -> String {
    if count == 1 {
        format!("1 {}", tr(singular))
    } else {
        format!("{count} {}", tr(plural))
    }
}

/// First letter of a name, uppercased, for avatars.
pub fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(9.9), "0:09");
        assert_eq!(format_time(65.0), "1:05");
        assert_eq!(format_time(3_725.0), "1:02:05");
        assert_eq!(format_time(-3.0), "0:00");
        assert_eq!(format_time(f64::NAN), "0:00");
        assert_eq!(format_duration_ms(None), "");
        assert_eq!(format_duration_ms(Some(61_000)), "1:01");
    }

    #[test]
    fn subtitle_joins_known_parts() {
        let mut track = TrackInfo::from_path("x.mp3");
        assert_eq!(subtitle(&track), "");
        track.artist = Some("A".into());
        assert_eq!(subtitle(&track), "A");
        track.album = Some("B".into());
        assert_eq!(subtitle(&track), "A — B");
    }

    #[test]
    fn helpers() {
        assert_eq!(or_unknown("", UNKNOWN_ARTIST), UNKNOWN_ARTIST);
        assert_eq!(or_unknown("X", UNKNOWN_ARTIST), "X");
        assert_eq!(count_label(1, "song", "songs"), "1 song");
        assert_eq!(count_label(3, "song", "songs"), "3 songs");
        assert_eq!(initial("  élan"), "É");
        assert_eq!(initial("…"), "?");
    }
}
