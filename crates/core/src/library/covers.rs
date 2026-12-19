//! Album cover thumbnails cached on disk.
//!
//! Covers are stored once per distinct image as small square JPEGs, so the
//! UI never decodes full-size embedded artwork and memory stays flat no
//! matter how large the library is. Tracks of an album that embed the same
//! picture share one file; tracks with their own picture keep it.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, Limits};

use super::LibraryError;

/// Edge length of cached thumbnails, in pixels.
pub const THUMBNAIL_SIZE: u32 = 256;

/// JPEG quality of cached thumbnails.
const THUMBNAIL_QUALITY: u8 = 85;

/// Largest decoded allocation accepted for a source cover (guards against
/// absurdly large or malicious embedded images).
const MAX_DECODE_BYTES: u64 = 96 * 1024 * 1024;

/// File names recognized as folder artwork (case-insensitive, by stem).
const FOLDER_IMAGE_STEMS: &[&str] = &["cover", "folder", "front", "album", "albumart"];
const FOLDER_IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];

/// Stable cache file name for an album (FNV-1a over the lowercase key).
/// Used for artwork that belongs to the album as a whole (a folder image).
pub fn cover_file_name(album_artist: &str, album: &str) -> String {
    let key = format!(
        "{}\u{1f}{}",
        album_artist.to_lowercase(),
        album.to_lowercase()
    );
    format!("{:016x}.jpg", fnv1a(key.as_bytes()))
}

/// Stable cache file name for an embedded picture (FNV-1a over its bytes):
/// the same image always maps to the same file, different images never
/// share one.
pub fn picture_cover_name(data: &[u8]) -> String {
    format!("img-{:016x}.jpg", fnv1a(data))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

/// Decodes `data`, crops it square, scales it and writes a JPEG to `dest`
/// (atomically, via a temporary file).
pub fn write_thumbnail(data: &[u8], dest: &Path) -> Result<(), LibraryError> {
    let thumbnail = decode_limited(data)?
        .resize_to_fill(THUMBNAIL_SIZE, THUMBNAIL_SIZE, FilterType::Triangle)
        .to_rgb8();

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| LibraryError::Io(e.to_string()))?;
    }
    let mut encoded = Vec::new();
    JpegEncoder::new_with_quality(&mut encoded, THUMBNAIL_QUALITY)
        .encode_image(&thumbnail)
        .map_err(|e| LibraryError::Cover(e.to_string()))?;
    let temp = dest.with_extension("jpg.tmp");
    std::fs::write(&temp, encoded).map_err(|e| LibraryError::Io(e.to_string()))?;
    std::fs::rename(&temp, dest).map_err(|e| LibraryError::Io(e.to_string()))
}

/// Decodes an encoded image, refusing absurdly large ones.
fn decode_limited(data: &[u8]) -> Result<DynamicImage, LibraryError> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| LibraryError::Cover(e.to_string()))?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| LibraryError::Cover(e.to_string()))
}

/// Full-quality artwork of a song, cropped square and scaled to at most
/// `edge` pixels (never enlarged): the embedded cover, else the artwork of
/// its folder. Decoded on demand for the expanded now-playing view only, so
/// it costs memory just while that view is open. `None` when the song has
/// no artwork or it cannot be read.
pub fn load_large_cover(track: &Path, edge: u32) -> Option<Thumbnail> {
    let data = super::tags::read_tags(track, true)
        .ok()
        .and_then(|tags| tags.picture)
        .or_else(|| {
            let image = find_folder_image(track.parent()?)?;
            std::fs::read(image).ok()
        })?;
    let image = decode_limited(&data).ok()?;
    let side = edge.min(image.width()).min(image.height()).max(1);
    let image = image
        .resize_to_fill(side, side, FilterType::Triangle)
        .to_rgb8();
    Some(Thumbnail {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

/// Looks for artwork such as `cover.jpg` or `folder.png` in `dir`.
pub fn find_folder_image(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries.flatten().map(|entry| entry.path()).find(|path| {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        FOLDER_IMAGE_STEMS
            .iter()
            .any(|s| s.eq_ignore_ascii_case(stem))
            && FOLDER_IMAGE_EXTENSIONS
                .iter()
                .any(|e| e.eq_ignore_ascii_case(ext))
            && path.is_file()
    })
}

/// Decoded RGB thumbnail ready for the UI.
#[derive(Debug, Clone)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB8 pixels.
    pub pixels: Vec<u8>,
}

/// Loads a cached thumbnail. Returns `None` if missing or unreadable.
pub fn load_thumbnail(path: &Path) -> Option<Thumbnail> {
    let image = ImageReader::open(path).ok()?.decode().ok()?.to_rgb8();
    Some(Thumbnail {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("covers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode");
        bytes
    }

    #[test]
    fn cover_name_is_stable_and_case_insensitive() {
        assert_eq!(
            cover_file_name("Artist", "Album"),
            cover_file_name("ARTIST", "album")
        );
        assert_ne!(cover_file_name("A", "B"), cover_file_name("B", "A"));
        assert!(cover_file_name("x", "y").ends_with(".jpg"));
    }

    #[test]
    fn picture_names_follow_the_image_bytes() {
        assert_eq!(picture_cover_name(b"abc"), picture_cover_name(b"abc"));
        assert_ne!(picture_cover_name(b"abc"), picture_cover_name(b"abd"));
        assert_ne!(picture_cover_name(b"abc"), cover_file_name("abc", ""));
        assert!(picture_cover_name(b"x").ends_with(".jpg"));
    }

    #[test]
    fn thumbnail_is_square_and_loadable() {
        let dir = temp_dir("thumb");
        let dest = dir.join("t.jpg");
        write_thumbnail(&png_bytes(640, 400), &dest).expect("write");
        let thumb = load_thumbnail(&dest).expect("load");
        assert_eq!(
            (thumb.width, thumb.height),
            (THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        );
        assert_eq!(
            thumb.pixels.len(),
            (THUMBNAIL_SIZE * THUMBNAIL_SIZE * 3) as usize
        );
    }

    #[test]
    fn garbage_cover_is_an_error() {
        let dir = temp_dir("garbage");
        assert!(write_thumbnail(b"not an image", &dir.join("x.jpg")).is_err());
        assert!(load_thumbnail(&dir.join("missing.jpg")).is_none());
    }

    #[test]
    fn large_cover_comes_from_the_folder_and_is_never_enlarged() {
        let dir = temp_dir("large");
        let song = dir.join("song.mp3");
        std::fs::write(&song, b"not really audio").expect("write song");
        assert!(load_large_cover(&song, 640).is_none());

        std::fs::write(dir.join("cover.png"), png_bytes(1000, 800)).expect("write");
        let cover = load_large_cover(&song, 640).expect("cover");
        assert_eq!((cover.width, cover.height), (640, 640));
        assert_eq!(cover.pixels.len(), 640 * 640 * 3);

        std::fs::write(dir.join("cover.png"), png_bytes(300, 200)).expect("write");
        let cover = load_large_cover(&song, 640).expect("cover");
        assert_eq!((cover.width, cover.height), (200, 200));
    }

    #[test]
    fn finds_folder_artwork() {
        let dir = temp_dir("folder");
        assert!(find_folder_image(&dir).is_none());
        std::fs::write(dir.join("Folder.JPG"), png_bytes(4, 4)).expect("write");
        assert!(find_folder_image(&dir).is_some());
    }
}
