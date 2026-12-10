//! Cover images for the UI: decoded on demand from the thumbnail cache and
//! kept in a small LRU, so memory stays bounded however many albums exist.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use music_core::library::AlbumSummary;
use music_core::library::covers::load_thumbnail;
use slint::{Image, Model, ModelNotify, ModelTracker, Rgb8Pixel, SharedPixelBuffer};

use crate::AlbumCardData;
use crate::format::{UNKNOWN_ALBUM, UNKNOWN_ARTIST, or_unknown};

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

/// Album grid model. Covers are decoded only for rows the UI asks for.
pub struct AlbumModel {
    albums: RefCell<Vec<AlbumSummary>>,
    covers_dir: PathBuf,
    cache: Rc<RefCell<CoverCache>>,
    notify: ModelNotify,
}

impl AlbumModel {
    pub fn new(covers_dir: PathBuf, cache: Rc<RefCell<CoverCache>>) -> Self {
        Self {
            albums: RefCell::new(Vec::new()),
            covers_dir,
            cache,
            notify: ModelNotify::default(),
        }
    }

    pub fn set_albums(&self, albums: Vec<AlbumSummary>) {
        *self.albums.borrow_mut() = albums;
        self.notify.reset();
    }

    pub fn album(&self, index: usize) -> Option<AlbumSummary> {
        self.albums.borrow().get(index).cloned()
    }
}

impl Model for AlbumModel {
    type Data = AlbumCardData;

    fn row_count(&self) -> usize {
        self.albums.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<AlbumCardData> {
        let albums = self.albums.borrow();
        let album = albums.get(row)?;
        let cover = album
            .cover
            .as_deref()
            .and_then(|name| self.cache.borrow_mut().get(&self.covers_dir.join(name)));
        Some(AlbumCardData {
            title: or_unknown(&album.key.album, UNKNOWN_ALBUM).into(),
            artist: or_unknown(&album.key.album_artist, UNKNOWN_ARTIST).into(),
            year: album.year.map(|y| y.to_string()).unwrap_or_default().into(),
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}
