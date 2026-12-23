use crate::state::RenderKey;
use eframe::egui;
use pdf_core::PageInfo;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 128;
pub const MAX_VISIBLE: usize = 16;
/// Pages shown at once while pages are arranged.
pub const MAX_GRID: usize = 96;
pub const MAX_SIDE: u32 = 512;
const LOGICAL_SIDE: f32 = 128.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub tab: u64,
    pub revision: u64,
    pub page: usize,
    pub device_ratio_bits: u32,
    pub scale_bits: u32,
    pub pixel_size: [u32; 2],
}

impl ThumbnailKey {
    pub fn new(
        tab: u64,
        revision: u64,
        page: usize,
        info: &PageInfo,
        ratio: f32,
    ) -> Result<Self, &'static str> {
        if !ratio.is_finite() || ratio <= 0.0 {
            return Err("Invalid thumbnail display scale.");
        }
        let geometry = crate::raster::plan(info, 1.0, 1.0)?;
        let zoom = LOGICAL_SIDE / geometry.logical_size[0].max(geometry.logical_size[1]);
        let plan =
            crate::raster::plan(info, zoom, ratio.min((MAX_SIDE - 1) as f32 / LOGICAL_SIDE))?;
        if plan.pixel_size.iter().any(|side| *side > MAX_SIDE) {
            return Err("Thumbnail exceeds its pixel limit.");
        }
        Ok(Self {
            tab,
            revision,
            page,
            device_ratio_bits: ratio.to_bits(),
            scale_bits: plan.scale.to_bits(),
            pixel_size: plan.pixel_size,
        })
    }

    pub fn render_key(self) -> RenderKey {
        RenderKey {
            tab: self.tab,
            revision: self.revision,
            page: self.page,
            scale_bits: self.scale_bits,
            zoom_bits: 0,
            device_ratio_bits: self.device_ratio_bits,
            pixel_size: self.pixel_size,
        }
    }

    pub fn display_size(self) -> egui::Vec2 {
        let size = egui::vec2(self.pixel_size[0] as f32, self.pixel_size[1] as f32);
        size * (LOGICAL_SIDE / size.x.max(size.y))
    }
}

pub struct Entry {
    pub texture: Option<egui::TextureHandle>,
    pub error: Option<String>,
    pub backdrop: Option<crate::backdrop::Backdrop>,
    bytes: usize,
}

/// Textures by request, dropping the least recently drawn beyond either limit.
pub struct Cache<K> {
    entries: HashMap<K, Entry>,
    lru: VecDeque<K>,
    bytes: usize,
    max_bytes: usize,
    max_entries: usize,
}

impl Default for Cache<ThumbnailKey> {
    fn default() -> Self {
        Self::new(MAX_BYTES, MAX_ENTRIES)
    }
}

impl<K: Copy + Eq + Hash> Cache<K> {
    pub fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            lru: VecDeque::new(),
            bytes: 0,
            max_bytes,
            max_entries,
        }
    }

    /// Look without marking the entry as recently drawn.
    pub fn peek(&self, key: K) -> Option<&Entry> {
        self.entries.get(&key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &Entry)> {
        self.entries.iter()
    }

    pub fn contains(&self, key: K) -> bool {
        self.entries.contains_key(&key)
    }

    pub fn get(&mut self, key: K) -> Option<&Entry> {
        if self.entries.contains_key(&key) {
            self.lru.retain(|old| *old != key);
            self.lru.push_back(key);
        }
        self.entries.get(&key)
    }

    pub fn insert(&mut self, key: K, texture: Option<egui::TextureHandle>, error: Option<String>) {
        let bytes = texture.as_ref().map_or(0, |texture| {
            let size = texture.size();
            size[0] * size[1] * 4
        });
        if bytes > self.max_bytes {
            return;
        }
        self.remove(key);
        while self.bytes + bytes > self.max_bytes || self.entries.len() >= self.max_entries {
            let Some(old) = self.lru.front().copied() else {
                break;
            };
            self.remove(old);
        }
        self.bytes += bytes;
        self.entries.insert(
            key,
            Entry {
                texture,
                error,
                backdrop: None,
                bytes,
            },
        );
        self.lru.push_back(key);
    }

    /// Show a picture under another key too, so moved pages need no new drawing.
    pub fn share(&mut self, from: K, to: K) {
        let texture = self
            .entries
            .get(&from)
            .and_then(|entry| entry.texture.clone());
        if texture.is_some() {
            self.insert(to, texture, None);
        }
    }

    /// Keep the colors behind the words of a picture for as long as the picture.
    pub fn set_backdrop(&mut self, key: K, backdrop: crate::backdrop::Backdrop) {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.backdrop = Some(backdrop);
        }
    }

    fn remove(&mut self, key: K) {
        if let Some(entry) = self.entries.remove(&key) {
            self.bytes -= entry.bytes;
        }
        self.lru.retain(|old| *old != key);
    }

    pub fn retain(&mut self, mut valid: impl FnMut(K) -> bool) {
        let stale: Vec<_> = self
            .entries
            .keys()
            .copied()
            .filter(|key| !valid(*key))
            .collect();
        for key in stale {
            self.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(page: usize) -> ThumbnailKey {
        ThumbnailKey::new(
            1,
            0,
            page,
            &PageInfo {
                number: page as u32 + 1,
                media_box: [0.0, 0.0, 100.0, 80.0],
                crop_box: [0.0, 0.0, 100.0, 80.0],
                rotation: 0,
            },
            2.0,
        )
        .expect("key")
    }

    #[test]
    fn thumbnails_are_dpi_aware_finite_and_physically_bounded() {
        let base = key(0);
        assert_eq!(base.pixel_size, [256, 205]);
        assert_eq!(base.display_size().x, LOGICAL_SIDE);
        let info = PageInfo {
            number: 1,
            media_box: [0.0, 0.0, 10000.0, 20000.0],
            crop_box: [0.0, 0.0, 10000.0, 20000.0],
            rotation: 90,
        };
        let capped = ThumbnailKey::new(1, 0, 0, &info, f32::MAX).expect("bounded");
        assert!(capped.pixel_size.iter().all(|side| *side <= MAX_SIDE));
        assert!(ThumbnailKey::new(1, 0, 0, &info, f32::NAN).is_err());
        assert!(ThumbnailKey::new(1, 0, 0, &info, 0.0).is_err());
        assert_ne!(
            base,
            ThumbnailKey::new(1, 0, 0, &info, 1.0).expect("ordinary")
        );
    }

    #[test]
    fn lru_bounds_real_pixel_bytes_and_error_entries() {
        let context = egui::Context::default();
        let mut cache = Cache::<ThumbnailKey>::default();
        for page in 0..33 {
            let texture = context.load_texture(
                format!("thumb-{page}"),
                egui::ColorImage::filled([512, 512], egui::Color32::WHITE),
                Default::default(),
            );
            cache.insert(key(page), Some(texture), None);
        }
        assert_eq!(cache.bytes, MAX_BYTES);
        assert_eq!(cache.entries.len(), 32);
        assert!(!cache.contains(key(0)));
        cache.get(key(1));
        let texture = context.load_texture(
            "next",
            egui::ColorImage::filled([512, 512], egui::Color32::WHITE),
            Default::default(),
        );
        cache.insert(key(33), Some(texture), None);
        assert!(cache.contains(key(1)));
        assert!(!cache.contains(key(2)));
        for page in 34..200 {
            cache.insert(key(page), None, Some("Unavailable".into()));
        }
        assert_eq!(cache.entries.len(), MAX_ENTRIES);
        cache.retain(|key| key.tab != 1);
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.is_empty());
    }
}
