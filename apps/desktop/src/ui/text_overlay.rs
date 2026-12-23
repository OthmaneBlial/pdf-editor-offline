use super::EditorApp;
use crate::{
    state::FormsReadKey,
    worker::{Command, Edit},
};
use eframe::egui;
use pdf_core::{TextAlignment, TextOverlay};
use std::path::PathBuf;
pub(super) mod placement;

pub(super) struct Dialog {
    pub key: FormsReadKey,
    pub request: TextOverlay,
    visual_signature: bool,
    initial_rectangle: [f64; 4],
    bounds: [f64; 4],
    font_file: Option<PathBuf>,
    pub submitting: bool,
    pub stale: bool,
    pub error: Option<String>,
    focus: bool,
    snap: bool,
    gesture: Option<placement::Gesture>,
}
fn default_font() -> PathBuf {
    crate::fonts::page_font(pdf_fonts::Face::default())
}

impl Dialog {
    pub fn has_changes(&self) -> bool {
        !self.request.value.is_empty()
            || self
                .font_file
                .as_deref()
                .is_none_or(|font| font != default_font())
            || self.request.rectangle != self.initial_rectangle
            || self.request.size != if self.visual_signature { 24.0 } else { 12.0 }
            || self.request.color != [0.0; 3]
            || if self.visual_signature {
                !matches!(self.request.alignment, TextAlignment::Center)
            } else {
                !matches!(self.request.alignment, TextAlignment::Left)
            }
    }
    fn validate(&self) -> Result<(), &'static str> {
        if self.request.value.is_empty() {
            return Err("Enter the text to add.");
        }
        if self.request.value.len() > 64 * 1024 {
            return Err("Text must fit within 64 KiB; it has not been truncated.");
        }
        let [x0, y0, x1, y1] = self.request.rectangle;
        if self.request.rectangle.iter().any(|v| !v.is_finite())
            || x0 >= x1
            || y0 >= y1
            || x0 < self.bounds[0]
            || y0 < self.bounds[1]
            || x1 > self.bounds[2]
            || y1 > self.bounds[3]
        {
            return Err("Choose a nonempty rectangle within the visible page.");
        }
        if !self.request.size.is_finite()
            || !(1.0..=1024.0).contains(&self.request.size)
            || self
                .request
                .color
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err("Font size must be 1–1024 PDF units; RGB values must be 0–1.");
        }
        if self.font_file.is_none() {
            return Err("Choose a TrueType or CID CFF1 font covering the complete text.");
        }
        Ok(())
    }
    pub fn placement(&self, page: &pdf_core::PageInfo, image: egui::Rect) -> Option<egui::Rect> {
        if self.stale || self.request.page != page.number {
            return None;
        }
        placement::PageMap::new(page, image)?.rectangle(self.request.rectangle)
    }
}
impl EditorApp {
    pub(super) fn open_typed_signature(&mut self) {
        if self.overlay_dialog.is_some() {
            return;
        }
        self.open_text_overlay();
        if let Some(dialog) = self.overlay_dialog.as_mut() {
            dialog.visual_signature = true;
            dialog.request.size = 24.0;
            dialog.request.alignment = TextAlignment::Center;
        }
    }
    pub(super) fn open_text_overlay(&mut self) {
        if self.busy || !self.pending_saves.is_empty() || self.has_page_content_dialog() {
            return;
        }
        let Some(tab) = self.selected().filter(|t| t.editable()) else {
            return;
        };
        let Some(page) = tab.status.info.pages.get(tab.page) else {
            return;
        };
        let bounds = [
            f64::from(page.media_box[0].max(page.crop_box[0])),
            f64::from(page.media_box[1].max(page.crop_box[1])),
            f64::from(page.media_box[2].min(page.crop_box[2])),
            f64::from(page.media_box[3].min(page.crop_box[3])),
        ];
        let w = bounds[2] - bounds[0];
        let h = bounds[3] - bounds[1];
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let rectangle = [
            bounds[0] + w * 0.25,
            bounds[1] + h * 0.45,
            bounds[2] - w * 0.25,
            bounds[1] + (h * 0.45 + 60.0).max(h * 0.55).min(h),
        ];
        let id = tab.id;
        let revision = tab.status.revision;
        let page = tab.page as u32 + 1;
        let Some(generation) = self.forms_generation.checked_add(1) else {
            self.message = "Draft request counter exhausted.".into();
            return;
        };
        self.forms_generation = generation;
        self.overlay_dialog = Some(Dialog {
            visual_signature: false,
            key: FormsReadKey {
                tab: id,
                revision,
                generation,
            },
            request: TextOverlay {
                page,
                rectangle,
                value: String::new(),
                size: 12.0,
                color: [0.0; 3],
                alignment: TextAlignment::Left,
            },
            initial_rectangle: rectangle,
            bounds,
            font_file: Some(default_font()),
            submitting: false,
            stale: false,
            error: None,
            focus: true,
            snap: false,
            gesture: None,
        });
    }
    pub(super) fn overlay_current(&self) -> bool {
        self.overlay_dialog.as_ref().is_some_and(|d| {
            !d.stale
                && self.active == Some(d.key.tab)
                && self.tabs.iter().any(|t| {
                    t.id == d.key.tab
                        && t.status.revision == d.key.revision
                        && t.page + 1 == d.request.page as usize
                        && t.editable()
                })
        })
    }
    pub(super) fn apply_text_overlay(&mut self) -> bool {
        if self.busy || !self.pending_saves.is_empty() || !self.overlay_current() {
            return false;
        }
        let Some(dialog) = self
            .overlay_dialog
            .as_ref()
            .filter(|d| !d.submitting && d.validate().is_ok())
        else {
            return false;
        };
        let Some(font_file) = dialog.font_file.clone() else {
            return false;
        };
        let command = Command::Edit {
            id: dialog.key.tab,
            edit: Edit::TextOverlay {
                key: dialog.key,
                overlay: dialog.request.clone(),
                font_file,
            },
        };
        let message = if dialog.visual_signature {
            "Adding the signature…"
        } else {
            "Adding the text…"
        };
        if !self.send(command, message) {
            return false;
        }
        if let Some(d) = self.overlay_dialog.as_mut() {
            d.submitting = true;
            d.error = None;
        }
        true
    }
    pub(super) fn text_overlay_dialog(&mut self, context: &egui::Context) {
        if self.close_target.is_some() {
            return;
        }
        if !self.overlay_current()
            && let Some(d) = self.overlay_dialog.as_mut()
        {
            d.stale = true;
        }
        let Some(dialog) = self.overlay_dialog.as_mut() else {
            return;
        };
        let enabled = !dialog.submitting && !dialog.stale && !self.busy;
        let mut apply = false;
        let mut cancel = false;
        let signature = dialog.visual_signature;
        let title = if signature {
            "Type a signature"
        } else {
            "New text"
        };
        crate::style::tool_panel(context, title).show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
            if dialog.stale {
                ui.colored_label(danger, "The document changed. Copy your text, then start again.");
            }
            crate::style::field(ui, if signature { "Your name" } else { "Text" }, |ui| {
                let response = ui.add_enabled(
                    enabled,
                    egui::TextEdit::multiline(&mut dialog.request.value)
                        .desired_rows(if signature { 2 } else { 5 })
                        .desired_width(f32::INFINITY).margin(crate::style::FIELD)
                        .id_salt("overlay-value"),
                );
                if std::mem::take(&mut dialog.focus) {
                    response.request_focus();
                }
                response
            });
            if dialog.request.value.chars().any(|c| {
                matches!(u32::from(c), 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x1ee00..=0x1eeff)
            }) {
                ui.small("Right-to-left text may look different here. The page uses your chosen font.");
            }
            ui.add_enabled_ui(enabled, |ui| {
                ui.label(egui::RichText::new("Font").weak());
                crate::style::font_picker(ui, &mut dialog.font_file, &["ttf", "otf"]);
                ui.horizontal(|ui| {
                    let label = ui.label(egui::RichText::new("Size").weak());
                    ui.add(egui::DragValue::new(&mut dialog.request.size).speed(0.25).suffix(" pt"))
                        .labelled_by(label.id);
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Color").weak());
                    let mut rgb = dialog.request.color.map(|v| v as f32);
                    if crate::color::button(ui, "Color", &mut rgb) {
                        dialog.request.color = rgb.map(f64::from);
                    }
                });
                crate::style::alignment(ui, &mut dialog.request.alignment);
            });
            ui.add_space(4.0);
            ui.label("Click on the page to place the text, or drag a frame for it.");
            egui::CollapsingHeader::new("Exact position")
                .id_salt("overlay-position")
                .show(ui, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        egui::Grid::new("overlay-rectangle").num_columns(2).show(ui, |ui| {
                            for (name, value) in ["Left", "Bottom", "Right", "Top"]
                                .into_iter()
                                .zip(dialog.request.rectangle.iter_mut())
                            {
                                let label = ui.label(name);
                                ui.add(egui::DragValue::new(value).speed(0.25).suffix(" pt"))
                                    .labelled_by(label.id);
                                ui.end_row();
                            }
                        });
                        ui.checkbox(&mut dialog.snap, "Snap to whole points");
                    });
                });
            crate::style::limits(ui, "The font must contain every character. Text that does not fit in the frame is refused, never cut. Existing text stays unchanged: this is not redaction.");
            if signature {
                ui.small("This is a picture of your name, not a certified digital signature.");
            }
            if !dialog.request.value.is_empty() && let Err(message) = dialog.validate() {
                ui.colored_label(danger, message);
            }
            if let Some(message) = &dialog.error {
                ui.colored_label(danger, message);
            }
            });
            ui.horizontal_wrapped(|ui| {
                let label = if signature { "Add signature" } else { "Add text" };
                apply = ui
                    .add_enabled(
                        enabled && dialog.validate().is_ok(),
                        crate::style::primary(label, ui.visuals().dark_mode),
                    )
                    .clicked();
                let label = if dialog.has_changes() { "Discard draft" } else { "Cancel" };
                cancel = ui
                    .add_enabled(!dialog.submitting, egui::Button::new(label))
                    .clicked();
                if !dialog.request.value.is_empty() && ui.button("Copy text").clicked() {
                    context.copy_text(dialog.request.value.clone());
                }
            });
            apply |= enabled
                && dialog.validate().is_ok()
                && ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                });
            if dialog.submitting {
                ui.label("Adding the text…");
            }
        });
        if cancel {
            self.overlay_dialog = None;
        } else if apply {
            self.apply_text_overlay();
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    pub(in crate::ui) fn app(context: &egui::Context) -> EditorApp {
        let mut app = EditorApp::new(&eframe::CreationContext::_new_kittest(context.clone()));
        let pdf = pdf_core::PdfDocument::from_bytes(
            include_bytes!("../../../../tests/fixtures/pdfs/forms.pdf"),
            None,
        )
        .unwrap();
        app.tabs.push(crate::state::Tab::new(
            1,
            "forms.pdf".into(),
            crate::state::DocumentStatus {
                info: pdf.info().unwrap(),
                revision: 0,
                dirty: false,
                can_undo: false,
                can_redo: false,
            },
        ));
        app.active = Some(1);
        app.open_text_overlay();
        app
    }
    fn draw(
        app: &mut EditorApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 420.0),
                )),
                events,
                ..Default::default()
            },
            |_| app.text_overlay_dialog(ctx),
        );
        output.textures_delta.clear();
        output
    }
    fn click(app: &mut EditorApp, ctx: &egui::Context, label: &str) -> egui::FullOutput {
        // The first window pass measures its layout before painting controls.
        draw(app, ctx, vec![]);
        let output = draw(app, ctx, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text)
                    if text.galley.text() == label
                        && shape
                            .clip_rect
                            .contains_rect(text.galley.rect.translate(text.pos.to_vec2())) =>
                {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("fully visible labeled control");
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
        )
    }
    #[test]
    fn typed_signature_controls_apply_real_worker_and_save_with_history() {
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("source.pdf");
        let font = temp.path().join("signature.ttf");
        let source = include_bytes!("../../../../tests/fixtures/pdfs/forms.pdf");
        std::fs::write(&input, source).unwrap();
        std::fs::write(
            &font,
            include_bytes!("../../assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf"),
        )
        .unwrap();
        let ctx = egui::Context::default();
        let mut app = EditorApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let wait = |app: &mut EditorApp| {
            let start = std::time::Instant::now();
            while app.busy
                && start.elapsed() < std::time::Duration::from_secs(pdf_worker::CPU_SECONDS + 5)
            {
                app.poll(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!app.busy, "{}", app.message);
        };
        assert!(app.send(
            Command::Load {
                id: 1,
                path: input.clone()
            },
            "Loading signature fixture"
        ));
        wait(&mut app);
        app.open_typed_signature();
        let dialog = app.overlay_dialog.as_mut().unwrap();
        dialog.request.value = "Élodie ΩЖ".into();
        dialog.request.rectangle = [350.0, 400.0, 550.0, 500.0];
        dialog.font_file = Some(font.clone());
        click(&mut app, &ctx, "Add signature");
        wait(&mut app);
        assert!(app.overlay_dialog.is_none(), "{}", app.message);
        assert!(app.tabs[0].status.dirty && app.tabs[0].status.can_undo);
        for edit in [Edit::Undo, Edit::Redo] {
            assert!(app.send(Command::Edit { id: 1, edit }, "Checking signature history"));
            wait(&mut app);
        }
        let output = temp.path().join("new.pdf");
        assert!(app.send(
            Command::Save {
                id: 1,
                path: output.clone()
            },
            "Saving visual artwork"
        ));
        wait(&mut app);
        assert!(!app.tabs[0].status.dirty);
        let pdf = pdf_core::PdfDocument::open(&output, None).unwrap();
        assert!(pdf.extract_text(&[1]).unwrap().contains("Élodie ΩЖ"));
        assert_eq!(pdf.info().unwrap().signature_fields, 0);
        assert_eq!(std::fs::read(&input).unwrap(), source);
        assert_eq!(
            std::fs::read(&font).unwrap(),
            include_bytes!("../../assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf")
        );
    }
    #[test]
    fn typed_signature_controls_preserve_drafts_and_shared_guards() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        app.overlay_dialog = None;
        app.open_typed_signature();
        assert!(!app.overlay_dialog.as_ref().unwrap().has_changes());
        draw(&mut app, &ctx, vec![]);
        draw(&mut app, &ctx, vec![egui::Event::Paste("Élodie ΩЖ".into())]);
        assert!(app.overlay_dialog.as_ref().unwrap().visual_signature);
        assert_eq!(
            app.overlay_dialog.as_ref().unwrap().request.value,
            "Élodie ΩЖ"
        );
        assert!(app.needs_exit_guard());
        let key = app.overlay_dialog.as_ref().unwrap().key;
        app.open_typed_signature();
        app.open_image_signature();
        app.open_text_overlay();
        assert_eq!(app.overlay_dialog.as_ref().unwrap().key, key);
        assert!(app.image_dialog.is_none());
        app.overlay_dialog.as_mut().unwrap().font_file = None;
        assert!(!app.apply_text_overlay(), "a covering font is required");
        let copied = click(&mut app, &ctx, "Copy text");
        assert!(copied.platform_output.commands.iter().any(
            |command| matches!(command,egui::OutputCommand::CopyText(value) if value=="Élodie ΩЖ")
        ));
        app.tabs[0].status.revision = 1;
        draw(&mut app, &ctx, vec![]);
        assert!(app.overlay_dialog.as_ref().unwrap().stale);
        assert!(!app.apply_text_overlay());
        click(&mut app, &ctx, "Discard draft");
        assert!(app.overlay_dialog.is_none());
        app.tabs[0].status.info.encrypted = true;
        app.open_typed_signature();
        assert!(app.overlay_dialog.is_none());
    }
    #[test]
    fn actual_text_input_focus_linebreak_stale_copy_footer_and_exit_guard() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        draw(&mut app, &ctx, vec![]);
        let value = "Résumé e\u{301}\r\nSecond line ΩЖ";
        draw(&mut app, &ctx, vec![egui::Event::Paste(value.into())]);
        draw(
            &mut app,
            &ctx,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let expected = format!("{value}\n");
        assert_eq!(app.overlay_dialog.as_ref().unwrap().request.value, expected);
        assert!(app.needs_exit_guard());
        app.overlay_dialog.as_mut().unwrap().font_file = None;
        assert!(!app.apply_text_overlay());
        assert!(!app.busy);
        let output = draw(&mut app, &ctx, vec![]);
        assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::epaint::Shape::Text(text) if text.galley.text()=="Add text" && shape.clip_rect.contains_rect(text.galley.rect.translate(text.pos.to_vec2())))));
        app.overlay_dialog.as_mut().unwrap().font_file = Some("font.ttf".into());
        app.tabs[0].status.revision = 1;
        draw(&mut app, &ctx, vec![]);
        assert!(app.overlay_dialog.as_ref().unwrap().stale);
        assert!(!app.apply_text_overlay());
        app.tabs[0].status.revision = 0;
        assert!(
            !app.apply_text_overlay(),
            "undo cannot silently revalidate a stale draft"
        );
        let copied = click(&mut app, &ctx, "Copy text");
        assert!(
            copied
                .platform_output
                .commands
                .iter()
                .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(text) if text==&expected))
        );
        app.request_close(1);
        assert_eq!(app.close_target, Some(super::super::CloseTarget::Tab(1)));
        assert!(app.overlay_dialog.is_some());
    }
    #[test]
    fn readonly_pending_wrong_tab_and_oversized_values_never_dispatch() {
        let mut app = app(&egui::Context::default());
        let dialog = app.overlay_dialog.as_mut().unwrap();
        dialog.request.value = "界".repeat(21_846);
        dialog.font_file = Some("font.ttf".into());
        assert!(!app.apply_text_overlay());
        assert_eq!(
            app.overlay_dialog.as_ref().unwrap().request.value.len(),
            65_538
        );
        assert!(!app.busy);
        app.overlay_dialog.as_mut().unwrap().request.value = "Text".into();
        app.pending_saves.insert(
            1,
            super::super::recovery::PendingSave::new(
                "pending.pdf".into(),
                "Recorded attempt".into(),
            ),
        );
        assert!(!app.apply_text_overlay());
        app.pending_saves.clear();
        app.active = Some(99);
        assert!(!app.apply_text_overlay());
        app.active = Some(1);
        app.tabs[0].status.info.signature_fields = 1;
        assert!(!app.apply_text_overlay());
        app.overlay_dialog = None;
        app.open_text_overlay();
        assert!(app.overlay_dialog.is_none());
    }
    #[test]
    fn true_outline_mapping_uses_crop_origin_rotation_and_actual_image_bounds() {
        let mut app = app(&egui::Context::default());
        let d = app.overlay_dialog.as_mut().unwrap();
        d.request.rectangle = [40.0, 40.0, 120.0, 80.0];
        let mut page = pdf_core::PageInfo {
            number: 1,
            media_box: [0.0, 0.0, 300.0, 200.0],
            crop_box: [20.0, 30.0, 220.0, 130.0],
            rotation: 0,
        };
        for (rotation, size, expected) in [
            (0, [400.0, 200.0], [140.0, 300.0, 300.0, 380.0]),
            (90, [200.0, 400.0], [120.0, 240.0, 200.0, 400.0]),
            (180, [400.0, 200.0], [300.0, 220.0, 460.0, 300.0]),
            (270, [200.0, 400.0], [200.0, 400.0, 280.0, 560.0]),
        ] {
            page.rotation = rotation;
            let rect = d
                .placement(
                    &page,
                    egui::Rect::from_min_size(
                        egui::pos2(100.0, 200.0),
                        egui::vec2(size[0], size[1]),
                    ),
                )
                .unwrap();
            for (actual, expected) in [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
                .into_iter()
                .zip(expected)
            {
                assert!((actual - expected).abs() < 0.01);
            }
        }
        d.stale = true;
        assert!(d.placement(&page, egui::Rect::EVERYTHING).is_none());
    }
}
