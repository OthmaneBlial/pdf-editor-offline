//! Words selected on the page: copy, highlight, underline or strike them out.

use super::{Action, EditorApp, text_overlay::placement::PageMap};
use crate::icons;
use crate::worker::{Command, Edit};
use eframe::egui;
use pdf_core::NoteKind;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// Highlighter ink and the darker line color that goes with it.
const COLORS: [(&str, [f32; 3], [f32; 3]); 4] = [
    ("Yellow", [1.0, 0.88, 0.25], [0.8, 0.1, 0.1]),
    ("Green", [0.6, 0.92, 0.55], [0.08, 0.5, 0.2]),
    ("Blue", [0.6, 0.82, 1.0], [0.1, 0.3, 0.85]),
    ("Pink", [1.0, 0.68, 0.85], [0.75, 0.12, 0.5]),
];

#[derive(Default)]
pub(super) struct State {
    selection: Option<Selection>,
    /// Marks words as soon as they are selected.
    pub(super) marker: Option<NoteKind>,
    color: usize,
    dragging: bool,
    found: Option<Found>,
    /// Page whose first search result should come into view.
    pub(super) reveal: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct Selection {
    tab: u64,
    revision: u64,
    page: usize,
    /// Gaps between glyphs: where the selection began and where it is now.
    anchor: usize,
    head: usize,
}

impl Selection {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

type Quad = [[f32; 2]; 4];

/// Search results on the pages in view, kept until the search or document changes.
struct Found {
    key: (u64, u64, String, bool),
    pages: std::collections::BTreeMap<usize, Vec<Quad>>,
}

pub(super) fn verb(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Underline => "underline",
        NoteKind::StrikeOut => "strike out",
        _ => "highlight",
    }
}

fn fill(ui: &egui::Ui, map: &PageMap, quads: &[Quad], color: egui::Color32) {
    for quad in quads {
        let corners = quad.map(|[x, y]| map.point([f64::from(x), f64::from(y)]));
        ui.painter().add(egui::Shape::convex_polygon(
            corners.to_vec(),
            color,
            egui::Stroke::NONE,
        ));
    }
}

fn translucent(color: egui::Color32, alpha: u8) -> egui::Color32 {
    let [r, g, b, _] = color.to_array();
    egui::Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

impl EditorApp {
    /// The selection, while its page still reads the same.
    fn chosen(&self) -> Option<Selection> {
        let tab = self.selected()?;
        self.words.selection.filter(|selection| {
            selection.tab == tab.id
                && selection.revision == tab.status.revision
                && !selection.range().is_empty()
        })
    }

    pub(super) fn has_words(&self) -> bool {
        self.chosen().is_some()
    }

    pub(super) fn selected_words(&self) -> Option<String> {
        let selection = self.chosen()?;
        let layout = self.selected()?.layout(selection.page)?.as_ref().ok()?;
        Some(layout.words(selection.range()))
    }

    /// Boxes around the selected words.
    pub(super) fn selected_areas(&self) -> Vec<pdf_convert::Area> {
        let Some(selection) = self.chosen() else {
            return Vec::new();
        };
        let Some(Ok(layout)) = self.selected().and_then(|tab| tab.layout(selection.page)) else {
            return Vec::new();
        };
        layout
            .quads(selection.range())
            .iter()
            .map(|quad| pdf_convert::Area {
                page: selection.page as u32 + 1,
                rectangle: pdf_convert::bounds(quad),
            })
            .collect()
    }

    /// Mark the selected words, or switch the marker on or off without a selection.
    pub(super) fn mark(&mut self, kind: NoteKind) {
        if !self.has_words() {
            self.words.marker = (self.words.marker != Some(kind)).then_some(kind);
            if self.words.marker.is_some() {
                self.message = format!(
                    "Drag over the words to {}. Press Esc when you are done.",
                    verb(kind)
                );
            }
            return;
        }
        let Some(selection) = self.chosen() else {
            return;
        };
        let Some(Ok(layout)) = self.selected().and_then(|tab| tab.layout(selection.page)) else {
            return;
        };
        let quads = layout.quads(selection.range());
        if quads.is_empty() {
            self.words.selection = None;
            return;
        }
        let (_, ink, line) = COLORS[self.words.color.min(COLORS.len() - 1)];
        let markup = pdf_core::Markup {
            page: selection.page as u32 + 1,
            kind,
            quads,
            color: if kind == NoteKind::Highlight {
                ink
            } else {
                line
            },
            contents: String::new(),
            author: String::new(),
        };
        if self.send(
            Command::Edit {
                id: selection.tab,
                edit: Edit::Markup {
                    revision: selection.revision,
                    markup,
                },
            },
            "Marking the words…",
        ) {
            self.words.selection = None;
        }
    }

    fn drop_words(&mut self) {
        self.words.selection = None;
        self.words.marker = None;
        self.words.dragging = false;
    }

    /// Copy, select everything and Escape, unless a text field has the keyboard.
    pub(super) fn selection_keys(&mut self, context: &egui::Context) {
        if self.tool_open()
            || self.palette_open
            || self.close_target.is_some()
            || context.egui_wants_keyboard_input()
        {
            return;
        }
        let (copy, all, escape) = context.input_mut(|input| {
            (
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy)),
                input.consume_key(egui::Modifiers::COMMAND, egui::Key::A),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if copy {
            self.copy_words(context);
        }
        if all
            && let Some(tab) = self.selected()
            && let Some(Ok(layout)) = tab.layout(tab.page)
        {
            self.words.selection = Some(Selection {
                tab: tab.id,
                revision: tab.status.revision,
                page: tab.page,
                anchor: 0,
                head: layout.glyphs.len(),
            });
        }
        if escape {
            self.drop_words();
        }
    }

    fn copy_words(&mut self, context: &egui::Context) {
        if let Some(words) = self.selected_words() {
            context.copy_text(words);
            self.message = "Text copied.".into();
        }
    }

    /// Search results and the selection on one page.
    pub(super) fn selection_canvas(
        &mut self,
        ui: &mut egui::Ui,
        page: usize,
        info: &pdf_core::PageInfo,
        image: egui::Rect,
    ) {
        let Some(map) = PageMap::new(info, image) else {
            return;
        };
        self.show_found(ui, page, &map);
        if self.tool_open() {
            self.drop_words();
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active) else {
            return;
        };
        let Some(Ok(layout)) = tab.layout(page) else {
            return;
        };
        if layout.glyphs.is_empty() || !ui.is_enabled() {
            return;
        }
        let response = ui.interact(
            image,
            egui::Id::new(("page-words", tab.id, page)),
            egui::Sense::click_and_drag(),
        );
        let place = |at: egui::Pos2| map.inverse(at, false).map(|[x, y]| [x as f32, y as f32]);
        if response
            .hover_pos()
            .and_then(place)
            .is_some_and(|at| self.words.marker.is_some() || layout.touches(at))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let primary = egui::PointerButton::Primary;
        let pointer = response.interact_pointer_pos().and_then(place);
        let select = |range: Range<usize>| Selection {
            tab: tab.id,
            revision: tab.status.revision,
            page,
            anchor: range.start,
            head: range.end,
        };
        let mut finished = false;
        if response.drag_started_by(primary) {
            let origin = ui
                .input(|input| input.pointer.press_origin())
                .and_then(place);
            if let Some(start) = origin.and_then(|at| layout.caret(at)) {
                self.words.selection = Some(select(start..start));
                self.words.dragging = true;
            }
        }
        if self.words.dragging && response.dragged_by(primary) {
            if let Some(head) = pointer.and_then(|at| layout.caret(at))
                && let Some(selection) = self
                    .words
                    .selection
                    .as_mut()
                    .filter(|selection| selection.page == page)
            {
                selection.head = head;
            }
        } else if self.words.dragging && response.drag_stopped_by(primary) {
            self.words.dragging = false;
            finished = true;
        } else if let Some(caret) = pointer.and_then(|at| layout.caret(at)) {
            if response.triple_clicked() {
                self.words.selection = Some(select(layout.line(caret)));
                finished = true;
            } else if response.double_clicked() {
                self.words.selection = Some(select(layout.word(caret)));
                finished = true;
            } else if response.clicked() {
                let extend = ui.input(|input| input.modifiers.shift);
                match self.words.selection.as_mut() {
                    Some(old) if extend && old.page == page => old.head = caret,
                    _ => self.words.selection = Some(select(caret..caret)),
                }
            }
        }
        let quads = self
            .chosen()
            .filter(|selection| selection.page == page)
            .map(|selection| layout.quads(selection.range()));
        if let Some(quads) = &quads {
            let color = crate::style::palette(false).selection;
            fill(ui, &map, quads, translucent(color, 80));
        }
        if finished && let Some(kind) = self.words.marker {
            // A marker takes whole words, so it need not be aimed exactly.
            if let Some(selection) = self.chosen() {
                let range = selection.range();
                self.words.selection = Some(select(
                    layout.word(range.start).start.min(range.start)
                        ..layout.word(range.end - 1).end.max(range.end),
                ));
            }
            self.mark(kind);
        } else if let Some(quads) = quads
            && !self.words.dragging
        {
            self.selection_bar(ui, &map, &quads);
        }
    }

    /// What can be done with the words, right beside them.
    fn selection_bar(&mut self, ui: &egui::Ui, map: &PageMap, quads: &[Quad]) {
        let area = egui::Rect::from_points(
            &quads
                .iter()
                .flatten()
                .map(|[x, y]| map.point([f64::from(*x), f64::from(*y)]))
                .collect::<Vec<_>>(),
        );
        let clip = ui.clip_rect();
        if !clip.intersects(area) {
            return;
        }
        const HEIGHT: f32 = 44.0;
        let below = area.bottom() + 8.0;
        let top = if below + HEIGHT < clip.bottom() {
            below
        } else {
            (area.top() - HEIGHT - 8.0).max(clip.top() + 8.0)
        };
        let editable = self.available(Action::Mark(NoteKind::Highlight));
        let mut chosen = None;
        let mut copy = false;
        egui::Area::new(egui::Id::new("selection-bar"))
            .order(egui::Order::Middle)
            .constrain_to(clip.shrink(4.0))
            .fixed_pos(egui::pos2(area.left(), top))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        copy = crate::style::icon_button(ui, icons::COPY, "Copy", true, false)
                            .clicked();
                        ui.separator();
                        for (glyph, name, kind) in [
                            (icons::HIGHLIGHTER, "Highlight", NoteKind::Highlight),
                            (icons::UNDERLINE, "Underline", NoteKind::Underline),
                            (icons::STRIKETHROUGH, "Strike out", NoteKind::StrikeOut),
                        ] {
                            if crate::style::icon_button(ui, glyph, name, editable, false).clicked()
                            {
                                chosen = Some(kind);
                            }
                        }
                        ui.separator();
                        ui.add_enabled_ui(editable, |ui| {
                            for (index, (name, ink, _)) in COLORS.iter().enumerate() {
                                self.color_dot(ui, index, name, *ink);
                            }
                        });
                    });
                });
            });
        if copy {
            self.copy_words(ui.ctx());
        }
        if let Some(kind) = chosen {
            self.mark(kind);
        }
    }

    fn color_dot(&mut self, ui: &mut egui::Ui, index: usize, name: &str, ink: [f32; 3]) {
        let current = self.words.color == index;
        let (area, response) = ui.allocate_exact_size(egui::vec2(24.0, 30.0), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::RadioButton,
                ui.is_enabled(),
                current,
                name,
            )
        });
        let colors = crate::style::palette(ui.visuals().dark_mode);
        let painter = ui.painter();
        painter.circle_filled(area.center(), 8.0, crate::color::screen(ink));
        if current || response.has_focus() {
            painter.circle_stroke(
                area.center(),
                10.5,
                egui::Stroke::new(2.0, colors.selection),
            );
        }
        if response.on_hover_text(name).clicked() {
            self.words.color = index;
        }
    }

    /// Search results are shown on the page itself.
    fn show_found(&mut self, ui: &egui::Ui, page: usize, map: &PageMap) {
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active) else {
            return;
        };
        if tab.search.key.is_none() || tab.search.query.is_empty() {
            self.words.found = None;
            return;
        }
        let Some(Ok(layout)) = tab.layout(page) else {
            return;
        };
        let key = (
            tab.id,
            tab.status.revision,
            tab.search.query.clone(),
            tab.search.query_case,
        );
        let found = match &mut self.words.found {
            Some(found) if found.key == key => found,
            slot => slot.insert(Found {
                key,
                pages: Default::default(),
            }),
        };
        let quads = found.pages.entry(page).or_insert_with(|| {
            layout
                .find(&tab.search.query, tab.search.query_case)
                .into_iter()
                .flat_map(|range| layout.quads(range))
                .collect()
        });
        let color = egui::Color32::from_rgba_unmultiplied(255, 200, 0, 110);
        fill(ui, map, quads, color);
        if self.words.reveal == Some(page) {
            self.words.reveal = None;
            if let Some([x, y]) = quads.first().map(|quad| quad[3])
                && let Some(tab) = self.tabs.iter_mut().find(|tab| Some(tab.id) == self.active)
            {
                let at = map.point([f64::from(x), f64::from(y)]);
                tab.anchor = Some(crate::state::Anchor {
                    page,
                    fraction: map.share(at),
                    at: egui::vec2(f32::NAN, ui.clip_rect().height() / 3.0),
                });
            }
        }
    }
}
