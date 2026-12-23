use super::EditorApp;
use crate::{
    state::FormsReadKey,
    worker::{Command, Edit},
};
use eframe::egui;
use pdf_core::{NumberPosition, PageNumbering, TextAlignment, Watermark};
use std::path::PathBuf;
pub(super) struct Dialog {
    pub key: FormsReadKey,
    range: String,
    first_number: String,
    pub request: PageNumbering,
    /// The panel makes a watermark instead of a header or footer.
    marking: bool,
    mark: Watermark,
    mark_font: Option<PathBuf>,
    font_file: Option<PathBuf>,
    initial: String,
    pub submitting: bool,
    pub stale: bool,
    pub error: Option<String>,
}
impl Dialog {
    pub fn has_changes(&self) -> bool {
        self.settings() != self.initial
    }
    fn settings(&self) -> String {
        format!(
            "{} {} {:?} {:?} {:?} {:?}",
            self.range, self.first_number, self.request, self.font_file, self.mark, self.mark_font
        )
    }
    fn selected(&self, count: usize) -> Result<Vec<u32>, String> {
        if self.range.len() > 8192 {
            return Err("Page range exceeds 8 KiB.".into());
        }
        let mut pages =
            pdf_core::selection::parse_unique(&self.range, count).map_err(|e| e.to_string())?;
        pages.sort_unstable();
        if self.marking {
            return Ok(pages);
        }
        self.first_number
            .parse::<u64>()
            .map_err(|_| "First number must be an unsigned integer".to_string())?
            .checked_add(pages.len() as u64 - 1)
            .ok_or("Number sequence overflows")?;
        Ok(pages)
    }
}
/// Words offered with one click.
const MARKS: [&str; 4] = ["DRAFT", "CONFIDENTIAL", "COPY", "APPROVED"];

impl EditorApp {
    pub(super) fn open_watermark(&mut self) {
        self.open_numbering();
        if let Some(dialog) = &mut self.numbering_dialog {
            dialog.marking = true;
        }
    }

    pub(super) fn open_numbering(&mut self) {
        if self.busy || !self.pending_saves.is_empty() || self.has_page_content_dialog() {
            return;
        }
        let Some(tab) = self.selected().filter(|t| t.editable()) else {
            return;
        };
        let (id, revision, count) = (tab.id, tab.status.revision, tab.status.info.page_count);
        let Some(generation) = self.forms_generation.checked_add(1) else {
            self.message = "Draft counter exhausted".into();
            return;
        };
        self.forms_generation = generation;
        let mut dialog = Dialog {
            key: FormsReadKey {
                tab: id,
                revision,
                generation,
            },
            range: format!("1-{count}"),
            first_number: "1".into(),
            request: PageNumbering {
                pages: Vec::new(),
                start: 1,
                position: NumberPosition::Footer,
                margin: 18.0,
                height: 24.0,
                size: 12.0,
                color: [0.0; 3],
                alignment: TextAlignment::Center,
                text: "{page}".into(),
            },
            marking: false,
            mark: Watermark {
                pages: Vec::new(),
                text: MARKS[0].into(),
                angle: 45.0,
                opacity: 0.2,
                size: None,
                color: [0.4; 3],
                behind: false,
            },
            mark_font: Some(crate::fonts::page_font(pdf_fonts::Face {
                family: pdf_fonts::Family::Sans,
                bold: true,
                italic: false,
            })),
            font_file: Some(crate::fonts::built_in()),
            initial: String::new(),
            submitting: false,
            stale: false,
            error: None,
        };
        dialog.initial = dialog.settings();
        self.numbering_dialog = Some(dialog);
    }
    fn numbering_current(&self) -> bool {
        self.numbering_dialog.as_ref().is_some_and(|d| {
            !d.stale
                && self.active == Some(d.key.tab)
                && self.tabs.iter().any(|t| {
                    t.id == d.key.tab && t.status.revision == d.key.revision && t.editable()
                })
        })
    }
    fn apply_numbering(&mut self) -> bool {
        if self.busy || !self.pending_saves.is_empty() || !self.numbering_current() {
            return false;
        }
        let Some(d) = self.numbering_dialog.as_ref().filter(|d| !d.submitting) else {
            return false;
        };
        let Some(tab) = self.selected() else {
            return false;
        };
        let Ok(pages) = d.selected(tab.status.info.page_count) else {
            return false;
        };
        let page = tab.page as u32 + 1;
        if d.marking {
            let Some(font_file) = d.mark_font.clone() else {
                return false;
            };
            let edit = Edit::Watermark {
                key: d.key,
                watermark: Watermark {
                    pages,
                    ..d.mark.clone()
                },
                page,
                font_file,
            };
            let id = d.key.tab;
            return self.submit_numbering(id, edit, "Adding the watermark…");
        }
        let Some(font_file) = d.font_file.clone() else {
            return false;
        };
        let mut numbering = d.request.clone();
        numbering.pages = pages;
        let Ok(start) = d.first_number.parse::<u64>() else {
            return false;
        };
        numbering.start = start;
        let edit = Edit::PageNumbers {
            key: d.key,
            numbering,
            page,
            font_file,
        };
        let id = d.key.tab;
        self.submit_numbering(id, edit, "Adding the text…")
    }
    fn submit_numbering(&mut self, id: u64, edit: Edit, message: &str) -> bool {
        if !self.send(Command::Edit { id, edit }, message) {
            return false;
        }
        if let Some(d) = self.numbering_dialog.as_mut() {
            d.submitting = true;
            d.error = None;
        }
        true
    }
    pub(super) fn numbering_dialog_ui(&mut self, context: &egui::Context) {
        if self.close_target.is_some() {
            return;
        }
        if !self.numbering_current()
            && let Some(d) = self.numbering_dialog.as_mut()
        {
            d.stale = true;
        }
        let count = self
            .selected()
            .map(|t| t.status.info.page_count)
            .unwrap_or(0);
        let Some(d) = self.numbering_dialog.as_mut() else {
            return;
        };
        let enabled = !self.busy && !d.stale && !d.submitting;
        let mut apply = false;
        let mut discard = false;
        crate::style::tool_panel(context, "Header, footer, watermark").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
            if d.stale {
                ui.colored_label(danger, "The document changed. Close this panel and start again.");
            }
            ui.add_enabled_ui(enabled, |ui| {
                crate::style::field(ui, "Pages, such as 1-3, 5", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut d.range)
                            .char_limit(8192)
                            .desired_width(f32::INFINITY).margin(crate::style::FIELD),
                    )
                });
                ui.horizontal(|ui| {
                    for (name, position) in
                        [("Header", NumberPosition::Header), ("Footer", NumberPosition::Footer)]
                    {
                        let chosen = !d.marking && d.request.position == position;
                        if ui.selectable_label(chosen, name).clicked() {
                            d.marking = false;
                            d.request.position = position;
                        }
                    }
                    if ui.selectable_label(d.marking, "Watermark").clicked() {
                        d.marking = true;
                    }
                });
                ui.add_space(6.0);
                if d.marking {
                    mark_ui(ui, &mut d.mark, &mut d.mark_font);
                    return;
                }
                crate::style::field(ui, "Text", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut d.request.text)
                            .char_limit(1000)
                            .desired_width(f32::INFINITY)
                            .margin(crate::style::FIELD),
                    )
                });
                ui.horizontal(|ui| {
                    for (name, part) in [("+ Page number", "{page}"), ("+ Last page", "{pages}")] {
                        if ui.button(name).clicked() {
                            if !d.request.text.is_empty() && !d.request.text.ends_with(' ') {
                                d.request.text.push(' ');
                            }
                            d.request.text.push_str(part);
                        }
                    }
                });
                crate::style::field(ui, "First number", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut d.first_number)
                            .char_limit(20)
                            .desired_width(120.0).margin(crate::style::FIELD),
                    )
                });
                crate::style::alignment(ui, &mut d.request.alignment);
                ui.label(egui::RichText::new("Font").weak());
                crate::style::font_picker(ui, &mut d.font_file, &["ttf", "otf"]);
                egui::Grid::new("numbering-style").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    for (name, value) in [
                        ("Size", &mut d.request.size),
                        ("Distance from the edge", &mut d.request.margin),
                        ("Line height", &mut d.request.height),
                    ] {
                        let label = ui.label(egui::RichText::new(name).weak());
                        ui.add(egui::DragValue::new(value).speed(0.5).suffix(" pt"))
                            .labelled_by(label.id);
                        ui.end_row();
                    }
                    ui.label(egui::RichText::new("Color").weak());
                    let mut rgb = d.request.color.map(|v| v as f32);
                    if crate::color::button(ui, "Color", &mut rgb) {
                        d.request.color = rgb.map(f64::from);
                    }
                    ui.end_row();
                });
            });
            match d.selected(count) {
                Ok(pages) if d.marking || !d.request.text.contains("{page") => {
                    ui.label(crate::style::count(pages.len(), "page"));
                }
                Ok(pages) => {
                    let first = d.first_number.parse::<u64>().unwrap_or(0);
                    let last = first.saturating_add(pages.len() as u64).saturating_sub(1);
                    ui.label(if pages.len() == 1 {
                        format!("1 page, numbered {first}")
                    } else {
                        format!("{} pages, numbered {first} to {last}", pages.len())
                    });
                }
                Err(error) => {
                    ui.colored_label(danger, error);
                }
            }
            crate::style::limits(ui, "The text is added to the page content, so it cannot be switched off later, except with Undo. If it does not fit on one page, no page is changed. Other pages keep their look.");
            if let Some(error) = &d.error {
                ui.colored_label(danger, error);
            }
            });
            ui.horizontal_wrapped(|ui| {
                apply = ui
                    .add_enabled(
                        enabled
                            && if d.marking {
                                d.mark_font.is_some() && !d.mark.text.trim().is_empty()
                            } else {
                                d.font_file.is_some() && !d.request.text.trim().is_empty()
                            }
                            && d.selected(count).is_ok(),
                        crate::style::primary(
                            if d.marking { "Add watermark" } else { "Add to pages" },
                            ui.visuals().dark_mode,
                        ),
                    )
                    .clicked();
                discard = ui
                    .add_enabled(!d.submitting, egui::Button::new("Cancel"))
                    .clicked();
            });
        });
        if discard {
            self.numbering_dialog = None;
        } else if apply {
            self.apply_numbering();
        }
    }
}

fn mark_ui(ui: &mut egui::Ui, mark: &mut Watermark, font: &mut Option<PathBuf>) {
    crate::style::field(ui, "Text", |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut mark.text)
                .char_limit(1000)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .margin(crate::style::FIELD),
        )
    });
    ui.horizontal_wrapped(|ui| {
        for word in MARKS {
            if ui.button(word).clicked() {
                mark.text = word.into();
            }
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut mark.angle, 45.0, "Diagonal");
        ui.selectable_value(&mut mark.angle, 0.0, "Level");
    });
    ui.checkbox(&mut mark.behind, "Behind the page content");
    ui.label(egui::RichText::new("Font").weak());
    crate::style::font_picker(ui, font, &["ttf", "otf"]);
    let mut fills = mark.size.is_none();
    if ui.checkbox(&mut fills, "Fill the page").changed() {
        mark.size = (!fills).then_some(60.0);
    }
    egui::Grid::new("mark-style")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            if let Some(size) = &mut mark.size {
                let label = ui.label(egui::RichText::new("Size").weak());
                ui.add(egui::DragValue::new(size).range(4.0..=1000.0).suffix(" pt"))
                    .labelled_by(label.id);
                ui.end_row();
            }
            let label = ui.label(egui::RichText::new("Strength").weak());
            let mut percent = mark.opacity * 100.0;
            if ui
                .add(
                    egui::Slider::new(&mut percent, 5.0..=100.0)
                        .suffix(" %")
                        .max_decimals(0),
                )
                .labelled_by(label.id)
                .changed()
            {
                mark.opacity = percent / 100.0;
            }
            ui.end_row();
            ui.label(egui::RichText::new("Color").weak());
            let mut rgb = mark.color.map(|value| value as f32);
            if crate::color::button(ui, "Color", &mut rgb) {
                mark.color = rgb.map(f64::from);
            }
            ui.end_row();
        });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    fn app(ctx: &egui::Context) -> EditorApp {
        let mut app = super::super::text_overlay::tests::app(ctx);
        app.overlay_dialog = None;
        app.open_numbering();
        app
    }
    fn draw(
        app: &mut EditorApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 420.0),
                )),
                events,
                ..Default::default()
            },
            |_| app.numbering_dialog_ui(ctx),
        );
        out.textures_delta.clear();
        out
    }
    fn click(app: &mut EditorApp, ctx: &egui::Context, label: &str) {
        let out = draw(app, ctx, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t)
                    if t.galley.text() == label
                        && s.clip_rect
                            .contains_rect(t.galley.rect.translate(t.pos.to_vec2())) =>
                {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("visible labeled button");
        draw(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        draw(
            app,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    #[test]
    fn stale_numbering_draft_is_retained_readonly_and_protects_quit() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        assert!(!app.has_tab_draft(1), "an untouched panel holds no draft");
        app.numbering_dialog.as_mut().unwrap().first_number = "42".into();
        app.tabs[0].status.revision += 1;
        draw(&mut app, &ctx, vec![]);
        assert!(app.numbering_dialog.as_ref().unwrap().stale);
        assert_eq!(app.numbering_dialog.as_ref().unwrap().first_number, "42");
        assert!(!app.apply_numbering());
        assert!(app.needs_exit_guard());
        assert!(app.has_tab_draft(1));
        click(&mut app, &ctx, "Cancel");
        assert!(app.numbering_dialog.is_none());
        assert!(!app.needs_exit_guard());
    }
    #[test]
    fn numbering_controls_and_footer_are_reachable_and_canvas_dialogs_cannot_overlap() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        draw(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, "Header");
        assert_eq!(
            app.numbering_dialog.as_ref().unwrap().request.position,
            NumberPosition::Header
        );
        app.open_text_overlay();
        app.open_vector();
        app.open_image_overlay();
        app.open_text_tool();
        assert!(
            app.overlay_dialog.is_none()
                && app.vector_dialog.is_none()
                && app.image_dialog.is_none()
                && app.text_tool.is_none()
        );
        app.numbering_dialog.as_mut().unwrap().font_file = None;
        assert!(!app.apply_numbering());
        click(&mut app, &ctx, "Cancel");
        assert!(app.numbering_dialog.is_none());
    }
    #[test]
    fn headers_and_watermarks_reach_the_pages() {
        use super::super::robot::Robot;
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.open_numbering();
        robot.step(vec![]);
        robot.click_label("Header");
        robot.click_label("+ Last page");
        assert_eq!(
            robot.app.numbering_dialog.as_ref().unwrap().request.text,
            "{page} {pages}"
        );
        robot.click_label("Add to pages");
        robot.wait("the header", |app| {
            !app.busy && app.numbering_dialog.is_none()
        });
        robot.app.open_watermark();
        robot.step(vec![]);
        robot.click_label("CONFIDENTIAL");
        robot.click_label("Behind the page content");
        robot.click_label("Add watermark");
        robot.wait("the watermark", |app| {
            !app.busy && app.numbering_dialog.is_none()
        });
        let tab = robot.app.selected().unwrap();
        assert_eq!(tab.status.revision, 2);
        assert!(tab.status.can_undo);
    }

    #[test]
    fn selection_errors_and_readonly_pending_wrong_tab_do_not_dispatch() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let d = app.numbering_dialog.as_mut().unwrap();
        d.range = "1,1".into();
        assert!(d.selected(1).is_err());
        d.range = "1".into();
        d.font_file = Some("font.ttf".into());
        d.first_number = u64::MAX.to_string();
        assert!(d.selected(2).is_ok());
        d.range = "1-2".into();
        assert!(d.selected(2).is_err());
        d.range = "1".into();
        app.tabs[0].status.info.signature_fields = 1;
        assert!(!app.apply_numbering());
        app.tabs[0].status.info.signature_fields = 0;
        app.active = Some(99);
        assert!(!app.apply_numbering());
        app.active = Some(1);
        app.pending_saves.insert(
            1,
            super::super::recovery::PendingSave::new(
                "pending.pdf".into(),
                "Recorded attempt".into(),
            ),
        );
        assert!(!app.apply_numbering());
        assert!(!app.busy);
    }
}
