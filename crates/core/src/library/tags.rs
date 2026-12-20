//! Tag reading with lofty, tolerant of missing, empty or odd values, and
//! the few edits the app makes (renaming a song or an album).

use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};

use super::LibraryError;

/// Normalized metadata of one file. Missing values are `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_ms: Option<u64>,
    /// Encoded embedded cover (front cover preferred).
    pub picture: Option<Vec<u8>>,
}

/// Reads tags and audio properties. `with_picture` also loads cover art.
pub fn read_tags(path: &Path, with_picture: bool) -> Result<TrackTags, LibraryError> {
    let tagged = Probe::open(path)
        .map_err(|e| LibraryError::Tags(e.to_string()))?
        .options(ParseOptions::new().read_cover_art(with_picture))
        .read()
        .map_err(|e| LibraryError::Tags(e.to_string()))?;

    let duration = tagged.properties().duration();
    let mut tags = TrackTags {
        duration_ms: (!duration.is_zero()).then_some(duration.as_millis() as u64),
        ..TrackTags::default()
    };

    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        fill_from_tag(&mut tags, tag);
    }
    // Some files spread data over several tags (e.g. ID3v1 + ID3v2).
    for tag in tagged.tags() {
        fill_from_tag(&mut tags, tag);
    }
    if with_picture {
        tags.picture = tagged.tags().iter().find_map(pick_picture);
    }
    Ok(tags)
}

/// A text tag the user can change from the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextField {
    Title,
    Album,
    Artist,
    AlbumArtist,
}

/// Writes `value` into `field` of the file's main tag, creating that tag
/// when the file has none. Other tags of the file (an old ID3v1, say) are
/// left alone: [`read_tags`] prefers the main one.
pub fn write_text_tag(path: &Path, field: TextField, value: &str) -> Result<(), LibraryError> {
    fn error(e: impl std::fmt::Display) -> LibraryError {
        LibraryError::TagWrite(e.to_string())
    }
    let mut tagged = Probe::open(path)
        .map_err(error)?
        .options(ParseOptions::new().read_cover_art(true))
        .read()
        .map_err(error)?;
    if tagged.primary_tag().is_none() {
        let kind = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(kind));
    }
    let Some(tag) = tagged.primary_tag_mut() else {
        return Err(LibraryError::TagWrite("this file cannot hold tags".into()));
    };
    match field {
        TextField::Title => tag.set_title(value.to_owned()),
        TextField::Album => tag.set_album(value.to_owned()),
        TextField::Artist => tag.set_artist(value.to_owned()),
        TextField::AlbumArtist => {
            tag.insert_text(ItemKey::AlbumArtist, value.to_owned());
        }
    }
    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(error)
}

/// Removes the album, album artist and track number from every tag of the
/// file. Used once on songs imported with their playlist's name as album.
pub fn clear_album_tags(path: &Path) -> Result<(), LibraryError> {
    fn error(e: impl std::fmt::Display) -> LibraryError {
        LibraryError::TagWrite(e.to_string())
    }
    let mut tagged = Probe::open(path)
        .map_err(error)?
        .options(ParseOptions::new().read_cover_art(true))
        .read()
        .map_err(error)?;
    let kinds: Vec<_> = tagged.tags().iter().map(Tag::tag_type).collect();
    for kind in kinds {
        if let Some(tag) = tagged.tag_mut(kind) {
            tag.remove_album();
            tag.remove_key(ItemKey::AlbumArtist);
            tag.remove_track();
            tag.remove_track_total();
        }
    }
    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(error)
}

/// Fills fields that are still empty from `tag`.
fn fill_from_tag(tags: &mut TrackTags, tag: &Tag) {
    fill(&mut tags.title, tag.title().as_deref());
    fill(&mut tags.artist, tag.artist().as_deref());
    fill(&mut tags.album, tag.album().as_deref());
    fill(&mut tags.album_artist, tag.get_string(ItemKey::AlbumArtist));
    fill(&mut tags.genre, tag.genre().as_deref());
    if tags.track_no.is_none() {
        tags.track_no = tag.track().filter(|n| *n > 0);
    }
    if tags.disc_no.is_none() {
        tags.disc_no = tag.disk().filter(|n| *n > 0);
    }
    if tags.year.is_none() {
        tags.year = tag
            .date()
            .map(|date| i32::from(date.year))
            .filter(|year| *year > 0);
    }
}

fn fill(slot: &mut Option<String>, value: Option<&str>) {
    if slot.is_none() {
        *slot = value.and_then(clean_text);
    }
}

/// Trims, drops control characters and turns blank strings into `None`.
pub fn clean_text(value: &str) -> Option<String> {
    let cleaned: String = value.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn pick_picture(tag: &Tag) -> Option<Vec<u8>> {
    let pictures = tag.pictures();
    pictures
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.first())
        .map(|p| p.data().to_vec())
        .filter(|data| !data.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_handles_blank_and_control_chars() {
        assert_eq!(clean_text("  Hello \u{0} "), Some("Hello".into()));
        assert_eq!(clean_text("   "), None);
        assert_eq!(clean_text("\u{1}\u{2}"), None);
        assert_eq!(clean_text("Canción"), Some("Canción".into()));
    }

    #[test]
    fn untagged_wav_reads_duration_only() {
        let path = crate::audio::decoder::tests::write_test_wav("tags.wav", 44_100, 2, 1.0);
        let tags = read_tags(&path, true).expect("read");
        assert_eq!(tags.title, None);
        let duration = tags.duration_ms.expect("duration");
        assert!((990..=1010).contains(&duration), "duration {duration}");
    }

    #[test]
    fn opus_vorbis_comments_are_read() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio/fixtures/tone.opus");
        let tags = read_tags(&path, false).expect("read");
        assert_eq!(tags.title.as_deref(), Some("Tone"));
        assert_eq!(tags.artist.as_deref(), Some("Fixture"));
        assert_eq!(tags.album.as_deref(), Some("Tests"));
        let duration = tags.duration_ms.expect("duration");
        assert!((970..=1030).contains(&duration), "duration {duration}");
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join("music-core-tests");
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(format!("garbage-tags-{}.flac", std::process::id()));
        std::fs::write(&path, b"fLaC this is not really flac").expect("write");
        let result = std::panic::catch_unwind(|| read_tags(&path, true));
        assert!(matches!(result, Ok(Err(_))));
    }
}
