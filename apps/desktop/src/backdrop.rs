//! The colors behind the words of a page, kept small, so that text being edited sits on
//! the same background as on the page.

use eframe::egui;
use pdf_render::RenderedPage;
use std::collections::HashMap;

/// Pixels per side of one part.
const PART: usize = 8;

/// The most common color of each small part of a page picture.
pub struct Backdrop {
    size: [usize; 2],
    colors: Vec<[u8; 3]>,
}

impl Backdrop {
    pub fn new(image: &RenderedPage) -> Self {
        let width = image.width as usize;
        let size = [width.div_ceil(PART), (image.height as usize).div_ceil(PART)];
        // One pass finds the color that fills more than half of a part, if there is one.
        let mut votes = vec![([255; 3], 0_u32); size[0] * size[1]];
        for (y, row) in image.rgba.chunks_exact((width * 4).max(4)).enumerate() {
            let start = y / PART * size[0];
            for (pixels, vote) in row.chunks(PART * 4).zip(votes.iter_mut().skip(start)) {
                for pixel in pixels.chunks_exact(4) {
                    let color = [pixel[0], pixel[1], pixel[2]];
                    if vote.1 == 0 {
                        *vote = (color, 1);
                    } else if vote.0 == color {
                        vote.1 += 1;
                    } else {
                        vote.1 -= 1;
                    }
                }
            }
        }
        Self {
            size,
            colors: votes.into_iter().map(|(color, _)| color).collect(),
        }
    }

    /// The color behind the words in one area, given in fractions of the page picture.
    /// `ink` is the color of the words, which can fill whole parts of large letters.
    pub fn behind(&self, area: egui::Rect, ink: egui::Color32) -> Option<egui::Color32> {
        // Very heavy letters leave nothing between them: look just around them.
        (0..=2).find_map(|margin| self.around(area, margin, ink))
    }

    fn around(&self, area: egui::Rect, margin: usize, ink: egui::Color32) -> Option<egui::Color32> {
        let range = |low: f32, high: f32, count: usize| {
            let at = |value: f32| (value * count as f32).clamp(0.0, count as f32);
            let (first, last) = ((at(low) + 0.5) as usize, (at(high) + 0.5) as usize);
            let (first, last) = if first < last {
                (first, last)
            } else {
                let middle = (at((low + high) / 2.0) as usize).min(count.saturating_sub(1));
                (middle, middle + 1)
            };
            first.saturating_sub(margin)..(last + margin).min(count)
        };
        if !area.is_finite() {
            return None;
        }
        let ink = [ink.r(), ink.g(), ink.b()];
        let near = |color: [u8; 3]| color.iter().zip(ink).all(|(a, b)| a.abs_diff(b) < 24);
        let mut counts: HashMap<[u8; 3], usize> = HashMap::new();
        for y in range(area.top(), area.bottom(), self.size[1]) {
            for x in range(area.left(), area.right(), self.size[0]) {
                let color = *self.colors.get(y * self.size[0] + x)?;
                if !near(color) {
                    *counts.entry(color).or_default() += 1;
                }
            }
        }
        let total: usize = counts.values().sum();
        let (color, count) = counts
            .iter()
            .max_by_key(|(color, count)| (**count, **color))?;
        let [r, g, b] = if count * 4 >= total {
            *color
        } else {
            // A picture or a gradient: the average is the closest plain color.
            let mut sums = [0; 3];
            for (color, count) in &counts {
                for (sum, value) in sums.iter_mut().zip(color) {
                    *sum += usize::from(*value) * count;
                }
            }
            sums.map(|sum| (sum / total) as u8)
        };
        Some(egui::Color32::from_rgb(r, g, b))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use egui::{Color32, Rect, pos2};

    fn picture(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 3]) -> RenderedPage {
        let rgba = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b] = color(x, y);
                [r, g, b, 255]
            })
            .collect();
        RenderedPage {
            width,
            height,
            rgba,
        }
    }
    fn part(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect::from_min_max(pos2(left, top), pos2(right, bottom))
    }

    #[test]
    fn words_never_count_as_their_background() {
        // A blue band with thin white strokes above a white page with thick black ones.
        let page = picture(203, 101, |x, y| match (y < 40, x % 10) {
            (true, 0..3) => [255; 3],
            (true, _) => [20, 40, 90],
            (false, 0..7) if (48..72).contains(&y) => [0; 3],
            (false, _) => [255; 3],
        });
        let backdrop = Backdrop::new(&page);
        let band = part(0.1, 0.05, 0.9, 0.35);
        assert_eq!(
            backdrop.behind(band, Color32::WHITE),
            Some(Color32::from_rgb(20, 40, 90))
        );
        let words = part(0.1, 0.48, 0.9, 0.71);
        assert_eq!(backdrop.behind(words, Color32::BLACK), Some(Color32::WHITE));
        // Text smaller than one part still has a background.
        let dot = part(0.5, 0.9, 0.501, 0.901);
        assert_eq!(backdrop.behind(dot, Color32::BLACK), Some(Color32::WHITE));
        // The edge of the page is part of it.
        for corner in [part(0.99, 0.99, 1.2, 1.2), part(-1.0, 0.8, 0.0, 0.9)] {
            assert_eq!(
                backdrop.behind(corner, Color32::BLACK),
                Some(Color32::WHITE)
            );
        }
    }

    #[test]
    fn a_gradient_gives_its_average_and_hidden_text_nothing() {
        let page = picture(256, 64, |x, _| [x as u8, 0, 0]);
        let backdrop = Backdrop::new(&page);
        let color = backdrop
            .behind(part(0.0, 0.0, 1.0, 1.0), Color32::WHITE)
            .unwrap();
        assert!((110..=145).contains(&color.r()), "{color:?}");
        let page = picture(64, 64, |_, _| [255; 3]);
        let backdrop = Backdrop::new(&page);
        assert_eq!(
            backdrop.behind(part(0.0, 0.0, 1.0, 1.0), Color32::WHITE),
            None
        );
        assert_eq!(
            backdrop.behind(part(f32::NAN, 0.0, 1.0, 1.0), Color32::BLACK),
            None
        );
    }
}
