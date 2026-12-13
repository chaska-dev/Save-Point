//! Finds another copy of a song whose video cannot be downloaded.
//!
//! Labels often block their own upload in some countries while the same
//! recording stays available under another ID. When a download fails, the
//! song is searched first on YouTube Music (official songs only), then on
//! plain YouTube (any uploader). A result is accepted only if its title
//! matches and its length is within a few seconds of the original; plain
//! YouTube results also need a known original length and, when both sides
//! name an artist, the same artist.

use super::names::{artist_key, artists_match, clean_channel, parse_video_title, title_key};
use super::plan::{PlaylistEntry, SAME_SONG_TOLERANCE_SECS};

/// YouTube Music search; the `#songs` fragment keeps official audio only.
const MUSIC_SEARCH_URL: &str = "https://music.youtube.com/search?q=";
const SONGS_TAB: &str = "#songs";

/// Search results checked for each blocked song and source.
pub const MAX_CANDIDATES: usize = 5;

/// Where another copy is searched, in order of preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// YouTube Music songs: official audio from the label.
    Music,
    /// Plain YouTube videos: may be an upload by a fan.
    Videos,
}

/// Every source, best first.
pub const SOURCES: [Source; 2] = [Source::Music, Source::Videos];

/// Search text for a song: its cleaned title followed by the best artist
/// guess (credit, `Artist - Title` prefix, then channel).
pub fn search_query(entry: &PlaylistEntry) -> String {
    let parsed = parse_video_title(&entry.title);
    match artist_guess(entry) {
        Some(artist) => format!("{} {artist}", parsed.title),
        None => parsed.title,
    }
}

/// What yt-dlp is given to search `query` on `source`.
pub fn search_target(query: &str, source: Source) -> String {
    match source {
        Source::Music => format!("{MUSIC_SEARCH_URL}{}{SONGS_TAB}", percent_encode(query)),
        Source::Videos => format!("ytsearch{MAX_CANDIDATES}:{query}"),
    }
}

/// Search results that are the same song as `original`, best first.
///
/// Titles are compared with their comparison keys, both as written and
/// with an `Artist - ` prefix removed, so `Eminem - Lose Yourself` matches
/// `Lose Yourself`. Plain YouTube results must also have a compatible
/// length and artist, since anyone can upload anything there.
pub fn matching_results<'a>(
    original: &PlaylistEntry,
    results: &'a [PlaylistEntry],
    source: Source,
) -> Vec<&'a PlaylistEntry> {
    let wanted = title_keys(&original.title);
    if wanted.is_empty() {
        return Vec::new();
    }
    if source == Source::Videos && original.duration_secs.is_none() {
        return Vec::new();
    }
    let original_artist = artist_guess(original).map(|a| artist_key(&a));
    results
        .iter()
        .filter(|r| r.id != original.id && !r.id.is_empty())
        .filter(|r| title_keys(&r.title).iter().any(|k| wanted.contains(k)))
        .filter(|r| source == Source::Music || same_length(original, r))
        .filter(|r| source == Source::Music || compatible_artist(original_artist.as_deref(), r))
        .collect()
}

/// yt-dlp `--match-filters` expression that only lets through recordings
/// as long as the original, give or take [`SAME_SONG_TOLERANCE_SECS`].
pub fn duration_filter(duration_secs: f64) -> String {
    let min = (duration_secs - SAME_SONG_TOLERANCE_SECS).floor().max(0.0);
    let max = (duration_secs + SAME_SONG_TOLERANCE_SECS).ceil();
    format!("duration >= {min} & duration <= {max}")
}

/// Credit, `Artist - Title` prefix, then cleaned channel name.
fn artist_guess(entry: &PlaylistEntry) -> Option<String> {
    entry
        .artist
        .clone()
        .or_else(|| parse_video_title(&entry.title).artist)
        .or_else(|| entry.uploader.as_deref().and_then(clean_channel))
}

/// Comparison keys of a title as written and without an artist prefix.
fn title_keys(title: &str) -> Vec<String> {
    let mut keys = vec![title_key(title), title_key(&parse_video_title(title).title)];
    keys.retain(|k| !k.is_empty());
    keys.dedup();
    keys
}

/// Lengths within the tolerance; an unknown result length is checked later
/// by the download's duration filter.
fn same_length(original: &PlaylistEntry, result: &PlaylistEntry) -> bool {
    match (original.duration_secs, result.duration_secs) {
        (Some(a), Some(b)) => (a - b).abs() <= SAME_SONG_TOLERANCE_SECS,
        _ => true,
    }
}

/// A plain YouTube result naming another artist in its title is a
/// different recording (a cover, a tribute...).
fn compatible_artist(original: Option<&str>, result: &PlaylistEntry) -> bool {
    let (Some(original), Some(named)) = (original, parse_video_title(&result.title).artist) else {
        return true;
    };
    artists_match(original, &artist_key(&named))
}

/// Percent-encodes text for a URL query (UTF-8, unreserved characters kept).
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, title: &str) -> PlaylistEntry {
        PlaylistEntry {
            id: id.into(),
            title: title.into(),
            ..PlaylistEntry::default()
        }
    }

    fn timed(id: &str, title: &str, secs: f64) -> PlaylistEntry {
        PlaylistEntry {
            duration_secs: Some(secs),
            ..entry(id, title)
        }
    }

    fn ids<'a>(found: &[&'a PlaylistEntry]) -> Vec<&'a str> {
        found.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn query_uses_title_and_best_artist() {
        let mut song = entry("a", "Sucker (from the series Arcane League of Legends)");
        song.uploader = Some("Marcus King - Topic".into());
        assert_eq!(
            search_query(&song),
            "Sucker (from the series Arcane League of Legends) Marcus King"
        );

        let parsed = entry("b", "Eminem - Lose Yourself (Official Video)");
        assert_eq!(search_query(&parsed), "Lose Yourself Eminem");

        let mut credited = entry("c", "Enemy");
        credited.artist = Some("Imagine Dragons".into());
        credited.uploader = Some("Some Label".into());
        assert_eq!(search_query(&credited), "Enemy Imagine Dragons");
    }

    #[test]
    fn search_targets_per_source() {
        assert_eq!(
            search_target("这样 & Isha's", Source::Music),
            "https://music.youtube.com/search?q=%E8%BF%99%E6%A0%B7%20%26%20Isha%27s#songs"
        );
        assert_eq!(
            search_target("Remember Me d4vd", Source::Videos),
            "ytsearch5:Remember Me d4vd"
        );
    }

    #[test]
    fn only_same_titles_from_other_videos_match() {
        let original = entry(
            "blocked",
            "Sucker (from the series Arcane League of Legends)",
        );
        let results = [
            entry(
                "blocked",
                "Sucker (from the series Arcane League of Legends)",
            ),
            entry("other", "The Kiss"),
            entry("good", "Sucker (from the series Arcane League of Legends)"),
            entry("plain", "Sucker"),
            entry("remix", "Sucker (Remix)"),
        ];
        assert_eq!(
            ids(&matching_results(&original, &results, Source::Music)),
            ["good", "plain"]
        );
    }

    #[test]
    fn artist_prefixes_do_not_hide_a_match() {
        let original = entry("blocked", "Eminem - Lose Yourself (Official Video)");
        let results = [entry("song", "Lose Yourself")];
        assert_eq!(
            ids(&matching_results(&original, &results, Source::Music)),
            ["song"]
        );
    }

    #[test]
    fn plain_youtube_needs_length_and_artist() {
        let mut original = timed(
            "blocked",
            "Remember Me (from the series Arcane League of Legends)",
            123.0,
        );
        original.uploader = Some("d4vd".into());
        let results = [
            timed(
                "extended",
                "d4vd - Remember Me (from \"Arcane\" Season 2 - Extended Netflix Version)",
                274.0,
            ),
            timed(
                "lyrics",
                "d4vd - Remember Me (from the series Arcane League of Legends) [Lyrics]",
                122.0,
            ),
            timed("cover", "Someone Else - Remember Me (Arcane)", 123.0),
            timed(
                "full",
                "Remember Me (Full Version) | Arcane Season 2",
                222.0,
            ),
            entry("unknown", "Remember Me"),
        ];
        assert_eq!(
            ids(&matching_results(&original, &results, Source::Videos)),
            ["lyrics", "unknown"]
        );

        original.duration_secs = None;
        assert!(matching_results(&original, &results, Source::Videos).is_empty());
    }

    #[test]
    fn duration_filter_spans_the_tolerance() {
        assert_eq!(duration_filter(225.0), "duration >= 222 & duration <= 228");
        assert_eq!(duration_filter(1.5), "duration >= 0 & duration <= 5");
    }
}
