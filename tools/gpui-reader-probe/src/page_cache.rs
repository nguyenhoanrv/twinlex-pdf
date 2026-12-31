//! Page pictures of both panes, limited by the memory they take.

use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::RenderImage;
use moka::policy::EvictionPolicy;
use moka::sync::Cache;

use crate::Side;

pub const LIMIT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// Pixels per PDF point it was asked for. At another scale it is stretched until a new one is there.
    pub scale: f32,
}

impl Picture {
    fn bytes(&self) -> usize {
        self.image.as_bytes(0).map_or(0, <[u8]>::len)
    }
}

/// One picture per page: a new scale replaces the old picture.
#[derive(Clone)]
pub struct PageCache {
    pictures: Cache<(Side, usize), Picture>,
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

    pub fn get(&self, side: Side, page: usize) -> Option<Picture> {
        self.pictures.get(&(side, page))
    }

    pub fn insert(&self, side: Side, page: usize, picture: Picture) {
        self.pictures.insert((side, page), picture);
        // Evict now, not at some later call: the limit holds as soon as this returns.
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
