//! Decides which playlist entries to download and which to skip as
//! duplicates, before anything is fetched.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    pub playlist_id: Option<String>,
}

/// A song already in the library, as far as duplicate detection cares.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KnownTrack {
    pub path: PathBuf,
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

/// Where the song of one playlist entry comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Slot {
    /// Downloaded by this import (video ID).
    Download(String),
    /// Same song as an earlier entry of this playlist (its video ID).
    SameAs(String),
    /// A song already in the library.
    Library(PathBuf),
    /// Saved by an earlier import (video ID). `fallback` is the library file
    /// named after the video or, failing that, a library song that matches;
    /// for imports made before video IDs were remembered.
    Archived {
        id: String,
        fallback: Option<PathBuf>,
    },
    /// Deleted or private video.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportPlan {
    pub to_download: Vec<PlaylistEntry>,
    pub skipped: Vec<SkippedEntry>,
    /// One slot per playlist entry, in playlist order.
    pub slots: Vec<Slot>,
}

/// Where an indexed song came from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Origin {
    /// A library file.
    Library(PathBuf),
    /// An earlier entry of this playlist (its video ID).
    Playlist(String),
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
            origin: Origin::Library(track.path.clone()),
        });
    }

    // Imported files are named "<title> [<video ID>].<ext>".
    let by_video_id: HashMap<&str, &Path> = library
        .iter()
        .filter_map(|track| Some((video_id_in_name(&track.path)?, track.path.as_path())))
        .collect();

    let mut plan = ImportPlan::default();
    let mut seen_ids = HashSet::new();
    for entry in entries {
        let skip = |reason| SkippedEntry {
            title: entry.title.clone(),
            reason,
        };
        if entry.id.is_empty() || UNAVAILABLE_TITLES.contains(&entry.title.as_str()) {
            plan.skipped.push(skip(SkipReason::Unavailable));
            plan.slots.push(Slot::Unavailable);
            continue;
        }
        if !seen_ids.insert(entry.id.clone()) {
            plan.skipped.push(skip(SkipReason::DuplicateInPlaylist));
            plan.slots.push(Slot::SameAs(entry.id.clone()));
            continue;
        }

        let (guess, title) = guess_song(&entry);
        let key = title_key(&title);
        let found = index.get(&key).and_then(|songs| {
            songs
                .iter()
                .find(|song| same_song(song, &guess, entry.duration_secs))
        });
        if archived_ids.contains(&entry.id) {
            let named = by_video_id.get(entry.id.as_str()).map(|p| p.to_path_buf());
            let fallback = named.or_else(|| {
                index.get(&key).and_then(|songs| {
                    songs.iter().find_map(|song| match &song.origin {
                        Origin::Library(path) if same_song(song, &guess, entry.duration_secs) => {
                            Some(path.clone())
                        }
                        _ => None,
                    })
                })
            });
            // Still indexed: another video of the same song must be skipped too.
            remember(&mut index, key, &guess, title, &entry);
            plan.skipped.push(skip(SkipReason::AlreadyDownloaded));
            plan.slots.push(Slot::Archived {
                id: entry.id.clone(),
                fallback,
            });
            continue;
        }
        if let Some(found) = found {
            let (reason, slot) = match &found.origin {
                Origin::Library(path) => (
                    SkipReason::InLibrary {
                        artist: found.artist.clone(),
                        title: found.title.clone(),
                    },
                    Slot::Library(path.clone()),
                ),
                Origin::Playlist(id) => (SkipReason::DuplicateInPlaylist, Slot::SameAs(id.clone())),
            };
            plan.skipped.push(skip(reason));
            plan.slots.push(slot);
            continue;
        }

        remember(&mut index, key, &guess, title, &entry);
        plan.slots.push(Slot::Download(entry.id.clone()));
        plan.to_download.push(entry);
    }
    plan
}

/// `Song [dQw4w9WgXcQ].opus` -> `dQw4w9WgXcQ`.
fn video_id_in_name(path: &Path) -> Option<&str> {
    let stem = path.file_stem()?.to_str()?.strip_suffix(']')?;
    let id = &stem[stem.rfind('[')? + 1..];
    (!id.is_empty() && !id.contains(' ')).then_some(id)
}

/// Indexes a song of this playlist so later entries can be compared to it.
fn remember(
    index: &mut HashMap<String, Vec<IndexedSong>>,
    key: String,
    guess: &ArtistGuess,
    title: String,
    entry: &PlaylistEntry,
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
        duration_secs: entry.duration_secs,
        origin: Origin::Playlist(entry.id.clone()),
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
            path: PathBuf::from(format!("C:/m/{title}.opus")),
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
    fn every_entry_gets_a_slot_in_playlist_order() {
        let archived = HashSet::from(["old".to_string()]);
        let library = [known("Adele", "Hello", 295.0), known("Ana", "Brisa", 200.0)];
        let plan = plan_import(
            vec![
                entry("new", "Eminem - Lose Yourself", "EminemVEVO", 326.0),
                entry("lib", "Adele - Hello", "AdeleVEVO", 295.0),
                entry("gone", "[Deleted video]", "", 0.0),
                entry("new", "Eminem - Lose Yourself", "EminemVEVO", 326.0),
                entry("old", "Ana - Brisa", "Ana", 200.5),
                entry("audio", "Eminem - Lose Yourself (Audio)", "Eminem", 325.0),
            ],
            &archived,
            &library,
        );
        assert_eq!(
            plan.slots,
            [
                Slot::Download("new".into()),
                Slot::Library(PathBuf::from("C:/m/Hello.opus")),
                Slot::Unavailable,
                Slot::SameAs("new".into()),
                Slot::Archived {
                    id: "old".into(),
                    fallback: Some(PathBuf::from("C:/m/Brisa.opus")),
                },
                Slot::SameAs("new".into()),
            ]
        );
    }

    #[test]
    fn archived_entries_find_files_named_after_the_video() {
        let mut library = known("Someone Else", "Renamed", 10.0);
        library.path = PathBuf::from("C:/m/Games/Wasteland [vid1].opus");
        let plan = plan_import(
            vec![entry("vid1", "Wasteland", "Label", 200.0)],
            &HashSet::from(["vid1".to_string()]),
            &[library],
        );
        assert_eq!(
            plan.slots,
            [Slot::Archived {
                id: "vid1".into(),
                fallback: Some(PathBuf::from("C:/m/Games/Wasteland [vid1].opus")),
            }]
        );
        assert_eq!(video_id_in_name(Path::new("a [b c].opus")), None);
        assert_eq!(video_id_in_name(Path::new("plain.opus")), None);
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
