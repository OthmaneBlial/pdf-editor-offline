//! Change the text a page already shows, directly on the page.

use super::text_overlay::placement::PageMap;
use super::{Action, EditorApp};
use crate::icons;
use crate::style::{icon_button, palette};
use crate::worker::{Command, Edit};
use eframe::egui;
use pdf_core::{Alignment, Family, PageTextEdit, TextBlock, TextEdit, TextReplacement, TextStyle};
use pdf_fonts::Face;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Pixels around a text that move it.
const EDGE: f32 = 7.0;

#[derive(Default)]
pub(super) struct Tool {
    draft: Option<Draft>,
    /// The draft is on its way into the document.
    submitting: bool,
    /// Write the draft into the document as soon as possible.
    commit: bool,
    /// Finished draft, shown until the page is drawn again.
    settling: Option<Draft>,
    /// Command that waits for the draft.
    then: Option<Action>,
    /// Place to select when the text of the page is known.
    select: Option<(u64, usize, [f64; 2])>,
    replacement: TextReplacement,
    replacing: bool,
    outcome: Option<String>,
    message: Option<String>,
}

/// A text being changed.
#[derive(Clone)]
struct Draft {
    tab: u64,
    revision: u64,
    /// Zero-based page.
    page: usize,
    digest: [u8; 32],
    block: TextBlock,
    text: String,
    style: TextStyle,
    offset: [f64; 2],
    /// Where the text was clicked, to put the cursor there.
    cursor: Option<egui::Pos2>,
    focus: bool,
}

impl Draft {
    fn changed(&self) -> bool {
        self.text != self.block.text()
            || self.offset != [0.0; 2]
            || self.style != TextStyle::default()
    }
    fn size(&self) -> f64 {
        self.style.size.unwrap_or(self.block.size)
    }
    fn color(&self) -> [f32; 3] {
        self.style.color.or(self.block.color).unwrap_or_default()
    }
    fn face(&self) -> Face {
        Face {
            family: self.style.family.unwrap_or(self.block.family),
            bold: self.style.bold.unwrap_or(self.block.bold),
            italic: self.style.italic.unwrap_or(self.block.italic),
        }
    }
    fn ink(&self) -> egui::Color32 {
        let [r, g, b] = self.color().map(|value| (value * 255.0).round() as u8);
        egui::Color32::from_rgb(r, g, b)
    }
    /// Background that keeps the text readable.
    fn paper(&self) -> egui::Color32 {
        let [r, g, b] = self.color();
        if 0.3 * r + 0.59 * g + 0.11 * b > 0.72 {
            egui::Color32::from_gray(58)
        } else {
            egui::Color32::WHITE
        }
    }
}

impl Tool {
    pub(super) fn has_changes(&self, tab: u64) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.tab == tab && draft.changed())
    }
    pub(super) fn has_any_changes(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::changed)
    }
    fn choose(&mut self, draft: Option<Draft>) {
        self.draft = draft;
        self.message = None;
        self.commit = false;
    }
}

/// Error text without the technical prefix.
fn plain(message: &str) -> String {
    let message = message
        .split_once(": ")
        .filter(|(kind, _)| {
            [
                "operation refused",
                "invalid document",
                "resource limit exceeded",
                "saved output failed verification",
            ]
            .contains(kind)
        })
        .map_or(message, |(_, rest)| rest);
    let mut letters = message.chars();
    let mut plain: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    if !plain.ends_with(['.', '!', '?']) {
        plain.push('.');
    }
    plain
}

/// Corners of a line on the screen.
fn corners(map: &PageMap, quad: &[[f64; 2]; 4]) -> [egui::Pos2; 4] {
    quad.map(|corner| map.point(corner))
}

fn area(map: &PageMap, block: &TextBlock) -> egui::Rect {
    let points: Vec<egui::Pos2> = block
        .lines
        .iter()
        .flat_map(|line| corners(map, &line.quad))
        .collect();
    egui::Rect::from_points(&points)
}

/// Whether the text reads from left to right on the screen as shown.
fn upright(map: &PageMap, block: &TextBlock) -> bool {
    block.lines.iter().all(|line| {
        let [start, end, top, _] = corners(map, &line.quad);
        let (along, up) = (end - start, top - end);
        along.x > 0.0 && along.y.abs() < along.x * 0.02 + 0.5 && up.y < 0.0
    })
}

/// How a draft is laid out on the screen.
struct Setting {
    galley: Arc<egui::Galley>,
    rect: egui::Rect,
    format: egui::TextFormat,
    align: egui::Align,
    /// Longer lines break here only while typing.
    widest: f32,
}

fn job(text: &str, format: &egui::TextFormat, widest: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), format.clone());
    job.wrap.max_width = widest;
    job
}

fn setting(context: &egui::Context, map: &PageMap, draft: &Draft) -> Setting {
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
    let face = draft.face();
    let font = |size: f32, face| egui::FontId::new(size, crate::fonts::page_family(face));
    let width = |text: &str, font| {
        context.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.into(), font, egui::Color32::BLACK)
                .size()
                .x
        })
    };
    // The page may use a wider or narrower font than the one on screen.
    let old = Face {
        family: block.family,
        bold: block.bold,
        italic: block.italic,
    };
    let (mut real, mut natural, mut letters) = (0.0, 0.0, 0usize);
    for line in &block.lines {
        let [start, end, ..] = corners(map, &line.quad);
        real += (end - start).length();
        natural += width(&line.text, font((block.size as f32 * zoom).max(1.0), old));
        letters += line.text.chars().count();
    }
    let spacing = if draft.style.family.is_none() && letters > 0 {
        ((real - natural) / letters as f32).clamp(-0.12 * size, 0.12 * size) * factor
    } else {
        0.0
    };
    let format = egui::TextFormat {
        font_id: font(size, face),
        color: draft.ink(),
        extra_letter_spacing: spacing,
        line_height: Some(leading),
        ..Default::default()
    };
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
    let page = map.image();
    let widest = match align {
        egui::Align::Min => page.right() - old_area.left() - shift.x,
        _ => page.width(),
    }
    .max(old_area.width() + size);
    let galley = context.fonts_mut(|fonts| fonts.layout_job(job(&draft.text, &format, widest)));
    let wide = galley.size().x.max(size * 0.5) + 2.0;
    let left = match align {
        egui::Align::Min => old_area.left(),
        egui::Align::Center => old_area.center().x - wide / 2.0,
        egui::Align::Max => old_area.right() - wide,
    };
    let rect = egui::Rect::from_min_size(
        egui::pos2(left, feet[0].y - ascent) + shift,
        egui::vec2(wide, galley.size().y.max(leading)),
    );
    Setting {
        galley,
        rect,
        format,
        align,
        widest,
    }
}

/// Hide the text on the page that the draft replaces.
fn cover(painter: &egui::Painter, map: &PageMap, draft: &Draft) {
    for line in &draft.block.lines {
        let points = corners(map, &line.quad);
        let center = egui::Rect::from_points(&points).center();
        let grown = points
            .map(|point| point + (point - center).normalized() * 2.0)
            .to_vec();
        painter.add(egui::Shape::convex_polygon(
            grown,
            draft.paper(),
            egui::Stroke::NONE,
        ));
    }
}

/// Show a draft that can no longer be changed.
fn show_finished(ui: &egui::Ui, map: &PageMap, draft: &Draft) {
    if !upright(map, &draft.block) {
        return;
    }
    let setting = setting(ui.ctx(), map, draft);
    cover(ui.painter(), map, draft);
    if draft.text.is_empty() {
        return;
    }
    let free = setting.rect.width() - setting.galley.size().x;
    let left = match setting.align {
        egui::Align::Min => 0.0,
        egui::Align::Center => free / 2.0,
        egui::Align::Max => free,
    };
    ui.painter().rect_filled(setting.rect, 0.0, draft.paper());
    ui.painter().galley(
        setting.rect.min + egui::vec2(left, 0.0),
        setting.galley,
        draft.ink(),
    );
}

fn editor_id() -> egui::Id {
    egui::Id::new("page-text-editor")
}

impl EditorApp {
    pub(super) fn open_text_tool(&mut self) {
        if self.text_tool.take().is_some() {
            return;
        }
        if self.busy
            || !self.pending_saves.is_empty()
            || self.has_page_content_dialog()
            || !self.selected().is_some_and(crate::state::Tab::editable)
        {
            return;
        }
        self.text_tool = Some(Tool::default());
    }

    /// Whether a text is selected, so that keys and Escape belong to it.
    pub(super) fn text_selected(&self) -> bool {
        self.text_tool
            .as_ref()
            .is_some_and(|tool| tool.draft.is_some())
    }

    /// Finish the text being changed before a command that needs the document. Returns
    /// whether the command can run now.
    pub(super) fn text_allows(&mut self, action: Action) -> bool {
        let Some(tool) = self.text_tool.as_mut() else {
            return true;
        };
        if matches!(
            action,
            Action::Zoom(_)
                | Action::ZoomBy(_)
                | Action::Fit(_)
                | Action::View(_)
                | Action::Scroll(_)
                | Action::Page(_)
                | Action::Previous
                | Action::Next
                | Action::LastPage
                | Action::Theme
                | Action::ToggleSidebar
                | Action::ToggleInspector
                | Action::Fullscreen
                | Action::Shortcuts
                | Action::Palette
                | Action::Search
                | Action::PageText
        ) {
            return true;
        }
        if tool.submitting || tool.has_any_changes() {
            tool.commit = !tool.submitting;
            tool.then = Some(action);
            return false;
        }
        tool.choose(None);
        if !matches!(
            action,
            Action::Save
                | Action::Undo
                | Action::Redo
                | Action::Rotate(_)
                | Action::Move(_)
                | Action::Reverse
                | Action::ContentText
                | Action::NextTab
                | Action::Close
                | Action::Quit
        ) {
            self.text_tool = None;
        }
        true
    }

    pub(super) fn text_updated(&mut self, tab: u64, revision: u64) {
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        if std::mem::take(&mut tool.submitting) {
            tool.settling = tool.draft.take().map(|draft| Draft { revision, ..draft });
            tool.message = None;
        } else if tool
            .draft
            .as_ref()
            .is_some_and(|draft| draft.tab == tab && draft.revision != revision)
        {
            tool.choose(None);
        }
    }

    pub(super) fn text_replaced(&mut self, tab: u64, report: &pdf_core::TextReplacementReport) {
        let places = |count: u32| match count {
            1 => "1 place".to_owned(),
            count => format!("{count} places"),
        };
        let mut outcome = match (report.replaced, report.skipped) {
            (0, 0) => "This text was not found.".to_owned(),
            (0, _) => "Nothing was changed.".to_owned(),
            (count, _) => format!("Changed {}.", places(count)),
        };
        if let Some(first) = report.reasons.first() {
            outcome.push_str(&format!(
                " {} stayed as before. Page {}: {}",
                match report.skipped {
                    1 => "1 place".to_owned(),
                    count => places(count),
                },
                first.page,
                plain(&first.reason)
            ));
        }
        self.message = outcome.clone();
        if let Some(tool) = self.text_tool.as_mut() {
            tool.replacing = false;
            tool.outcome = Some(outcome);
        }
        if report.replaced > 0 {
            self.text_updated(tab, u64::MAX);
        }
    }

    pub(super) fn text_refused(&mut self, _tab: u64, message: &str) {
        let message = plain(message);
        self.message = message.clone();
        if let Some(tool) = self.text_tool.as_mut() {
            if std::mem::take(&mut tool.replacing) {
                tool.outcome = Some(message);
                return;
            }
            tool.submitting = false;
            tool.then = None;
            tool.select = None;
            tool.message = Some(message);
            if let Some(draft) = tool.draft.as_mut() {
                draft.focus = true;
            }
        }
    }

    pub(super) fn text_closed(&mut self, tab: u64) {
        if let Some(tool) = self.text_tool.as_mut() {
            if tool.draft.as_ref().is_some_and(|draft| draft.tab == tab) {
                tool.choose(None);
                tool.submitting = false;
            }
            tool.settling = None;
        }
        if self.tabs.iter().all(|other| other.id == tab) {
            self.text_tool = None;
        }
    }

    /// Send the draft when the worker is free and run the command that waited for it.
    fn text_step(&mut self, context: &egui::Context) {
        let active = self.active;
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        if let Some(draft) = &tool.draft
            && Some(draft.tab) != active
            && !tool.submitting
        {
            if draft.changed() {
                tool.commit = true;
            } else {
                tool.choose(None);
            }
        }
        if let Some(settled) = &tool.settling {
            let ready = self.tabs.iter().any(|tab| {
                tab.id == settled.tab
                    && tab.status.revision == settled.revision
                    && !tab
                        .page_key(settled.page)
                        .is_ok_and(|key| self.pages.contains(key))
            });
            if !ready {
                tool.settling = None;
            }
        }
        if self.busy {
            return;
        }
        if std::mem::take(&mut tool.commit)
            && let Some(draft) = tool.draft.as_ref().filter(|draft| draft.changed())
        {
            let command = Command::Edit {
                id: draft.tab,
                edit: Edit::PageText {
                    revision: draft.revision,
                    edit: PageTextEdit {
                        page: draft.page as u32 + 1,
                        digest: draft.digest,
                        edits: vec![TextEdit {
                            block: draft.block.id,
                            expected: draft.block.text(),
                            text: draft.text.clone(),
                            style: draft.style,
                            offset: draft.offset,
                        }],
                    },
                },
            };
            tool.submitting = true;
            tool.message = None;
            if !self.send(command, "Changing the text…")
                && let Some(tool) = self.text_tool.as_mut()
            {
                tool.submitting = false;
                tool.message = Some(self.message.clone());
            }
            return;
        }
        if tool.draft.is_none()
            && let Some(action) = tool.then.take()
        {
            self.perform(action, context);
        }
    }

    /// A click beside the pages finishes the text.
    pub(super) fn text_canvas_edge(
        &mut self,
        ui: &egui::Ui,
        mut pages: impl Iterator<Item = egui::Rect>,
    ) {
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        let click = ui.input(|input| {
            input
                .pointer
                .primary_pressed()
                .then(|| input.pointer.interact_pos())
        });
        if ui.is_enabled()
            && let Some(Some(place)) = click
            && ui.clip_rect().contains(place)
            && ui.ctx().layer_id_at(place) == Some(ui.layer_id())
            && !pages.any(|page| page.contains(place))
            && !tool.submitting
        {
            if tool.has_any_changes() {
                tool.commit = true;
            } else {
                tool.choose(None);
            }
        }
    }

    pub(super) fn text_canvas(
        &mut self,
        ui: &mut egui::Ui,
        page: usize,
        info: &pdf_core::PageInfo,
        image: egui::Rect,
    ) {
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active) else {
            return;
        };
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        let Some(map) = PageMap::new(info, image) else {
            return;
        };
        let colors = palette(false);
        let outline = |alpha| {
            let [r, g, b, _] = colors.selection.to_array();
            egui::Color32::from_rgba_unmultiplied(r, g, b, alpha)
        };
        if let Some(settled) = tool
            .settling
            .as_ref()
            .filter(|draft| draft.tab == tab.id && draft.page == page)
        {
            show_finished(ui, &map, settled);
        }
        let Some(Ok(text)) = tab.blocks(page) else {
            return;
        };
        let enabled = ui.is_enabled() && !tool.submitting && !self.busy;
        let whole = ui.interact(
            image,
            egui::Id::new(("page-text", tab.id, page)),
            if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let at = |place: egui::Pos2| {
            text.blocks
                .iter()
                .filter(|block| {
                    block.lines.iter().any(|line| {
                        egui::Rect::from_points(&corners(&map, &line.quad))
                            .expand(2.0)
                            .contains(place)
                    }) || upright(&map, block) && area(&map, block).contains(place)
                })
                .min_by(|a, b| {
                    let size = |block| area(&map, block).area();
                    size(a).total_cmp(&size(b))
                })
        };
        let new_draft = |block: &TextBlock, cursor| Draft {
            tab: tab.id,
            revision: tab.status.revision,
            page,
            digest: text.digest,
            text: block.text(),
            block: block.clone(),
            style: TextStyle::default(),
            offset: [0.0; 2],
            cursor,
            focus: true,
        };
        let pointer = whole.hover_pos().filter(|_| enabled);
        let hovered = pointer.and_then(at);
        let chosen = tool
            .draft
            .as_ref()
            .filter(|draft| draft.tab == tab.id && draft.page == page)
            .map(|draft| draft.block.id);
        let painter = ui.painter();
        for block in &text.blocks {
            if chosen == Some(block.id) {
                continue;
            }
            let hot = hovered.is_some_and(|hovered| hovered.id == block.id);
            let stroke = match (block.editable, hot) {
                (true, true) => egui::Stroke::new(1.5, outline(255)),
                (true, false) => egui::Stroke::new(1.0, outline(64)),
                (false, true) => egui::Stroke::new(1.5, colors.danger),
                (false, false) => continue,
            };
            painter.rect_stroke(
                area(&map, block).expand(2.0),
                2.0,
                stroke,
                egui::StrokeKind::Outside,
            );
        }
        if let Some(block) = hovered {
            if block.editable {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                if let Some(reason) = &block.reason {
                    whole.clone().on_hover_text_at_pointer(reason);
                }
            }
        }
        if whole.clicked()
            && let Some(place) = whole.interact_pointer_pos()
        {
            let hit = at(place);
            if tool.has_any_changes() {
                tool.commit = true;
                tool.select = hit.and_then(|_| Some((tab.id, page, map.inverse(place, false)?)));
            } else {
                let locked = hit.filter(|block| !block.editable);
                tool.choose(
                    hit.filter(|block| block.editable)
                        .map(|block| new_draft(block, Some(place))),
                );
                tool.message = locked.and_then(|block| block.reason.clone());
            }
        }
        if enabled
            && tool.draft.is_none()
            && let Some((_, _, point)) = tool
                .select
                .take_if(|(id, wanted, _)| *id == tab.id && *wanted == page)
        {
            let place = map.point(point);
            if let Some(block) = at(place).filter(|block| block.editable) {
                tool.choose(Some(new_draft(block, Some(place))));
            }
        }
        let submitting = tool.submitting;
        let Some(draft) = tool
            .draft
            .as_mut()
            .filter(|draft| draft.tab == tab.id && draft.page == page)
        else {
            return;
        };
        if submitting {
            show_finished(ui, &map, draft);
            return;
        }
        draft_on_page(ui, &map, draft);
    }

    pub(super) fn text_tool_ui(&mut self, context: &egui::Context) {
        if self.text_tool.is_none() {
            return;
        }
        let blocked = self.close_target.is_some()
            || self.recovery.open
            || self.password_dialog.is_some()
            || !self.pending_saves.is_empty()
            || self.palette_open
            || self.shortcuts_open;
        if !blocked {
            let apply = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
            let (escape, enter) = context.input_mut(|input| {
                (
                    input.key_pressed(egui::Key::Escape),
                    input.consume_shortcut(&apply),
                )
            });
            if let Some(tool) = self.text_tool.as_mut().filter(|tool| !tool.submitting)
                && tool.draft.is_some()
            {
                if enter && tool.has_any_changes() {
                    tool.commit = true;
                } else if enter || escape && !egui::Popup::is_any_open(context) {
                    tool.choose(None);
                }
            }
        }
        self.text_step(context);
        self.text_panel(context, blocked);
    }

    fn text_panel(&mut self, context: &egui::Context, blocked: bool) {
        let busy = self.busy;
        let page = self.selected().map(|tab| {
            let state = match tab.blocks(tab.page) {
                None => Some("Reading the text of this page…".to_owned()),
                Some(Err(message)) => {
                    Some(format!("The text cannot be read. {}", plain(message)))
                }
                Some(Ok(text)) if text.blocks.is_empty() => Some(
                    "This page has no text. A scanned page is a picture, so its words cannot be edited.".to_owned(),
                ),
                Some(Ok(text)) if text.blocks.iter().all(|block| !block.editable) => {
                    text.blocks[0].reason.clone()
                }
                Some(Ok(_)) => None,
            };
            (tab.id, tab.status.revision, state)
        });
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        let mut open = true;
        let mut step = 0isize;
        let mut replace = false;
        crate::style::tool_panel(context, "Edit text")
            .open(&mut open)
            .show(context, |ui| {
                if blocked {
                    ui.disable();
                }
                let danger = ui.visuals().error_fg_color;
                let enabled = !tool.submitting && !busy;
                let mut act = None;
                crate::style::body(ui, |ui| {
                    if let Some(draft) = tool.draft.as_mut() {
                        ui.add_enabled_ui(enabled, |ui| look(ui, draft));
                        if let Some(message) = &tool.message {
                            ui.colored_label(danger, message);
                        }
                        ui.add_space(4.0);
                        act = actions(ui, draft, enabled);
                        ui.add_space(4.0);
                        ui.weak("Drag the border to move the text. Clear all the words to delete it.");
                    } else {
                        ui.label("Click a text on the page to change it.");
                        if let Some(message) = tool
                            .message
                            .as_ref()
                            .or(page.as_ref().and_then(|(_, _, state)| state.as_ref()))
                        {
                            ui.weak(message);
                        }
                    }
                    ui.horizontal(|ui| {
                        for (glyph, name, by) in [
                            (icons::CHEVRON_UP, "Previous text", -1),
                            (icons::CHEVRON_DOWN, "Next text", 1),
                        ] {
                            if icon_button(ui, glyph, name, enabled, false).clicked() {
                                step = by;
                            }
                        }
                        ui.weak("Go through the texts of the page");
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    replace = everywhere(ui, tool, busy);
                    ui.add_space(6.0);
                    crate::style::limits(ui, "Text below does not move when a paragraph grows. Lines drawn under words stay in place. A letter the original font does not have is written in a similar built-in font. Changing text is not redaction: use Redact text to remove private words for good.");
                });
                match act {
                    Some(Act::Apply) => tool.commit = true,
                    Some(Act::Cancel) => tool.choose(None),
                    Some(Act::Delete) => {
                        if let Some(draft) = tool.draft.as_mut() {
                            draft.text.clear();
                            draft.style = TextStyle::default();
                            draft.offset = [0.0; 2];
                        }
                        tool.commit = true;
                    }
                    None => {}
                }
            });
        if replace && let Some((id, revision, _)) = page {
            let request = tool.replacement.clone();
            tool.replacing = true;
            tool.outcome = None;
            tool.choose(None);
            let edit = Edit::ReplaceText { revision, request };
            if !self.send(Command::Edit { id, edit }, "Replacing the text…")
                && let Some(tool) = self.text_tool.as_mut()
            {
                tool.replacing = false;
            }
        }
        if step != 0 {
            self.step_text(step);
        }
        if !open {
            let waiting = self.text_tool.as_mut().is_some_and(|tool| {
                tool.commit = !tool.submitting && tool.has_any_changes();
                if tool.commit || tool.submitting {
                    tool.then = Some(Action::ContentText);
                    return true;
                }
                false
            });
            if !waiting {
                self.text_tool = None;
            }
        }
    }

    /// Select the next or previous text of the page without the mouse.
    fn step_text(&mut self, step: isize) {
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active) else {
            return;
        };
        let Some(tool) = self.text_tool.as_mut() else {
            return;
        };
        let current = tool.draft.as_ref().filter(|draft| draft.tab == tab.id);
        let page = current.map_or(tab.page, |draft| draft.page);
        let Some(Ok(text)) = tab.blocks(page) else {
            return;
        };
        let editable: Vec<&TextBlock> = text.blocks.iter().filter(|block| block.editable).collect();
        if editable.is_empty() {
            return;
        }
        let count = editable.len() as isize;
        let next = current
            .and_then(|draft| editable.iter().position(|block| block.id == draft.block.id))
            .map_or(if step > 0 { 0 } else { count - 1 }, |at| {
                (at as isize + step).rem_euclid(count)
            });
        let block = editable[next as usize];
        if tool.has_any_changes() {
            let line = &block.lines[0];
            let inside = [0, 1].map(|axis| (line.quad[0][axis] + line.quad[2][axis]) / 2.0);
            tool.commit = true;
            tool.select = Some((tab.id, page, inside));
            return;
        }
        tool.choose(Some(Draft {
            tab: tab.id,
            revision: tab.status.revision,
            page,
            digest: text.digest,
            text: block.text(),
            block: block.clone(),
            style: TextStyle::default(),
            offset: [0.0; 2],
            cursor: None,
            focus: true,
        }));
    }
}

/// The text field on the page, with a border that moves the text.
fn draft_on_page(ui: &mut egui::Ui, map: &PageMap, draft: &mut Draft) {
    let colors = palette(false);
    let level = upright(map, &draft.block);
    let shift = map.point(draft.offset) - map.point([0.0, 0.0]);
    let place = if level {
        setting(ui.ctx(), map, draft)
    } else {
        Setting {
            rect: area(map, &draft.block).translate(shift),
            ..setting(ui.ctx(), map, draft)
        }
    };
    let frame = place.rect.expand(EDGE - 3.0);
    let border = ui.interact(
        frame.expand(3.0),
        editor_id().with("border"),
        egui::Sense::drag(),
    );
    border.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Border that moves the text")
    });
    if border.hovered() || border.dragged() {
        ui.ctx().set_cursor_icon(if border.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if border.dragged() {
        let delta = border.drag_delta();
        let origin = map.point([0.0, 0.0]);
        for (axis, unit) in [[1.0, 0.0], [0.0, 1.0]].into_iter().enumerate() {
            let along = map.point(unit) - origin;
            let length = along.length_sq().max(f32::EPSILON);
            draft.offset[axis] += f64::from(delta.dot(along) / length);
        }
    }
    if !level {
        // Turned text is typed in the panel.
        ui.painter().rect_stroke(
            frame,
            2.0,
            egui::Stroke::new(1.5, colors.selection),
            egui::StrokeKind::Outside,
        );
        return;
    }
    cover(ui.painter(), map, draft);
    ui.painter().rect(
        frame,
        2.0,
        draft.paper(),
        egui::Stroke::new(1.5, colors.selection),
        egui::StrokeKind::Outside,
    );
    let id = editor_id();
    // The click that chose the text would take the focus away again.
    if draft.focus && ui.input(|input| input.pointer.any_click()) {
        ui.ctx().request_repaint();
    } else if std::mem::take(&mut draft.focus) {
        ui.memory_mut(|memory| memory.request_focus(id));
        let cursor = draft
            .cursor
            .take()
            .map_or(egui::text::CCursor::new(draft.text.chars().count()), |at| {
                place.galley.cursor_from_pos(at - place.rect.min)
            });
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
        egui::TextEdit::store_state(ui.ctx(), id, state);
    }
    let format = place.format.clone();
    let (align, widest) = (place.align, place.widest);
    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
        let mut job = job(text.as_str(), &format, widest);
        job.halign = align;
        ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
    };
    let ink = draft.ink();
    ui.scope_builder(egui::UiBuilder::new().max_rect(place.rect), |ui| {
        ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.5, ink);
        ui.visuals_mut().selection.bg_fill = palette(false).tint;
        let response = ui.add(
            egui::TextEdit::multiline(&mut draft.text)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_rows(1)
                .desired_width(place.rect.width())
                .horizontal_align(align)
                .layouter(&mut layouter),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Text on the page")
        });
    });
}

enum Act {
    Apply,
    Cancel,
    Delete,
}

fn actions(ui: &mut egui::Ui, draft: &Draft, enabled: bool) -> Option<Act> {
    let mut act = None;
    ui.horizontal(|ui| {
        let dark = ui.visuals().dark_mode;
        let apply = ui
            .add_enabled(
                enabled && draft.changed(),
                crate::style::primary("Apply", dark),
            )
            .on_hover_text(ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::Enter,
            )));
        if apply.clicked() {
            act = Some(Act::Apply);
        }
        if ui
            .add_enabled(enabled, egui::Button::new("Cancel"))
            .clicked()
        {
            act = Some(Act::Cancel);
        }
        if icon_button(ui, icons::TRASH_2, "Delete this text", enabled, false).clicked() {
            act = Some(Act::Delete);
        }
    });
    act
}

/// Font, size, color and place of the selected text.
fn look(ui: &mut egui::Ui, draft: &mut Draft) {
    let block = &draft.block;
    if !draft_is_level(block) {
        crate::style::field(ui, "Text", |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut draft.text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .margin(crate::style::FIELD),
            )
        });
    }
    ui.label(egui::RichText::new("Font").weak());
    let name = |family: Option<Family>| match family {
        None if block.font.is_empty() => "Original font".to_owned(),
        None => format!("Original ({})", block.font),
        Some(Family::Sans) => "Sans, like Arial".to_owned(),
        Some(Family::Serif) => "Serif, like Times".to_owned(),
        Some(Family::Mono) => "Mono, like Courier".to_owned(),
    };
    let mut family = draft.style.family;
    egui::ComboBox::from_id_salt("page-text-family")
        .selected_text(name(family))
        .width(ui.available_width())
        .truncate()
        .show_ui(ui, |ui| {
            for choice in [
                None,
                Some(Family::Sans),
                Some(Family::Serif),
                Some(Family::Mono),
            ] {
                ui.selectable_value(&mut family, choice, name(choice));
            }
        });
    let mut size = draft.style.size.unwrap_or(block.size);
    let mut rgb = draft.style.color.or(block.color).unwrap_or_default();
    let mut bold = draft.style.bold.unwrap_or(block.bold);
    let mut italic = draft.style.italic.unwrap_or(block.italic);
    ui.horizontal(|ui| {
        let label = ui.label(egui::RichText::new("Size").weak());
        let value = egui::DragValue::new(&mut size)
            .speed(0.25)
            .range(1.0..=1000.0)
            .max_decimals(2)
            .suffix(" pt");
        if ui.add(value).labelled_by(label.id).changed() {
            draft.style.size = Some(size).filter(|size| (size - block.size).abs() > 0.001);
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Color").weak());
        if ui.color_edit_button_rgb(&mut rgb).changed() {
            draft.style.color = Some(rgb).filter(|rgb| Some(*rgb) != block.color);
        }
        ui.add_space(6.0);
        if ui.selectable_label(bold, "Bold").clicked() {
            bold = !bold;
            draft.style.bold = Some(bold).filter(|bold| *bold != block.bold);
        }
        if ui.selectable_label(italic, "Italic").clicked() {
            italic = !italic;
            draft.style.italic = Some(italic).filter(|italic| *italic != block.italic);
        }
    });
    draft.style.family = family;
    egui::CollapsingHeader::new("Move by exact distance")
        .id_salt("page-text-move")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (name, value) in ["Right", "Up"].into_iter().zip(&mut draft.offset) {
                    let label = ui.label(name);
                    ui.add(
                        egui::DragValue::new(value)
                            .speed(0.25)
                            .max_decimals(2)
                            .suffix(" pt"),
                    )
                    .labelled_by(label.id);
                }
            });
        });
}

/// Whether a text can be typed on the page of an unturned document.
fn draft_is_level(block: &TextBlock) -> bool {
    block.lines.iter().all(|line| {
        let [start, end, top, _] = line.quad;
        end[0] > start[0]
            && (end[1] - start[1]).abs() < (end[0] - start[0]) * 0.02 + 0.5
            && top[1] > end[1]
    })
}

/// Find and replace in the whole document. Returns whether to start.
fn everywhere(ui: &mut egui::Ui, tool: &mut Tool, busy: bool) -> bool {
    ui.label(egui::RichText::new("Replace in the whole document").font(crate::style::medium(14.0)));
    let request = &mut tool.replacement;
    let enabled = !busy && !tool.replacing;
    let mut start = false;
    ui.add_enabled_ui(enabled, |ui| {
        for (name, value) in [
            ("Find", &mut request.find),
            ("Replace with", &mut request.replace),
        ] {
            crate::style::field(ui, name, |ui| {
                ui.add(
                    egui::TextEdit::singleline(value)
                        .desired_width(f32::INFINITY)
                        .margin(crate::style::FIELD)
                        .id_salt(("replace", name)),
                )
            });
        }
        ui.checkbox(&mut request.match_case, "Match case");
        ui.checkbox(&mut request.whole_words, "Whole words only");
        let ready = !request.find.trim().is_empty() && request.find != request.replace;
        start = ui
            .add_enabled(ready, egui::Button::new("Replace all"))
            .clicked();
    });
    if tool.replacing {
        ui.weak("Replacing…");
    } else if let Some(outcome) = &tool.outcome {
        ui.label(outcome);
    }
    start
}
