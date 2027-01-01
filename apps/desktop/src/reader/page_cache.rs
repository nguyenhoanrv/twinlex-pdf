//! Page pictures of both panes, limited by the memory they take.

use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::RenderImage;
use moka::policy::EvictionPolicy;
use moka::sync::Cache;

use super::Side;

/// The graphics card holds as much again. Enough for everything in view on a 5K screen: both panes in tiles take 166 MB there.
pub const LIMIT_BYTES: u64 = 176 * 1024 * 1024;

/// A square of a page too large to draw in one picture: the scale it is cut at, its column and its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    scale: u32,
    pub column: u32,
    pub row: u32,
}

impl Tile {
    pub fn new(scale: f32, column: u32, row: u32) -> Self {
        Self { scale: scale.to_bits(), column, row }
    }

    /// Pixels per PDF point.
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale)
    }
}

/// A page, or a tile of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spot {
    pub side: Side,
    pub page: usize,
    pub tile: Option<Tile>,
}

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// Pixels per PDF point it was asked for. At another scale it is stretched until a new one is there.
    pub scale: f32,
    /// The file it shows: after a rebuild the pictures of the old one stay until there are new ones.
    pub version: u32,
}

impl Picture {
    fn bytes(&self) -> usize {
        self.image.as_bytes(0).map_or(0, <[u8]>::len)
    }
}

/// One picture for each page and tile: a new one replaces the old one.
#[derive(Clone)]
pub struct PageCache {
    pictures: Cache<Spot, Picture>,
    dropped: Arc<Mutex<Vec<Arc<RenderImage>>>>,
}

impl PageCache {
    pub fn new(limit_bytes: u64) -> Self {
        let dropped = Arc::new(Mutex::new(Vec::new()));
        let sink = dropped.clone();
        let pictures = Cache::builder()
            .max_capacity(limit_bytes)
            // Least recently drawn goes first. The default policy may refuse a new page in favour of one drawn more often.
            .eviction_policy(EvictionPolicy::lru())
            .weigher(|_, picture: &Picture| u32::try_from(picture.bytes()).unwrap_or(u32::MAX))
            .eviction_listener(move |_, picture: Picture, _| {
                sink.lock().unwrap_or_else(PoisonError::into_inner).push(picture.image);
            })
            .build();
        Self { pictures, dropped }
    }

    pub fn get(&self, spot: Spot) -> Option<Picture> {
        self.pictures.get(&spot)
    }

    pub fn page(&self, side: Side, page: usize) -> Option<Picture> {
        self.get(Spot { side, page, tile: None })
    }

    pub fn insert(&self, spot: Spot, picture: Picture) {
        self.pictures.insert(spot, picture);
        // Evict now, not at some later call: the limit holds as soon as this returns.
        self.pictures.run_pending_tasks();
    }

    /// Drops everything, for `take_dropped` to hand over.
    pub fn clear(&self) {
        self.pictures.invalidate_all();
        self.pictures.run_pending_tasks();
    }

    /// Pictures that left the cache since the last call. The window still holds their textures: give each to `Window::drop_image`.
    pub fn take_dropped(&self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut *self.dropped.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn bytes(&self) -> u64 {
        self.pictures.run_pending_tasks();
        self.pictures.weighted_size()
    }

    pub fn len(&self) -> u64 {
        self.pictures.run_pending_tasks();
        self.pictures.entry_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
