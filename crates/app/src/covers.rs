//! Cover images for the UI: decoded on demand from the thumbnail cache and
//! kept in a small LRU, so memory stays bounded however many albums exist.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use music_core::config::AlbumlessSongs;
use music_core::library::covers::load_thumbnail;
use music_core::library::{AlbumKey, AlbumSummary};
use slint::{Image, Model, ModelNotify, ModelTracker, Rgb8Pixel, SharedPixelBuffer};

use crate::AlbumCardData;
use crate::format::{NO_ALBUM, UNKNOWN_ALBUM, UNKNOWN_ARTIST, or_unknown};
use crate::i18n::tr;

/// Decoded covers kept in memory (~192 KB each at 256 px RGB).
const COVER_CACHE_CAPACITY: usize = 48;

/// Loads a cover thumbnail file as a Slint image (no Slint-side caching).
pub fn load_cover(path: &Path) -> Option<Image> {
    let thumbnail = load_thumbnail(path)?;
    let buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
        &thumbnail.pixels,
        thumbnail.width,
        thumbnail.height,
    );
    Some(Image::from_rgb8(buffer))
}

/// Least-recently-used cache of decoded covers.
#[derive(Default)]
pub struct CoverCache {
    images: HashMap<PathBuf, Option<Image>>,
    order: VecDeque<PathBuf>,
}

impl CoverCache {
    pub fn get(&mut self, path: &Path) -> Option<Image> {
        if let Some(image) = self.images.get(path) {
            let image = image.clone();
            if let Some(position) = self.order.iter().position(|p| p == path) {
                let key = self.order.remove(position);
                self.order.extend(key);
            }
            return image;
        }
        let image = load_cover(path);
        self.images.insert(path.to_path_buf(), image.clone());
        self.order.push_back(path.to_path_buf());
        while self.order.len() > COVER_CACHE_CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.images.remove(&oldest);
            }
        }
        image
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.order.clear();
    }
}

/// One card of a grid: text plus an optional cached cover file.
#[derive(Debug, Clone, PartialEq)]
pub struct CardItem {
    pub title: String,
    pub subtitle: String,
    pub detail: String,
    pub cover: Option<String>,
}

impl CardItem {
    /// Card for an album (title, album artist, year). Songs without an
    /// album are titled as the setting asks.
    pub fn album(album: &AlbumSummary, albumless: AlbumlessSongs) -> Self {
        let named_after_artist = album.key.album.is_empty() && albumless == AlbumlessSongs::Artist;
        Self {
            title: album_title(&album.key, albumless),
            subtitle: if named_after_artist {
                tr(NO_ALBUM).to_owned()
            } else {
                or_unknown(&album.key.album_artist, UNKNOWN_ARTIST).to_owned()
            },
            detail: album.year.map(|y| y.to_string()).unwrap_or_default(),
            cover: album.cover.clone(),
        }
    }
}

/// Name shown for an album: its tag, or for songs without one "Unknown
/// album" or the album artist, as the setting asks.
pub fn album_title(key: &AlbumKey, albumless: AlbumlessSongs) -> String {
    if key.album.is_empty() && albumless == AlbumlessSongs::Artist {
        or_unknown(&key.album_artist, UNKNOWN_ARTIST).to_owned()
    } else {
        or_unknown(&key.album, UNKNOWN_ALBUM).to_owned()
    }
}

/// Card grid model (albums, favorites). Covers are decoded only for rows
/// the UI actually asks for.
pub struct CardModel {
    items: RefCell<Vec<CardItem>>,
    covers_dir: PathBuf,
    cache: Rc<RefCell<CoverCache>>,
    notify: ModelNotify,
}

impl CardModel {
    pub fn new(covers_dir: PathBuf, cache: Rc<RefCell<CoverCache>>) -> Self {
        Self {
            items: RefCell::new(Vec::new()),
            covers_dir,
            cache,
            notify: ModelNotify::default(),
        }
    }

    pub fn set_items(&self, items: Vec<CardItem>) {
        if *self.items.borrow() == items {
            return;
        }
        *self.items.borrow_mut() = items;
        self.notify.reset();
    }
}

impl Model for CardModel {
    type Data = AlbumCardData;

    fn row_count(&self) -> usize {
        self.items.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<AlbumCardData> {
        let items = self.items.borrow();
        let item = items.get(row)?;
        let cover = item
            .cover
            .as_deref()
            .and_then(|name| self.cache.borrow_mut().get(&self.covers_dir.join(name)));
        Some(AlbumCardData {
            title: item.title.as_str().into(),
            artist: item.subtitle.as_str().into(),
            year: item.detail.as_str().into(),
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}
