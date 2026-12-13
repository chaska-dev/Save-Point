//! Development tool: generates a synthetic tagged music library for
//! performance testing (tiny WAV files with ID3 tags and some covers).
//!
//! Usage: cargo run --release -p music-core --example gen_library -- <dir> [count]

use std::io::Cursor;
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, Tag, TagExt, TagType};

const TRACKS_PER_ALBUM: usize = 10;
const ALBUMS_PER_ARTIST: usize = 5;
const SAMPLE_RATE: u32 = 8_000;
const SAMPLES: u32 = 800;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: gen_library <dir> [count]");
        std::process::exit(2);
    };
    let count: usize = args.next().and_then(|c| c.parse().ok()).unwrap_or(10_000);
    let wav = silent_wav();

    for i in 0..count {
        let album_index = i / TRACKS_PER_ALBUM;
        let artist_index = album_index / ALBUMS_PER_ARTIST;
        let artist = format!("Artist {artist_index:04}");
        let album = format!("Album {album_index:05} – Edición {}", album_index % 7);
        let track_no = (i % TRACKS_PER_ALBUM + 1) as u32;
        let folder = dir.join(&artist).join(&album);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            eprintln!("cannot create {}: {e}", folder.display());
            std::process::exit(1);
        }
        let path = folder.join(format!("{track_no:02} Canción número {i}.wav"));
        if let Err(e) = write_track(&path, &wav, &artist, &album, track_no, i, album_index) {
            eprintln!("cannot write {}: {e}", path.display());
            std::process::exit(1);
        }
        if (i + 1) % 1000 == 0 {
            println!("{} tracks", i + 1);
        }
    }
    println!("done: {count} tracks in {}", dir.display());
}

fn write_track(
    path: &Path,
    wav: &[u8],
    artist: &str,
    album: &str,
    track_no: u32,
    index: usize,
    album_index: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write(path, wav)?;
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_title(format!("Canción número {index}"));
    tag.set_artist(artist.to_owned());
    tag.set_album(album.to_owned());
    tag.set_track(track_no);
    tag.set_genre(["Rock", "Jazz", "Electrónica", "Pop"][index % 4].to_owned());
    // Every other album has an embedded cover.
    if album_index.is_multiple_of(2) && track_no == 1 {
        tag.push_picture(
            Picture::unchecked(cover_png(album_index))
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default())?;
    Ok(())
}

fn silent_wav() -> Vec<u8> {
    let data_len = SAMPLES * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.resize(bytes.len() + data_len as usize, 0);
    bytes
}

fn cover_png(seed: usize) -> Vec<u8> {
    let (r, g, b) = ((seed * 37) % 256, (seed * 91) % 256, (seed * 53) % 256);
    let image = image::RgbImage::from_fn(300, 300, |x, y| {
        image::Rgb([
            ((r + x as usize) % 256) as u8,
            ((g + y as usize) % 256) as u8,
            b as u8,
        ])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("in-memory PNG encoding cannot fail");
    bytes
}
