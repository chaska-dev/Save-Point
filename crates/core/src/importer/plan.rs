//! Decides which playlist entries to download and which to skip as
//! duplicates, before anything is fetched.

use std::collections::{HashMap, HashSet};

use super::names::{artist_key, artists_match, clean_channel, parse_video_title, title_key};

/// Two recordings whose lengths differ by more than this are different songs.
pub const SAME_SONG_TOLERANCE_SECS: f64 = 3.0;

/// Tighter tolerance used when only the title (not the artist) matches.
pub const TITLE_ONLY_TOLERANCE_SECS: f64 = 2.0;

/// Titles YouTube shows for entries that can no longer be played.
const UNAVAILABLE_TITLES: &[&str] = &["[Deleted video]", "[Private video]", "[Unavailable video]"];

/// One entry of a playlist as listed by `yt-dlp --flat-playlist`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaylistEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    /// Real artist credit (YouTube Music); `None` for plain videos.
    pub artist: Option<String>,
    pub duration_secs: Option<f64>,
    pub playlist_index: Option<u32>,
    pub playlist_title: Option<String>,
}

/// A song already in the library, as far as duplicate detection cares.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KnownTrack {
    pub title: String,
    pub artist: String,
    pub duration_secs: Option<f64>,
}

/// Why an entry is not downloaded.
#[derive(Debug, Clone, PartialEq)]
pub enum SkipReason {
    /// Downloaded by an earlier import (recorded in the archive file).
    AlreadyDownloaded,
    /// The same video, or the same song, appears earlier in this playlist.
    DuplicateInPlaylist,
    /// A matching song is already in the library.
    InLibrary { artist: String, title: String },
    /// Deleted or private video.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkippedEntry {
    pub title: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportPlan {
    pub to_download: Vec<PlaylistEntry>,
    pub skipped: Vec<SkippedEntry>,
}

/// Where an indexed song came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Library,
    Playlist,
}

struct IndexedSong {
    artist: String,
    title: String,
    artist_key: String,
    duration_secs: Option<f64>,
    origin: Origin,
}

/// How confident we are about an entry's artist.
enum ArtistGuess {
    /// From YouTube Music or an `Artist - Title` video title.
    Credited(String),
    /// Only the uploading channel, which may be a label.
    Channel(String),
    Unknown,
}

/// Splits `entries` into downloads and skips. Entries are checked against
/// the archive of earlier imports, against each other and against the
/// library (same title and artist, lengths within a few seconds).
pub fn plan_import(
    entries: Vec<PlaylistEntry>,
    archived_ids: &HashSet<String>,
    library: &[KnownTrack],
) -> ImportPlan {
    let mut index: HashMap<String, Vec<IndexedSong>> = HashMap::new();
    for track in library {
        let key = title_key(&track.title);
        if key.is_empty() {
            continue;
        }
        index.entry(key).or_default().push(IndexedSong {
            artist: track.artist.clone(),
            title: track.title.clone(),
            artist_key: artist_key(&track.artist),
            duration_secs: track.duration_secs,
            origin: Origin::Library,
        });
    }

    let mut plan = ImportPlan::default();
    let mut seen_ids = HashSet::new();
    for entry in entries {
        let skip = |reason| SkippedEntry {
            title: entry.title.clone(),
            reason,
        };
        if entry.id.is_empty() || UNAVAILABLE_TITLES.contains(&entry.title.as_str()) {
            plan.skipped.push(skip(SkipReason::Unavailable));
            continue;
        }
        if !seen_ids.insert(entry.id.clone()) {
            plan.skipped.push(skip(SkipReason::DuplicateInPlaylist));
            continue;
        }

        let (guess, title) = guess_song(&entry);
        let key = title_key(&title);
        if archived_ids.contains(&entry.id) {
            // Still indexed: another video of the same song must be skipped too.
            remember(&mut index, key, &guess, title, entry.duration_secs);
            plan.skipped.push(skip(SkipReason::AlreadyDownloaded));
            continue;
        }
        if let Some(found) = index.get(&key).and_then(|songs| {
            songs
                .iter()
                .find(|song| same_song(song, &guess, entry.duration_secs))
        }) {
            let reason = match found.origin {
                Origin::Library => SkipReason::InLibrary {
                    artist: found.artist.clone(),
                    title: found.title.clone(),
                },
                Origin::Playlist => SkipReason::DuplicateInPlaylist,
            };
            plan.skipped.push(skip(reason));
            continue;
        }

        remember(&mut index, key, &guess, title, entry.duration_secs);
        plan.to_download.push(entry);
    }
    plan
}

/// Indexes a song of this playlist so later entries can be compared to it.
fn remember(
    index: &mut HashMap<String, Vec<IndexedSong>>,
    key: String,
    guess: &ArtistGuess,
    title: String,
    duration_secs: Option<f64>,
) {
    if key.is_empty() {
        return;
    }
    let artist = match guess {
        ArtistGuess::Credited(name) | ArtistGuess::Channel(name) => name.clone(),
        ArtistGuess::Unknown => String::new(),
    };
    index.entry(key).or_default().push(IndexedSong {
        artist_key: artist_key(&artist),
        artist,
        title,
        duration_secs,
        origin: Origin::Playlist,
    });
}

fn guess_song(entry: &PlaylistEntry) -> (ArtistGuess, String) {
    if let Some(artist) = entry.artist.as_deref().filter(|a| !a.trim().is_empty()) {
        let title = super::names::clean_title(&entry.title);
        return (ArtistGuess::Credited(artist.trim().to_string()), title);
    }
    let parsed = parse_video_title(&entry.title);
    let guess = match (
        parsed.artist,
        entry.uploader.as_deref().and_then(clean_channel),
    ) {
        (Some(artist), _) => ArtistGuess::Credited(artist),
        (None, Some(channel)) => ArtistGuess::Channel(channel),
        (None, None) => ArtistGuess::Unknown,
    };
    (guess, parsed.title)
}

fn same_song(song: &IndexedSong, guess: &ArtistGuess, duration: Option<f64>) -> bool {
    let close = |tolerance: f64| match (song.duration_secs, duration) {
        (Some(a), Some(b)) => (a - b).abs() <= tolerance,
        _ => false,
    };
    let lengths_compatible = match (song.duration_secs, duration) {
        (Some(_), Some(_)) => close(SAME_SONG_TOLERANCE_SECS),
        _ => true,
    };
    if !lengths_compatible {
        return false;
    }
    match guess {
        ArtistGuess::Credited(artist) => artists_match(&song.artist_key, &artist_key(artist)),
        ArtistGuess::Channel(channel) => {
            artists_match(&song.artist_key, &artist_key(channel))
                || close(TITLE_ONLY_TOLERANCE_SECS)
        }
        ArtistGuess::Unknown => close(TITLE_ONLY_TOLERANCE_SECS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, title: &str, uploader: &str, secs: f64) -> PlaylistEntry {
        PlaylistEntry {
            id: id.into(),
            url: format!("https://www.youtube.com/watch?v={id}"),
            title: title.into(),
            uploader: Some(uploader.into()),
            duration_secs: Some(secs),
            ..PlaylistEntry::default()
        }
    }

    fn known(artist: &str, title: &str, secs: f64) -> KnownTrack {
        KnownTrack {
            title: title.into(),
            artist: artist.into(),
            duration_secs: Some(secs),
        }
    }

    fn reasons(plan: &ImportPlan) -> Vec<&SkipReason> {
        plan.skipped.iter().map(|s| &s.reason).collect()
    }

    #[test]
    fn new_songs_are_downloaded() {
        let plan = plan_import(
            vec![entry("a", "Eminem - Lose Yourself", "EminemVEVO", 326.0)],
            &HashSet::new(),
            &[],
        );
        assert_eq!(plan.to_download.len(), 1);
        assert!(plan.skipped.is_empty());
    }

    #[test]
    fn archived_and_repeated_ids_are_skipped() {
        let archived = HashSet::from(["a".to_string()]);
        let plan = plan_import(
            vec![
                entry("a", "Song A", "x", 200.0),
                entry("b", "Song B", "x", 200.0),
                entry("b", "Song B", "x", 200.0),
            ],
            &archived,
            &[],
        );
        assert_eq!(plan.to_download.len(), 1);
        assert_eq!(
            reasons(&plan),
            [
                &SkipReason::AlreadyDownloaded,
                &SkipReason::DuplicateInPlaylist
            ]
        );
    }

    #[test]
    fn songs_in_library_are_skipped() {
        let library = [known("Eminem", "Lose Yourself", 326.5)];
        let plan = plan_import(
            vec![entry(
                "a",
                "Eminem - Lose Yourself (Official Video)",
                "EminemVEVO",
                325.0,
            )],
            &HashSet::new(),
            &library,
        );
        assert!(plan.to_download.is_empty());
        assert!(matches!(reasons(&plan)[0], SkipReason::InLibrary { .. }));
    }

    #[test]
    fn different_lengths_or_versions_are_not_duplicates() {
        let library = [known("Eminem", "Lose Yourself", 326.0)];
        let plan = plan_import(
            vec![
                // Music video with a long intro.
                entry("a", "Eminem - Lose Yourself", "EminemVEVO", 340.0),
                entry("b", "Eminem - Lose Yourself (Live)", "EminemVEVO", 326.0),
            ],
            &HashSet::new(),
            &library,
        );
        assert_eq!(plan.to_download.len(), 2);
    }

    #[test]
    fn same_song_twice_in_playlist_is_downloaded_once() {
        let plan = plan_import(
            vec![
                entry("a", "TWICE \"FANCY\" M/V", "JYP Entertainment", 214.0),
                entry("b", "TWICE 'FANCY' (Official Audio)", "TWICE", 213.0),
            ],
            &HashSet::new(),
            &[],
        );
        assert_eq!(plan.to_download.len(), 1);
        assert_eq!(reasons(&plan), [&SkipReason::DuplicateInPlaylist]);
    }

    #[test]
    fn label_channels_match_by_title_and_exact_length() {
        let library = [known("NewJeans", "Hype Boy", 179.0)];
        let plan = plan_import(
            vec![entry("a", "Hype Boy", "HYBE LABELS", 180.0)],
            &HashSet::new(),
            &library,
        );
        assert!(plan.to_download.is_empty());

        let plan = plan_import(
            vec![entry("a", "Hype Boy", "HYBE LABELS", 184.0)],
            &HashSet::new(),
            &library,
        );
        assert_eq!(plan.to_download.len(), 1);
    }

    #[test]
    fn credited_artist_must_match() {
        let library = [known("Adele", "Hello", 295.0)];
        let plan = plan_import(
            vec![entry(
                "a",
                "Lionel Richie - Hello",
                "LionelRichieVEVO",
                295.0,
            )],
            &HashSet::new(),
            &library,
        );
        assert_eq!(plan.to_download.len(), 1);
    }

    #[test]
    fn other_videos_of_imported_songs_are_skipped() {
        let archived = HashSet::from(["a".to_string()]);
        let plan = plan_import(
            vec![
                entry("a", "TWICE \"FANCY\" M/V", "JYP Entertainment", 214.0),
                entry("b", "TWICE 'FANCY' (Official Audio)", "TWICE", 213.0),
            ],
            &archived,
            &[],
        );
        assert!(plan.to_download.is_empty());
        assert_eq!(
            reasons(&plan),
            [
                &SkipReason::AlreadyDownloaded,
                &SkipReason::DuplicateInPlaylist
            ]
        );
    }

    #[test]
    fn unavailable_entries_are_skipped() {
        let plan = plan_import(
            vec![entry("a", "[Deleted video]", "", 0.0)],
            &HashSet::new(),
            &[],
        );
        assert!(plan.to_download.is_empty());
        assert_eq!(reasons(&plan), [&SkipReason::Unavailable]);
    }
}
