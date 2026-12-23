//! Lay out a text being typed as the saved page will show it.

use super::{Draft, area, corners, upright};
use crate::ui::text_overlay::placement::PageMap;
use eframe::egui;
use egui::text::LayoutJob;
use pdf_core::{Alignment, EditedLine, Family, TextBlock};
use pdf_fonts::Face;
use std::ops::Range;
use std::sync::Arc;

/// Measures of a text on the screen, taken from the page.
pub(super) struct Preview {
    block: TextBlock,
    format: egui::TextFormat,
    /// Pixels for a point along a line of the page.
    scale: f32,
    /// Space added after new letters, for every line of the page. The page may use a
    /// wider or narrower font than the screen.
    spacing: Vec<f32>,
    /// Width of a blank before full lines are stretched.
    blank: Option<f32>,
    new_face: bool,
    /// Another font or size: all the lines flow again.
    restyled: bool,
    /// Where the first line and the next ones start.
    indents: [f32; 2],
    /// Where lines end at the latest.
    limit: f32,
    pub align: egui::Align,
    leading: f32,
    /// Top left corner of the text, or the top of its middle or right edge.
    anchor: egui::Pos2,
}

/// A text with its place on the screen.
pub(super) struct Setting {
    pub galley: Arc<egui::Galley>,
    pub rect: egui::Rect,
    /// Where to draw the galley.
    pub origin: egui::Pos2,
}

/// Characters of a row.
struct Row {
    range: Range<usize>,
    /// The page shows the same line.
    untouched: bool,
    /// Space added to each blank to fill the column.
    stretch: f32,
}

impl Preview {
    pub fn new(context: &egui::Context, map: &PageMap, draft: &Draft) -> Self {
        let origin = map.point([0.0, 0.0]);
        let zoom = (map.point([0.0, 1.0]) - origin).length();
        let shift = map.point(draft.offset) - origin;
        let block = &draft.block;
        let factor = (draft.size() / block.size) as f32;
        let size = (draft.size() as f32 * zoom).max(1.0);
        let feet: Vec<egui::Pos2> = block
            .lines
            .iter()
            .map(|line| map.point(line.baseline))
            .collect();
        let gaps = feet.len().saturating_sub(1);
        let leading = if gaps > 0 {
            ((feet[gaps].y - feet[0].y) / gaps as f32).max(1.0) * factor
        } else {
            size * 1.2
        };
        let old = Face {
            family: block.family,
            bold: block.bold,
            italic: block.italic,
        };
        let face = draft.face();
        let font = |size: f32, face| egui::FontId::new(size, crate::fonts::page_family(face));
        let new_face = face != old || draft.style.family.is_some();
        let old_size = (block.size as f32 * zoom).max(1.0);
        let mut spacing: Vec<f32> = block
            .lines
            .iter()
            .map(|line| {
                let natural = width(context, &line.text, &font(old_size, old));
                let real = line.places.last().copied().unwrap_or(0.0) * zoom;
                let count = line.text.chars().count().max(1) as f32;
                ((real - natural) / count).clamp(-0.12 * old_size, 0.12 * old_size) * factor
            })
            .collect();
        let mut blank = None;
        if block.alignment == Alignment::Justify {
            // Full lines have wider blanks. Their letters are like those of the others.
            let least = spacing.iter().copied().fold(f32::MAX, f32::min);
            spacing.fill(least);
            let blanks = block.lines.iter().flat_map(|line| {
                let places = line.places.windows(2).map(|pair| pair[1] - pair[0]);
                let letters = line.text.chars().zip(places);
                letters.filter(|(c, _)| *c == ' ').map(|(_, wide)| wide)
            });
            blank = blanks
                .reduce(f32::min)
                .map(|blank| blank.max(block.size as f32 * 0.2) * zoom * factor);
        }
        if new_face {
            spacing.fill(0.0);
        }
        let align = match block.alignment {
            Alignment::Left | Alignment::Justify => egui::Align::Min,
            Alignment::Center => egui::Align::Center,
            Alignment::Right => egui::Align::Max,
        };
        let ascent = match face.family {
            Family::Sans => 0.905,
            Family::Serif => 0.891,
            Family::Mono => 0.833,
        } * size;
        let old_area = area(map, block);
        let [before, after] = block.room.map(|room| room as f32 * zoom);
        let level = upright(map, block);
        let start = corners(map, &block.lines[0].quad)[0].x;
        let (indents, limit, left) = match align {
            egui::Align::Min if level => {
                let indent = block.indent as f32 * zoom;
                let indent = if gaps == 0 { indent * factor } else { indent };
                let left = start + indent.min(0.0);
                (
                    [start - left, start + indent - left],
                    old_area.right() + after - left,
                    left,
                )
            }
            egui::Align::Min => ([0.0; 2], f32::INFINITY, old_area.left()),
            egui::Align::Center => (
                [0.0; 2],
                old_area.width() + before + after,
                old_area.center().x,
            ),
            egui::Align::Max => (
                [0.0; 2],
                old_area.width() + before + after,
                old_area.right(),
            ),
        };
        Self {
            block: block.clone(),
            format: egui::TextFormat {
                font_id: font(size, face),
                color: draft.ink(),
                line_height: Some(leading),
                ..Default::default()
            },
            scale: zoom * factor,
            spacing,
            blank,
            new_face,
            restyled: new_face || factor != 1.0,
            indents,
            limit,
            align,
            leading,
            anchor: egui::pos2(left, feet[0].y - ascent) + shift,
        }
    }

    pub fn set(&self, context: &egui::Context, text: &str) -> Setting {
        let galley = self.galley(context, text);
        let size = self.format.font_id.size;
        let wide = galley.size().x.max(size * 0.5) + 2.0;
        let left = match self.align {
            egui::Align::Min => self.anchor.x,
            egui::Align::Center => self.anchor.x - wide / 2.0,
            egui::Align::Max => self.anchor.x - wide,
        };
        let rect = egui::Rect::from_min_size(
            egui::pos2(left, self.anchor.y),
            egui::vec2(wide, galley.size().y.max(self.leading)),
        );
        Setting {
            origin: match self.align {
                egui::Align::Min => rect.left_top(),
                egui::Align::Center => rect.center_top(),
                egui::Align::Max => rect.right_top(),
            },
            rect,
            galley,
        }
    }

    pub fn galley(&self, context: &egui::Context, text: &str) -> Arc<egui::Galley> {
        let mut job = self.job(context, text);
        job.halign = self.align;
        context.fonts_mut(|fonts| fonts.layout_job(job))
    }

    /// The layout has as many characters as the text, so that places in one are places
    /// in the other. Only blanks and line breaks may take each other's place.
    fn job(&self, context: &egui::Context, text: &str) -> LayoutJob {
        let lines = self.block.compare(text);
        let mut letters: Vec<char> = text.chars().collect();
        let widths = self.widths(context, text, &lines, true);
        let page = self.widths(context, text, &lines, false);
        let mut ends = Vec::with_capacity(lines.len());
        for (at, letter) in letters.iter().enumerate() {
            if *letter == '\n' {
                ends.push(at);
            }
        }
        ends.push(letters.len());
        let rows = self.rows(&mut letters, &lines, &widths, &ends);

        let mut job = LayoutJob {
            wrap: egui::text::TextWrapping {
                max_width: f32::INFINITY,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut piece = String::new();
        let count = rows.len();
        for (index, row) in rows.into_iter().enumerate() {
            let mut indent = if self.align == egui::Align::Min {
                self.indents[index.min(1)]
            } else {
                0.0
            };
            let widths = if row.untouched { &page } else { &widths };
            let mut at = row.range.start;
            while at < row.range.end {
                let blank = letters[at] == ' ';
                let mut wide = 0.0;
                piece.clear();
                while at < row.range.end && (letters[at] == ' ') == blank {
                    piece.push(letters[at]);
                    wide += widths[at] + if blank { row.stretch } else { 0.0 };
                    at += 1;
                }
                // The word is as wide as on the page.
                let natural = width(context, &piece, &self.format.font_id);
                let format = egui::TextFormat {
                    extra_letter_spacing: (wide - natural) / piece.chars().count() as f32,
                    ..self.format.clone()
                };
                job.append(&piece, std::mem::take(&mut indent), format);
            }
            if index + 1 < count {
                job.append("\n", std::mem::take(&mut indent), self.format.clone());
            }
        }
        if job.sections.is_empty() {
            job.append("", 0.0, self.format.clone());
        }
        job
    }

    /// Width of every character: as on the page, or an estimate for new ones. Blanks
    /// can be measured before full lines are stretched.
    fn widths(
        &self,
        context: &egui::Context,
        text: &str,
        lines: &[EditedLine],
        relaxed: bool,
    ) -> Vec<f32> {
        let font = &self.format.font_id;
        let blank = self
            .blank
            .filter(|_| relaxed && !self.new_face)
            .unwrap_or_else(|| width(context, " ", font));
        let mut output = Vec::with_capacity(text.len());
        for (line, info) in text.split('\n').zip(lines) {
            let spacing = self.spacing.get(info.from).copied().unwrap_or(0.0);
            let lead = line.chars().take_while(|c| c.is_whitespace()).count();
            let mut natural = None;
            for (at, c) in line.chars().enumerate() {
                let known = at
                    .checked_sub(lead)
                    .and_then(|at| *info.letters.get(at)?)
                    .filter(|_| !(self.new_face || relaxed && c == ' ' && self.blank.is_some()))
                    .and_then(|[line, cell]| {
                        let places = &self.block.lines.get(line)?.places;
                        Some((places.get(cell + 1)? - places.get(cell)?) * self.scale)
                    });
                output.push(known.unwrap_or_else(|| {
                    if c == ' ' {
                        return blank;
                    }
                    let places = natural.get_or_insert_with(|| measure(context, line, font));
                    places[at + 1] - places[at] + spacing
                }));
            }
            // The place of the line break.
            output.push(blank);
        }
        output
    }

    /// Break the text into rows. Untouched lines stay; from a changed one on, words
    /// move until the lines of the page fit again.
    fn rows(
        &self,
        letters: &mut [char],
        lines: &[EditedLine],
        widths: &[f32],
        ends: &[usize],
    ) -> Vec<Row> {
        let mut rows = Vec::new();
        let (mut start, mut line) = (0, 0);
        // The row starts in the middle of a line.
        let mut moved = false;
        while let (Some(end), Some(info)) = (ends.get(line), lines.get(line)) {
            if !(moved || info.changed || self.restyled) {
                rows.push(Row {
                    range: start..*end,
                    untouched: true,
                    stretch: 0.0,
                });
                (start, line) = (end + 1, line + 1);
                continue;
            }
            let indent = self.indents[rows.len().min(1)];
            let limit = self.limit - indent + self.format.font_id.size * 0.05;
            // Walk along the words until one does not fit.
            let mut wide = 0.0;
            let mut last_break = None;
            let mut at = start;
            let mut next = line;
            let broken = loop {
                if at == ends[next] {
                    if !lines[next].runs_on || next + 1 == lines.len() {
                        break None;
                    }
                    if at > start {
                        last_break = Some((at, wide, next));
                        wide += widths[at];
                    }
                    next += 1;
                } else {
                    if letters[at] == ' ' {
                        last_break = Some((at, wide, next));
                    } else if wide + widths[at] > limit
                        && let Some(place) = last_break
                    {
                        break Some(place);
                    }
                    wide += widths[at];
                }
                at += 1;
            };
            let (end, wide, last) = broken.unwrap_or((at, wide, next));
            for letter in &mut letters[start..end] {
                if *letter == '\n' {
                    *letter = ' ';
                }
            }
            let range = start..end;
            let blanks = letters[range.clone()].iter().filter(|c| **c == ' ').count();
            let mut stretch = 0.0;
            if self.block.alignment == Alignment::Justify && broken.is_some() && blanks > 0 {
                let extra = (self.limit - indent - wide) / blanks as f32;
                if extra <= self.format.font_id.size * 1.2 {
                    stretch = extra;
                }
            }
            rows.push(Row {
                range,
                untouched: false,
                stretch,
            });
            if end == letters.len() {
                break;
            }
            // The lines of the page go on when a row ends where one of them did.
            moved = end != ends[last];
            line = if moved { last } else { last + 1 };
            letters[end] = '\n';
            start = end + 1;
        }
        rows
    }
}

fn width(context: &egui::Context, text: &str, font: &egui::FontId) -> f32 {
    context.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::BLACK)
            .size()
            .x
    })
}

/// Where each character of a line starts, and where the last one ends.
fn measure(context: &egui::Context, line: &str, font: &egui::FontId) -> Vec<f32> {
    let galley = context.fonts_mut(|fonts| {
        fonts.layout_no_wrap(line.to_owned(), font.clone(), egui::Color32::BLACK)
    });
    let count = line.chars().count();
    let width = galley.size().x;
    let glyphs: Vec<f32> = galley
        .rows
        .iter()
        .flat_map(|row| row.glyphs.iter().map(|glyph| glyph.pos.x))
        .collect();
    let mut places = if glyphs.len() == count {
        glyphs
    } else {
        (0..count)
            .map(|at| width * at as f32 / count as f32)
            .collect()
    };
    places.push(width);
    places
}
