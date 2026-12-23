//! Large translucent words across pages, such as DRAFT.
use super::{TextAlignment, TextOverlay, appearance::fonts::FontPlan};
use crate::{Error, PageInfo, PdfDocument, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watermark {
    pub pages: Vec<u32>,
    /// Up to 10 lines.
    pub text: String,
    /// Counterclockwise degrees, as the page is shown.
    pub angle: f64,
    /// From 0, invisible, to 1.
    pub opacity: f64,
    /// Letter size in points. The text fills most of the page without one.
    pub size: Option<f64>,
    pub color: [f64; 3],
    /// Under the page content. Pages with a painted background can hide it.
    pub behind: bool,
}

/// Where the words go on one page.
pub(super) struct Placement {
    pub size: f64,
    pub width: f64,
    pub height: f64,
    pub matrix: [f64; 6],
}

/// Visible area of a page: left, bottom, right, top.
pub(super) fn visible(page: &PageInfo) -> [f64; 4] {
    [
        page.media_box[0].max(page.crop_box[0]),
        page.media_box[1].max(page.crop_box[1]),
        page.media_box[2].min(page.crop_box[2]),
        page.media_box[3].min(page.crop_box[3]),
    ]
    .map(f64::from)
}

impl Watermark {
    fn validate(&self) -> Result<()> {
        if self.text.trim().is_empty() {
            return Err(Error::Invalid("a watermark needs a text"));
        }
        if self.text.len() > 1000 || self.text.lines().count() > 10 {
            return Err(Error::Limit("a watermark can hold 10 lines and 1000 bytes"));
        }
        if !self.angle.is_finite() || self.angle.abs() > 360.0 {
            return Err(Error::Invalid("the angle goes from -360 to 360 degrees"));
        }
        if !(0.01..=1.0).contains(&self.opacity) {
            return Err(Error::Invalid("the opacity goes from 0.01 to 1"));
        }
        if self
            .size
            .is_some_and(|size| !(4.0..=1000.0).contains(&size))
        {
            return Err(Error::Invalid("the letter size goes from 4 to 1000 points"));
        }
        Ok(())
    }

    pub(super) fn place(
        &self,
        page: &PageInfo,
        rotation: u16,
        font: &mut FontPlan<'_>,
    ) -> Result<Placement> {
        let [left, bottom, right, top] = visible(page);
        let (page_width, page_height) = (right - left, top - bottom);
        let (view_width, view_height) = if matches!(rotation, 90 | 270) {
            (page_height, page_width)
        } else {
            (page_width, page_height)
        };
        let (mut width, mut above, mut below) = (0.0f64, 0.0f64, 0.0f64);
        for line in self.text.lines() {
            let line = font.shape(line)?;
            width = width.max(line.bounds[2] - line.bounds[0]);
            above = above.max(line.bounds[3]);
            below = below.min(line.bounds[1]);
        }
        let lines = self.text.lines().count() as f64;
        // The same line distance as the text layout.
        let height = (above - below) * (1.0 + (lines - 1.0) * 1.2);
        if width <= 0.0 || height <= 0.0 {
            return Err(Error::Invalid("a watermark needs visible letters"));
        }
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let size = self.size.unwrap_or_else(|| {
            let across = width * cos.abs() + height * sin.abs();
            let up = width * sin.abs() + height * cos.abs();
            (0.85 * view_width / across)
                .min(0.85 * view_height / up)
                .clamp(1.0, 1000.0)
        });
        let (width, height) = (width * size + 0.01, height * size + 0.01);
        let turn = (self.angle + f64::from(rotation)).to_radians();
        let (sin, cos) = turn.sin_cos();
        let (x, y) = (left + page_width / 2.0, bottom + page_height / 2.0);
        Ok(Placement {
            size,
            width,
            height,
            matrix: [
                cos,
                sin,
                -sin,
                cos,
                x - cos * width / 2.0 + sin * height / 2.0,
                y - sin * width / 2.0 - cos * height / 2.0,
            ],
        })
    }
}

impl PdfDocument {
    /// Put the same words on each of these pages, centered. All pages change or none.
    pub fn add_watermark(&mut self, watermark: &Watermark, font: &[u8]) -> Result<()> {
        watermark.validate()?;
        self.validate_selection(&watermark.pages)?;
        let info = self.info()?;
        let overlays = watermark
            .pages
            .iter()
            .map(|page| {
                let shown = &info.pages[*page as usize - 1];
                (
                    TextOverlay {
                        page: *page,
                        rectangle: visible(shown),
                        value: watermark.text.lines().collect::<Vec<_>>().join("\n"),
                        size: 12.0,
                        color: watermark.color,
                        alignment: TextAlignment::Center,
                    },
                    shown.rotation.rem_euclid(360) as u16,
                )
            })
            .collect::<Vec<_>>();
        self.paint_overlays(&overlays, font, Some(watermark))
    }
}
