//! Final tags of an imported file: resolved from what yt-dlp and the
//! playlist listing know, then written with lofty (the cover art yt-dlp
//! embedded is kept).

use std::fs::File;
use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::mp4::{Atom, AtomData, AtomIdent, Mp4File};
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OpusFile, VorbisFile};
use lofty::tag::items::Timestamp;
use lofty::tag::{Accessor, TagExt};

use super::names::{clean_channel, clean_title, parse_video_title};
use super::plan::PlaylistEntry;
use super::protocol::DownloadedFile;

/// Tag values to write. `None` leaves the existing value alone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResolvedTags {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub track_no: Option<u32>,
    pub year: Option<i32>,
    /// Set after the whole import, once every song of an album is known.
    pub album_artist: Option<String>,
}

/// Name used for albums whose songs credit different main artists.
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// Album artist of each album among `songs`: the shared main (first
/// credited) artist, or "Various Artists" when the songs disagree.
/// YouTube does not report album artists, and without one the library would
/// split a soundtrack into one album per singer.
pub fn album_artists<'a>(
    songs: impl IntoIterator<Item = &'a ResolvedTags>,
) -> std::collections::HashMap<String, String> {
    let mut albums: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for song in songs {
        let (Some(album), Some(artist)) = (&song.album, &song.artist) else {
            continue;
        };
        let main = artist
            .split(", ")
            .next()
            .unwrap_or(artist)
            .trim()
            .to_string();
        albums
            .entry(album.clone())
            .and_modify(|current| {
                if !current.eq_ignore_ascii_case(&main) {
                    *current = VARIOUS_ARTISTS.to_string();
                }
            })
            .or_insert(main);
    }
    albums
}

/// Picks the best title, artist and album for a download.
///
/// YouTube Music credits (artist + track) win; otherwise the video title is
/// parsed (`Artist - Song`, `ARTIST 'Song'`), and the channel is the last
/// resort for the artist. Songs without a YouTube Music album get no album:
/// the imported playlist already keeps them together, in order, and a
/// playlist name used as album made every song of the playlist share one
/// cover in the library.
pub fn resolve_tags(file: &DownloadedFile, entry: Option<&PlaylistEntry>) -> ResolvedTags {
    let video_title = if file.title.is_empty() {
        entry.map(|e| e.title.clone()).unwrap_or_default()
    } else {
        file.title.clone()
    };
    let credited = file
        .artist
        .as_deref()
        .or_else(|| entry.and_then(|e| e.artist.as_deref()))
        .map(unique_artists);

    let (title, artist) = match (credited, &file.track) {
        (Some(artist), Some(track)) => (clean_title(track), Some(artist)),
        (Some(artist), None) => (clean_title(&video_title), Some(artist)),
        (None, _) => {
            let parsed = parse_video_title(&video_title);
            let channel = file
                .uploader
                .as_deref()
                .or_else(|| entry.and_then(|e| e.uploader.as_deref()))
                .and_then(clean_channel);
            (parsed.title, parsed.artist.or(channel))
        }
    };

    let (album, track_no) = (file.album.clone(), None);

    ResolvedTags {
        title,
        artist,
        album,
        track_no,
        year: file.year,
        album_artist: None,
    }
}

/// YouTube Music repeats credits (`MONACA, MONACA, MONACA`); keeps each
/// name once, in order.
fn unique_artists(credits: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in credits.split(", ").map(str::trim).filter(|n| !n.is_empty()) {
        if !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Writes `tags` into the file, replacing title/artist/album and removing
/// the video description yt-dlp stores as a comment.
///
/// Only the tag formats yt-dlp produces for audio are handled (Vorbis
/// comments in Opus/Ogg, `ilst` in M4A). Using the format-specific writers
/// instead of lofty's generic one keeps every other writer out of the binary.
pub fn write_tags(path: &Path, tags: &ResolvedTags) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "opus" => write_vorbis_comments(path, tags, read_opus_comments),
        "ogg" | "oga" => write_vorbis_comments(path, tags, |path| {
            read_vorbis_comments(path).or_else(|_| read_opus_comments(path))
        }),
        "m4a" | "mp4" => write_ilst(path, tags),
        other => Err(format!("cannot tag .{other} files")),
    }
}

fn read_with<T: AudioFile>(path: &Path) -> Result<T, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    T::read_from(&mut file, ParseOptions::new()).map_err(|e| e.to_string())
}

fn read_opus_comments(path: &Path) -> Result<VorbisComments, String> {
    read_with::<OpusFile>(path).map(|file| file.vorbis_comments().clone())
}

fn read_vorbis_comments(path: &Path) -> Result<VorbisComments, String> {
    read_with::<VorbisFile>(path).map(|file| file.vorbis_comments().clone())
}

fn write_vorbis_comments(
    path: &Path,
    tags: &ResolvedTags,
    read: impl Fn(&Path) -> Result<VorbisComments, String>,
) -> Result<(), String> {
    let mut comments = read(path)?;
    apply(&mut comments, tags);
    if let Some(album_artist) = &tags.album_artist {
        comments.insert("ALBUMARTIST".into(), album_artist.clone());
    }
    // Vorbis keys are case-insensitive; ffmpeg writes them in lowercase.
    let noise: Vec<String> = comments
        .items()
        .map(|(key, _)| key)
        .filter(|key| {
            VORBIS_NOISE_KEYS
                .iter()
                .any(|n| n.eq_ignore_ascii_case(key))
        })
        .map(String::from)
        .collect();
    for key in &noise {
        comments.remove(key).for_each(drop);
    }
    comments
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| e.to_string())
}

fn write_ilst(path: &Path, tags: &ResolvedTags) -> Result<(), String> {
    let mut file = read_with::<Mp4File>(path)?;
    let mut ilst = file.ilst_mut().map(|ilst| ilst.clone()).unwrap_or_default();
    apply(&mut ilst, tags);
    if let Some(album_artist) = &tags.album_artist {
        ilst.replace_atom(Atom::new(
            AtomIdent::Fourcc(*b"aART"),
            AtomData::UTF8(album_artist.clone()),
        ));
    }
    for ident in MP4_NOISE_ATOMS {
        ilst.remove(&AtomIdent::Fourcc(**ident)).for_each(drop);
    }
    ilst.save_to_path(path, WriteOptions::default())
        .map_err(|e| e.to_string())
}

/// Description fields yt-dlp copies from the video page.
const VORBIS_NOISE_KEYS: &[&str] = &["COMMENT", "DESCRIPTION", "SYNOPSIS", "PURL"];
const MP4_NOISE_ATOMS: &[&[u8; 4]] = &[b"\xa9cmt", b"desc", b"ldes"];

fn apply(tag: &mut impl Accessor, tags: &ResolvedTags) {
    if !tags.title.is_empty() {
        tag.set_title(tags.title.clone());
    }
    if let Some(artist) = &tags.artist {
        tag.set_artist(artist.clone());
    }
    if let Some(album) = &tags.album {
        tag.set_album(album.clone());
    }
    if let Some(track) = tags.track_no.filter(|n| *n > 0) {
        tag.set_track(track);
    }
    // yt-dlp stores the upload date as `YYYYMMDD`, which players read
    // poorly; the year alone is what the library shows.
    if let Some(year) = tags.year.and_then(|y| u16::try_from(y).ok()) {
        tag.set_date(Timestamp {
            year,
            ..Timestamp::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(title: &str) -> DownloadedFile {
        DownloadedFile {
            id: "abc".into(),
            title: title.into(),
            uploader: Some("EminemVEVO".into()),
            ..DownloadedFile::default()
        }
    }

    fn entry_in(playlist: &str, index: u32) -> PlaylistEntry {
        PlaylistEntry {
            id: "abc".into(),
            playlist_title: Some(playlist.into()),
            playlist_index: Some(index),
            ..PlaylistEntry::default()
        }
    }

    #[test]
    fn youtube_music_credits_win() {
        let downloaded = DownloadedFile {
            artist: Some("NewJeans".into()),
            track: Some("Hype Boy".into()),
            album: Some("New Jeans".into()),
            ..file("NewJeans (뉴진스) 'Hype Boy' Official MV")
        };
        let tags = resolve_tags(&downloaded, Some(&entry_in("Mix", 3)));
        assert_eq!(tags.title, "Hype Boy");
        assert_eq!(tags.artist.as_deref(), Some("NewJeans"));
        assert_eq!(tags.album.as_deref(), Some("New Jeans"));
        assert_eq!(tags.track_no, None);
    }

    #[test]
    fn album_artist_is_shared_main_artist_or_various() {
        let song = |album: &str, artist: &str| ResolvedTags {
            album: Some(album.into()),
            artist: Some(artist.into()),
            ..ResolvedTags::default()
        };
        let songs = [
            song("FIRESTARTER", "K/DA, League of Legends, Mimi Webb"),
            song("FIRESTARTER", "K/DA, League of Legends, i-dle"),
            song("Arcane", "Bea Miller"),
            song("Arcane", "Imagine Dragons, JID"),
            song("Solo", "Eminem"),
        ];
        let albums = album_artists(&songs);
        assert_eq!(albums["FIRESTARTER"], "K/DA");
        assert_eq!(albums["Arcane"], VARIOUS_ARTISTS);
        assert_eq!(albums["Solo"], "Eminem");
    }

    #[test]
    fn repeated_credits_are_merged() {
        let downloaded = DownloadedFile {
            artist: Some("Keiichi Okabe, YOKO TARO, Keiichi Okabe, keiichi okabe".into()),
            track: Some("Weight of the World".into()),
            ..file("Weight of the World")
        };
        let tags = resolve_tags(&downloaded, None);
        assert_eq!(tags.artist.as_deref(), Some("Keiichi Okabe, YOKO TARO"));
    }

    #[test]
    fn plain_videos_are_parsed_without_album() {
        let tags = resolve_tags(
            &file("Eminem - Mockingbird (Official Music Video)"),
            Some(&entry_in("Rap", 12)),
        );
        assert_eq!(tags.title, "Mockingbird");
        assert_eq!(tags.artist.as_deref(), Some("Eminem"));
        assert_eq!(tags.album, None);
        assert_eq!(tags.track_no, None);
    }

    #[test]
    fn channel_is_the_last_resort_for_artist() {
        let tags = resolve_tags(&file("Without Me"), None);
        assert_eq!(tags.title, "Without Me");
        assert_eq!(tags.artist.as_deref(), Some("Eminem"));
        assert_eq!(tags.album, None);
    }

    /// Copies a fixture to a fresh temp file and returns its path.
    fn fixture_copy(name: &str, label: &str) -> std::path::PathBuf {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/audio/fixtures")
            .join(name);
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("tagging-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(name);
        std::fs::copy(&source, &path).expect("copy");
        path
    }

    /// Embeds a fake front cover with lofty's generic writer (tests only).
    fn embed_cover(path: &Path) {
        use lofty::file::TaggedFileExt;
        use lofty::picture::{MimeType, Picture, PictureType};
        let mut tagged = lofty::read_from_path(path).expect("read");
        let tag = tagged.primary_tag_mut().expect("tag");
        tag.push_picture(
            Picture::unchecked(b"\x89PNG\r\n\x1a\nfake cover".to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
        tagged
            .save_to_path(path, WriteOptions::default())
            .expect("save");
    }

    fn sample_tags() -> ResolvedTags {
        ResolvedTags {
            title: "Hype Boy".into(),
            artist: Some("NewJeans".into()),
            album: Some("Imports".into()),
            track_no: Some(4),
            year: Some(2022),
            album_artist: Some("Various Artists".into()),
        }
    }

    fn assert_round_trip(name: &str) {
        let path = fixture_copy(name, "roundtrip");
        embed_cover(&path);
        write_tags(&path, &sample_tags()).expect("write");

        let read = crate::library::tags::read_tags(&path, true).expect("read");
        assert_eq!(read.title.as_deref(), Some("Hype Boy"));
        assert_eq!(read.artist.as_deref(), Some("NewJeans"));
        assert_eq!(read.album.as_deref(), Some("Imports"));
        assert_eq!(read.track_no, Some(4));
        assert_eq!(read.year, Some(2022));
        assert_eq!(read.album_artist.as_deref(), Some("Various Artists"));
        assert!(read.picture.is_some(), "cover lost in {name}");
        // Still decodable after rewriting the tags.
        let mut decoder = crate::audio::decoder::TrackDecoder::open(&path).expect("open");
        let mut out = Vec::new();
        assert!(decoder.next_chunk(&mut out).expect("decode").is_some());
    }

    /// Older imports wrote the playlist as album; clearing it must keep the
    /// rest of the tags and the cover.
    fn assert_album_cleared(name: &str) {
        let path = fixture_copy(name, "clear-album");
        embed_cover(&path);
        write_tags(&path, &sample_tags()).expect("write");
        crate::library::tags::clear_album_tags(&path).expect("clear");

        let read = crate::library::tags::read_tags(&path, true).expect("read");
        assert_eq!(read.album, None, "album kept in {name}");
        assert_eq!(read.album_artist, None, "album artist kept in {name}");
        assert_eq!(read.track_no, None, "track number kept in {name}");
        assert_eq!(read.title.as_deref(), Some("Hype Boy"));
        assert_eq!(read.artist.as_deref(), Some("NewJeans"));
        assert!(read.picture.is_some(), "cover lost in {name}");
    }

    #[test]
    fn opus_album_is_cleared_and_cover_kept() {
        assert_album_cleared("tone.opus");
    }

    #[test]
    fn m4a_album_is_cleared_and_cover_kept() {
        assert_album_cleared("tone.m4a");
    }

    #[test]
    fn opus_tags_are_written_and_cover_kept() {
        assert_round_trip("tone.opus");
    }

    #[test]
    fn m4a_tags_are_written_and_cover_kept() {
        assert_round_trip("tone.m4a");
    }

    #[test]
    fn video_descriptions_are_dropped() {
        let path = fixture_copy("tone.m4a", "description");
        write_tags(&path, &sample_tags()).expect("write");
        let file = read_with::<Mp4File>(&path).expect("read");
        let ilst = file.ilst().expect("ilst");
        assert!(ilst.comment().is_none());
    }

    #[test]
    fn lowercase_vorbis_descriptions_are_dropped() {
        let path = fixture_copy("tone.opus", "lowercase");
        let mut comments = read_opus_comments(&path).expect("read");
        comments.insert("comment".into(), "Provided to YouTube by ...".into());
        comments.insert("synopsis".into(), "long text".into());
        comments.insert("purl".into(), "https://www.youtube.com/watch?v=x".into());
        comments
            .save_to_path(&path, WriteOptions::default())
            .expect("save");
        write_tags(&path, &sample_tags()).expect("write");
        let comments = read_opus_comments(&path).expect("read");
        let keys: Vec<String> = comments
            .items()
            .map(|(key, _)| key.to_ascii_uppercase())
            .collect();
        for noise in VORBIS_NOISE_KEYS {
            assert!(!keys.iter().any(|k| k == noise), "{noise} kept: {keys:?}");
        }
        assert!(keys.iter().any(|k| k == "TITLE"));
    }

    #[test]
    fn other_formats_are_refused() {
        let result = write_tags(Path::new("song.mp3"), &sample_tags());
        assert!(result.is_err());
    }
}
