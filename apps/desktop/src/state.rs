use crate::search::{PageText, SearchState};
use eframe::egui;
use pdf_core::DocumentInfo;
use pdf_render::PageLayout;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetadataReadKey {
    pub tab: u64,
    pub revision: u64,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormsReadKey {
    pub tab: u64,
    pub revision: u64,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextKey {
    pub tab: u64,
    pub revision: u64,
    pub page: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RenderKey {
    pub tab: u64,
    pub revision: u64,
    pub page: usize,
    pub scale_bits: u32,
    pub zoom_bits: u32,
    pub device_ratio_bits: u32,
    pub pixel_size: [u32; 2],
}

pub struct DocumentStatus {
    pub info: DocumentInfo,
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// How zoom follows the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    #[default]
    Fixed,
    Width,
    Page,
}

/// A place in the document to show at a chosen spot of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub page: usize,
    /// Position inside the page, from zero to one on each axis.
    pub fraction: egui::Vec2,
    /// Distance from the viewport's top-left corner.
    pub at: egui::Vec2,
}

pub const MIN_SCALE: f32 = 0.25;
pub const MAX_SCALE: f32 = 4.0;
/// Space left above a page reached by navigation.
pub const PAGE_TOP: f32 = 12.0;
/// Page text positions kept for this many recently viewed pages.
const MAX_LAYOUTS: usize = 64;

pub struct Tab {
    pub id: u64,
    pub path: PathBuf,
    pub status: DocumentStatus,
    pub page: usize,
    pub scale: f32,
    pub device_ratio: f32,
    pub fit: Fit,
    /// Where the next frame should scroll, set by navigation.
    pub anchor: Option<Anchor>,
    /// Viewport point that stays still while zooming; the center when absent.
    pub zoom_focus: Option<egui::Vec2>,
    /// Set by each zoom step, so sharp previews wait for the gesture to end.
    pub zoomed: bool,
    /// Viewport heights to scroll on the next frame.
    pub scroll: f32,
    pub error: Option<String>,
    pub text: Option<PageText>,
    pub text_error: Option<String>,
    layouts: BTreeMap<usize, Result<PageLayout, String>>,
    blocks: BTreeMap<usize, Result<pdf_core::PageText, String>>,
    /// Revision it was read from; an older one stays until the new one arrives.
    guide: Option<(u64, Result<pdf_core::Guide, String>)>,
    pub search: SearchState,
}

impl Tab {
    pub fn new(id: u64, path: PathBuf, status: DocumentStatus) -> Self {
        Self {
            id,
            path,
            status,
            page: 0,
            scale: 1.0,
            device_ratio: 1.0,
            fit: Fit::Fixed,
            anchor: None,
            zoom_focus: None,
            zoomed: false,
            scroll: 0.0,
            error: None,
            text: None,
            text_error: None,
            layouts: BTreeMap::new(),
            blocks: BTreeMap::new(),
            guide: None,
            search: SearchState::default(),
        }
    }

    pub fn title(&self) -> String {
        self.path.file_name().map_or_else(
            || "PDF".to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    pub fn page_plan(&self, page: usize) -> Result<crate::raster::RasterPlan, &'static str> {
        let page = self
            .status
            .info
            .pages
            .get(page)
            .ok_or("Current page is outside the document.")?;
        crate::raster::plan(page, self.scale, self.device_ratio)
    }

    #[cfg(test)]
    pub fn raster_plan(&self) -> Result<crate::raster::RasterPlan, &'static str> {
        self.page_plan(self.page)
    }

    pub fn page_key(&self, page: usize) -> Result<RenderKey, &'static str> {
        let plan = self.page_plan(page)?;
        Ok(RenderKey {
            tab: self.id,
            revision: self.status.revision,
            page,
            scale_bits: plan.scale.to_bits(),
            zoom_bits: self.scale.to_bits(),
            device_ratio_bits: self.device_ratio.to_bits(),
            pixel_size: plan.pixel_size,
        })
    }

    #[cfg(test)]
    pub fn key(&self) -> Result<RenderKey, &'static str> {
        self.page_key(self.page)
    }

    pub fn layout(&self, page: usize) -> Option<&Result<PageLayout, String>> {
        self.layouts.get(&page)
    }

    pub fn set_layout(&mut self, page: usize, layout: Result<PageLayout, String>) {
        keep_near(&mut self.layouts, page, layout);
    }

    /// Editable text of a page, once it was read.
    pub fn blocks(&self, page: usize) -> Option<&Result<pdf_core::PageText, String>> {
        self.blocks.get(&page)
    }

    pub fn set_blocks(&mut self, page: usize, text: Result<pdf_core::PageText, String>) {
        keep_near(&mut self.blocks, page, text);
    }

    /// Bookmarks, links and comments, perhaps of the revision before.
    pub fn guide(&self) -> Option<&Result<pdf_core::Guide, String>> {
        self.guide.as_ref().map(|(_, guide)| guide)
    }

    /// The same, but only when it belongs to the document as it is now.
    pub fn current_guide(&self) -> Option<&Result<pdf_core::Guide, String>> {
        self.guide
            .as_ref()
            .filter(|(revision, _)| *revision == self.status.revision)
            .map(|(_, guide)| guide)
    }

    pub fn set_guide(&mut self, revision: u64, guide: Result<pdf_core::Guide, String>) {
        self.guide = Some((revision, guide));
    }

    pub fn accepts(&self, key: RenderKey) -> bool {
        self.page_key(key.page).is_ok_and(|current| current == key)
    }

    pub fn text_key(&self) -> TextKey {
        TextKey {
            tab: self.id,
            revision: self.status.revision,
            page: self.page,
        }
    }

    pub fn editable(&self) -> bool {
        !self.status.info.encrypted && self.status.info.signature_fields == 0
    }

    pub fn update(&mut self, status: DocumentStatus) {
        if self.status.revision != status.revision {
            self.layouts.clear();
            self.blocks.clear();
            self.text = None;
            self.text_error = None;
            self.search.invalidate_document();
            self.page = self.page.min(status.info.page_count.saturating_sub(1));
        }
        self.status = status;
    }

    /// Go to a page and scroll its top into view.
    pub fn set_page(&mut self, page: usize) {
        if page < self.status.info.page_count {
            self.note_page(page);
            self.anchor = Some(Anchor {
                page,
                fraction: egui::Vec2::ZERO,
                at: egui::vec2(f32::NAN, PAGE_TOP),
            });
        }
    }

    /// Record the page being read without moving the view.
    pub fn note_page(&mut self, page: usize) {
        if page < self.status.info.page_count && page != self.page {
            self.page = page;
            self.text = None;
            self.text_error = None;
        }
    }

    /// Choose a zoom; it stays until a fit mode is chosen again.
    pub fn set_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.fit = Fit::Fixed;
            self.apply_scale(scale);
        }
    }

    pub fn apply_scale(&mut self, scale: f32) {
        if !scale.is_finite() {
            return;
        }
        let scale = scale.clamp(MIN_SCALE, MAX_SCALE);
        if self.scale != scale {
            self.scale = scale;
            self.zoomed = true;
            self.error = None;
        }
    }

    pub fn set_device_ratio(&mut self, ratio: f32) {
        if ratio.to_bits() != self.device_ratio.to_bits() {
            self.device_ratio = ratio;
            self.error = None;
        }
    }
}

/// Store what was read about a page, dropping the pages farthest from it.
fn keep_near<T>(pages: &mut BTreeMap<usize, T>, page: usize, value: T) {
    while pages.len() >= MAX_LAYOUTS {
        let Some(far) = pages.keys().copied().max_by_key(|old| old.abs_diff(page)) else {
            break;
        };
        pages.remove(&far);
    }
    pages.insert(page, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Tab {
        Tab::new(
            1,
            PathBuf::from("original.pdf"),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 3,
                    object_count: 5,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: (1..=3)
                        .map(|number| pdf_core::PageInfo {
                            number,
                            media_box: [0.0, 0.0, 100.0, 80.0],
                            crop_box: [0.0, 0.0, 100.0, 80.0],
                            rotation: 0,
                        })
                        .collect(),
                },
                revision: 0,
                dirty: false,
                can_undo: false,
                can_redo: false,
            },
        )
    }

    #[test]
    fn edits_clear_search_results_but_keep_query_preferences_and_generation() {
        let mut tab = tab();
        tab.search.draft = "Café".into();
        tab.search.match_case = true;
        tab.search.start(tab.id, 0);
        let old = tab.search.key.expect("search key");
        tab.search.next_page = 3;
        tab.search.limited = true;
        tab.search.text_was_truncated = true;
        tab.search.error = Some("Old extraction error".into());
        tab.search.hits.push(crate::search::SearchHit {
            page: 0,
            excerpt: "Old result".into(),
        });
        let status = DocumentStatus {
            info: tab.status.info.clone(),
            revision: 1,
            dirty: true,
            can_undo: true,
            can_redo: false,
        };
        tab.update(status);
        assert_eq!(tab.search.draft, "Café");
        assert!(tab.search.match_case);
        assert_eq!(tab.search.next_page, 0);
        assert!(tab.search.hits.is_empty());
        assert!(!tab.search.running && !tab.search.limited && !tab.search.text_was_truncated);
        assert!(tab.search.error.is_none() && tab.search.key.is_none());
        // Undo can return to revision zero; the next search must still have a new generation.
        tab.status.revision = 0;
        tab.search.start(tab.id, 0);
        assert!(tab.search.key.expect("new key").generation > old.generation);
        assert!(!tab.search.accept(old, 0, None, false, 3));
        assert_eq!(tab.search.next_page, 0);
    }

    #[test]
    fn stale_render_results_cannot_replace_new_page_zoom_revision_or_tab() {
        let mut tab = tab();
        let key = tab.key().expect("render key");
        assert!(tab.accepts(key));
        let beyond = RenderKey { page: 9, ..key };
        assert!(!tab.accepts(beyond));
        tab.set_page(1);
        assert_ne!(tab.key().expect("other page"), key);
        // Neighbouring pages stay visible while scrolling, so their previews remain valid.
        assert!(tab.accepts(key));
        let key = tab.key().expect("render key");
        tab.set_scale(2.0);
        assert!(!tab.accepts(key));
        let key = tab.key().expect("render key");
        tab.status.revision = 1;
        assert!(!tab.accepts(key));
        let key = RenderKey {
            tab: 2,
            ..tab.key().expect("render key")
        };
        assert!(!tab.accepts(key));
    }

    #[test]
    fn navigation_stays_in_document_and_zoom_is_bounded() {
        let mut tab = tab();
        tab.set_page(3);
        assert_eq!(tab.page, 0);
        tab.set_scale(0.01);
        assert_eq!(tab.scale, 0.25);
        tab.set_scale(20.0);
        assert_eq!(tab.scale, 4.0);
    }

    #[test]
    fn moving_between_display_scales_invalidates_old_physical_render_keys() {
        let mut tab = tab();
        let old = tab.key().expect("ordinary key");
        tab.set_device_ratio(2.0);
        let retina = tab.key().expect("retina key");
        assert_eq!(f32::from_bits(retina.scale_bits), 2.0);
        assert_eq!(f32::from_bits(retina.zoom_bits), 1.0);
        assert_eq!(f32::from_bits(retina.device_ratio_bits), 2.0);
        assert!(!tab.accepts(old));
        assert!(tab.accepts(retina));
        tab.set_device_ratio(f32::NAN);
        assert!(tab.key().is_err());
        assert!(!tab.accepts(retina));
    }
}
