//! Page positions on the scrolling canvas, independent of drawing.

use eframe::egui;
use pdf_core::PageInfo;

const GAP: f32 = 16.0;
const MARGIN: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Every page in one column.
    #[default]
    Continuous,
    /// Only the current page.
    Single,
    /// Two pages side by side in one column.
    Spread,
}

impl ViewMode {
    pub fn named(name: &str) -> Self {
        match name {
            "single" => Self::Single,
            "spread" => Self::Spread,
            _ => Self::Continuous,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Single => "single",
            Self::Spread => "spread",
        }
    }
}

/// Page rectangles in canvas coordinates, starting at zero.
#[derive(Debug, Clone, Default)]
pub struct Flow {
    first: usize,
    pages: Vec<egui::Rect>,
    pub size: egui::Vec2,
}

impl Flow {
    pub fn new(
        pages: &[PageInfo],
        current: usize,
        mode: ViewMode,
        scale: f32,
        viewport: egui::Vec2,
    ) -> Self {
        let first = if mode == ViewMode::Single {
            current.min(pages.len().saturating_sub(1))
        } else {
            0
        };
        let shown = match mode {
            ViewMode::Single => pages.get(first..first + 1).unwrap_or(&[]),
            _ => pages,
        };
        let sizes = shown
            .iter()
            .map(|page| egui::Vec2::from(crate::raster::view_size(page)) * scale)
            .collect::<Vec<_>>();
        let columns = if mode == ViewMode::Spread { 2 } else { 1 };
        let rows = || sizes.chunks(columns);
        let row_width = |row: &[egui::Vec2]| {
            row.iter().map(|size| size.x).sum::<f32>() + GAP * (row.len() - 1) as f32
        };
        let widest = rows().map(row_width).fold(0.0, f32::max);
        let width = (widest + MARGIN * 2.0).max(viewport.x);
        let mut rectangles = Vec::with_capacity(sizes.len());
        let mut top = MARGIN;
        for row in rows() {
            let height = row.iter().map(|size| size.y).fold(0.0, f32::max);
            // A last single page stays in the left column of a spread.
            let taken = if columns == 2 && row.len() == 1 && sizes.len() > 1 {
                row[0].x * 2.0 + GAP
            } else {
                row_width(row)
            };
            let mut left = (width - taken) / 2.0;
            for size in row {
                rectangles.push(egui::Rect::from_min_size(
                    egui::pos2(left, top + (height - size.y) / 2.0),
                    *size,
                ));
                left += size.x + GAP;
            }
            top += height + GAP;
        }
        let mut height = top - GAP + MARGIN;
        // Center short documents instead of leaving them stuck to the top.
        if height < viewport.y {
            let shift = egui::vec2(0.0, (viewport.y - height) / 2.0);
            for rectangle in &mut rectangles {
                *rectangle = rectangle.translate(shift);
            }
            height = viewport.y;
        }
        Self {
            first,
            pages: rectangles,
            size: egui::vec2(width, height),
        }
    }

    pub fn rectangle(&self, page: usize) -> Option<egui::Rect> {
        self.pages.get(page.checked_sub(self.first)?).copied()
    }

    /// Pages touching the viewport, in order.
    pub fn visible(&self, viewport: egui::Rect) -> impl Iterator<Item = (usize, egui::Rect)> + '_ {
        // Rows never overlap, so everything before this index ends above the viewport.
        let start = self
            .pages
            .partition_point(|page| page.max.y < viewport.min.y)
            // The halves of a spread may end at different heights.
            .saturating_sub(2);
        self.pages[start..]
            .iter()
            .enumerate()
            .take_while(move |(_, page)| page.min.y - GAP <= viewport.max.y + page.height())
            .filter(move |(_, page)| page.intersects(viewport))
            .map(move |(index, page)| (self.first + start + index, *page))
    }

    /// The page nearest to a canvas point and the relative position inside it.
    pub fn locate(&self, point: egui::Pos2) -> Option<(usize, egui::Vec2)> {
        let near = self
            .pages
            .partition_point(|page| page.max.y < point.y)
            .min(self.pages.len().checked_sub(1)?);
        let index = (near.saturating_sub(1)..(near + 3).min(self.pages.len())).min_by(|a, b| {
            self.pages[*a]
                .distance_sq_to_pos(point)
                .total_cmp(&self.pages[*b].distance_sq_to_pos(point))
        })?;
        let page = self.pages[index];
        Some((self.first + index, (point - page.min) / page.size()))
    }

    /// Scroll offset that shows a page position at a viewport position.
    pub fn offset(&self, anchor: crate::state::Anchor, viewport: egui::Vec2) -> Option<egui::Vec2> {
        let page = self.rectangle(anchor.page)?;
        let mut offset = page.min.to_vec2() + anchor.fraction * page.size() - anchor.at;
        if anchor.at.x.is_nan() {
            offset.x = page.center().x - viewport.x / 2.0;
        }
        let limit = (self.size - viewport).max(egui::Vec2::ZERO);
        Some(offset.max(egui::Vec2::ZERO).min(limit))
    }
}

/// Zoom that makes the current page, or spread, fill the viewport.
pub fn fit_scale(
    pages: &[PageInfo],
    current: usize,
    mode: ViewMode,
    whole_page: bool,
    viewport: egui::Vec2,
) -> Option<f32> {
    let row = if mode == ViewMode::Spread {
        let first = current - current % 2;
        pages.get(first..(first + 2).min(pages.len()))?
    } else {
        pages.get(current..=current)?
    };
    let sizes = row.iter().map(crate::raster::view_size).collect::<Vec<_>>();
    let gaps = MARGIN * 2.0 + GAP * (row.len().max(1) - 1) as f32;
    let width = sizes.iter().map(|size| size[0]).sum::<f32>();
    let height = sizes.iter().map(|size| size[1]).fold(0.0, f32::max);
    let across = (viewport.x - gaps) / width;
    let down = (viewport.y - PAGE_FRAME) / height;
    let scale = if whole_page { across.min(down) } else { across };
    (scale.is_finite() && scale > 0.0).then_some(scale)
}
const PAGE_FRAME: f32 = crate::state::PAGE_TOP * 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Anchor;

    fn pages(sizes: &[[f32; 2]]) -> Vec<PageInfo> {
        sizes
            .iter()
            .enumerate()
            .map(|(index, size)| PageInfo {
                number: index as u32 + 1,
                media_box: [0.0, 0.0, size[0], size[1]],
                crop_box: [0.0, 0.0, size[0], size[1]],
                rotation: 0,
            })
            .collect()
    }
    const VIEW: egui::Vec2 = egui::vec2(800.0, 600.0);

    #[test]
    fn every_mode_centers_pages_without_overlap() {
        let pages = pages(&[[200.0, 300.0], [400.0, 200.0], [100.0, 500.0]]);
        let flow = Flow::new(&pages, 0, ViewMode::Continuous, 1.0, VIEW);
        for index in 0..3 {
            let page = flow.rectangle(index).expect("page");
            assert!((page.center().x - 400.0).abs() < 0.01);
            if index > 0 {
                let above = flow.rectangle(index - 1).expect("above");
                assert!((page.min.y - above.max.y - GAP).abs() < 0.01);
            }
        }
        let single = Flow::new(&pages, 1, ViewMode::Single, 1.0, VIEW);
        assert!(single.rectangle(0).is_none() && single.rectangle(2).is_none());
        assert_eq!(
            single.rectangle(1).expect("page").center(),
            egui::pos2(400.0, 300.0)
        );
        let spread = Flow::new(&pages, 0, ViewMode::Spread, 1.0, VIEW);
        let [left, right, last] = [0, 1, 2].map(|index| spread.rectangle(index).expect("page"));
        assert!((right.min.x - left.max.x - GAP).abs() < 0.01);
        assert!((left.center().y - right.center().y).abs() < 0.01);
        assert!(last.min.y > left.max.y && last.max.x < 400.0);
    }

    #[test]
    fn visible_pages_match_a_full_scan_at_every_offset() {
        let sizes = (0..200)
            .map(|index| {
                [
                    100.0 + (index % 7) as f32 * 60.0,
                    80.0 + (index % 5) as f32 * 90.0,
                ]
            })
            .collect::<Vec<_>>();
        let pages = pages(&sizes);
        for mode in [ViewMode::Continuous, ViewMode::Spread, ViewMode::Single] {
            let flow = Flow::new(&pages, 5, mode, 0.7, VIEW);
            let mut top = 0.0;
            while top < flow.size.y {
                let view = egui::Rect::from_min_size(egui::pos2(0.0, top), VIEW);
                let expected = (0..200)
                    .filter(|page| {
                        flow.rectangle(*page)
                            .is_some_and(|page| page.intersects(view))
                    })
                    .collect::<Vec<_>>();
                let found = flow.visible(view).map(|(page, _)| page).collect::<Vec<_>>();
                assert_eq!(found, expected, "{mode:?} at {top}");
                top += 137.0;
            }
        }
    }

    #[test]
    fn an_anchor_survives_a_zoom_change() {
        let pages = pages(&vec![[600.0, 800.0]; 50]);
        let before = Flow::new(&pages, 0, ViewMode::Continuous, 1.0, VIEW);
        let pointer = egui::vec2(300.0, 200.0);
        let offset = egui::vec2(0.0, 9000.0);
        let (page, fraction) = before
            .locate((offset + pointer).to_pos2())
            .expect("located");
        let after = Flow::new(&pages, 0, ViewMode::Continuous, 2.0, VIEW);
        let anchor = Anchor {
            page,
            fraction,
            at: pointer,
        };
        let moved = after.offset(anchor, VIEW).expect("offset");
        let (again, same) = after.locate((moved + pointer).to_pos2()).expect("located");
        assert_eq!(again, page);
        assert!((same - fraction).length() < 0.001);
    }

    #[test]
    fn navigation_never_scrolls_past_the_document() {
        let pages = pages(&vec![[600.0, 100.0]; 10]);
        let flow = Flow::new(&pages, 0, ViewMode::Continuous, 1.0, VIEW);
        let last = Anchor {
            page: 9,
            fraction: egui::Vec2::ZERO,
            at: egui::vec2(f32::NAN, 12.0),
        };
        let offset = flow.offset(last, VIEW).expect("offset");
        assert!((offset.y - (flow.size.y - VIEW.y)).abs() < 0.01);
        assert_eq!(offset.x, 0.0);
        assert!(flow.offset(Anchor { page: 10, ..last }, VIEW).is_none());
    }

    #[test]
    fn fitting_uses_the_row_and_ignores_impossible_windows() {
        let pages = pages(&[[600.0, 800.0], [300.0, 400.0]]);
        let width = fit_scale(&pages, 0, ViewMode::Continuous, false, VIEW).expect("width");
        assert!((width * 600.0 + MARGIN * 2.0 - VIEW.x).abs() < 0.01);
        let page = fit_scale(&pages, 0, ViewMode::Continuous, true, VIEW).expect("page");
        assert!(page * 800.0 <= VIEW.y);
        let spread = fit_scale(&pages, 1, ViewMode::Spread, false, VIEW).expect("spread");
        assert!((spread * 900.0 + MARGIN * 2.0 + GAP - VIEW.x).abs() < 0.01);
        assert!(fit_scale(&pages, 0, ViewMode::Single, true, egui::vec2(5.0, 5.0)).is_none());
        assert!(fit_scale(&pages, 7, ViewMode::Single, true, VIEW).is_none());
    }
}
