use super::EditorApp;
use crate::worker::{Command, ContentTextKey, Edit};
use eframe::egui;
use pdf_worker::document::ContentTextPage;
#[cfg(test)]
mod tests;

pub(super) struct Dialog {
    pub key: ContentTextKey,
    inventory: Option<ContentTextPage>,
    selected: Option<usize>,
    replacement: String,
    allow_width_change: bool,
    pub submitting: bool,
    pub stale: bool,
    pub error: Option<String>,
    focus: bool,
    size_enabled: bool,
    position_enabled: bool,
    rgb_enabled: bool,
    size: f32,
    position: [f32; 2],
    rgb: [f32; 3],
    properties_mode: bool,
    face_mode: bool,
    target_face: Option<pdf_core::ContentTextFont>,
    font_file: Option<std::path::PathBuf>,
}
impl Dialog {
    pub(super) fn has_changes(&self) -> bool {
        self.text_changed() || self.property_draft() || self.face_draft()
    }
    fn face_draft(&self) -> bool {
        self.font_file.is_some()
            || self.target_face.is_some_and(|font| {
                self.selected
                    .and_then(|index| self.inventory.as_ref()?.runs.get(index)?.standard_font)
                    != Some(font)
            })
    }
    fn property_draft(&self) -> bool {
        self.size_enabled || self.position_enabled || self.rgb_enabled
    }
    fn text_changed(&self) -> bool {
        self.selected
            .and_then(|index| self.inventory.as_ref()?.runs.get(index)?.text.as_deref())
            .is_some_and(|text| text != self.replacement)
    }
    fn select(&mut self, index: usize) {
        self.size_enabled = false;
        self.position_enabled = false;
        self.rgb_enabled = false;
        self.rgb = [0.0; 3];
        self.allow_width_change = false;
        self.target_face = None;
        self.font_file = None;
        self.selected = Some(index);
        self.replacement = self
            .inventory
            .as_ref()
            .and_then(|inventory| inventory.runs.get(index))
            .and_then(|run| run.text.clone())
            .unwrap_or_default();
        self.error = None;
        if let Some(layout) = self
            .inventory
            .as_ref()
            .and_then(|inventory| inventory.runs.get(index))
            .and_then(|run| run.layout.as_ref())
        {
            self.size = layout.font_size as f32;
            self.position = [layout.text_matrix[4] as f32, layout.text_matrix[5] as f32];
        }
        self.focus = true;
    }
    fn validate(&self) -> Result<(), &'static str> {
        if self.face_draft() {
            return Err("Apply or reset the font change first.");
        }
        if self.property_draft() {
            return Err("Apply or reset the style change first.");
        }
        let run = self
            .selected
            .and_then(|index| self.inventory.as_ref()?.runs.get(index))
            .ok_or("Choose a line of text.")?;
        if !run.writable {
            return Err("This text cannot be edited in place.");
        }
        if run.embedded_font.is_some() {
            if !self.allow_width_change {
                return Err("Allow the line to get longer or shorter first.");
            }
            if self.replacement.len() > 64 * 1024 {
                return Err("Text must fit within 64 KiB; it has not been truncated.");
            }
            if run.layout.is_none() {
                return Err("Bounded embedded-font layout is unavailable.");
            }
            if !self.text_changed() {
                return Err("Change the text first.");
            }
            // Font coverage and positioned shaping require the real PDF font
            // program, so the existing child validates them before mutation.
            return Ok(());
        }
        if run
            .validate_replacement_with_policy(&self.replacement, self.layout_policy())
            .is_err()
        {
            if matches!(run.encoding, Some(pdf_core::ContentTextEncoding::Standard))
                && (self.replacement.contains('\'') || self.replacement.contains('`'))
            {
                return Err("StandardEncoding quote codes are ambiguous; no value was truncated.");
            }
            return Err(
                "This changes the line width: allow it below. If it is already allowed, the font of this line lacks one of these characters.",
            );
        }
        if !self.text_changed() {
            return Err("Change the text first.");
        }
        Ok(())
    }
    fn layout_policy(&self) -> pdf_core::ContentTextLayoutPolicy {
        if self.allow_width_change {
            pdf_core::ContentTextLayoutPolicy::AllowWidthChange
        } else {
            Default::default()
        }
    }
    fn property_change(&self) -> Result<pdf_core::ContentTextPropertyChange, &'static str> {
        if self.face_draft() {
            return Err("Apply or reset the font change first.");
        }
        if self.text_changed() {
            return Err("Apply or reset the text change first.");
        }
        let run = self
            .selected
            .and_then(|index| self.inventory.as_ref()?.runs.get(index))
            .ok_or("Choose a line of text.")?;
        let layout = run
            .layout
            .as_ref()
            .ok_or("Bounded text layout is unavailable.")?;
        let change = pdf_core::ContentTextPropertyChange {
            identity: run.identity.clone(),
            expected: run.text.clone().ok_or("Text is unavailable.")?,
            font_size: (self.size_enabled && self.size != layout.font_size as f32)
                .then_some(self.size),
            matrix_translation: (self.position_enabled
                && self.position != [layout.text_matrix[4] as f32, layout.text_matrix[5] as f32])
            .then_some(self.position),
            fill_rgb: self.rgb_enabled.then_some(self.rgb),
        };
        run.property_position(&change)
            .map_err(|_| "Choose a size between 1 and 1000 and a position on the page.")?;
        Ok(change)
    }
    fn face_change(&self) -> Result<pdf_core::ContentTextFaceChange, &'static str> {
        if self.font_file.is_some() {
            return Err("Apply or reset the chosen font first.");
        }
        if self.text_changed() || self.property_draft() {
            return Err("Apply or reset the other change first.");
        }
        let run = self
            .selected
            .and_then(|index| self.inventory.as_ref()?.runs.get(index))
            .ok_or("Choose a line of text.")?;
        let font = self
            .target_face
            .filter(|font| Some(*font) != run.standard_font)
            .ok_or("Choose another font.")?;
        let change = pdf_core::ContentTextFaceChange {
            identity: run.identity.clone(),
            expected: run.text.clone().ok_or("Text is unavailable.")?,
            font,
            replacement: None,
            layout_policy: self.layout_policy(),
        };
        run.face_position(&change)
            .map_err(|_| "Allow the line to get longer or shorter first.")?;
        Ok(change)
    }
    fn embedded_change(&self) -> Result<pdf_core::ContentTextEmbeddedChange, &'static str> {
        if self.font_file.is_none() {
            return Err("Choose a TrueType font.");
        }
        if self.property_draft() {
            return Err("Apply or reset the style change first.");
        }
        if !self.allow_width_change {
            return Err("Allow the line to get longer or shorter first.");
        }
        let run = self
            .selected
            .and_then(|index| self.inventory.as_ref()?.runs.get(index))
            .ok_or("Choose a line of text.")?;
        if !run.properties_writable {
            return Err("The font of this text cannot be changed.");
        }
        if self.replacement.len() > 64 * 1024 {
            return Err("Text must fit within 64 KiB; it has not been truncated.");
        }
        let expected = run.text.clone().ok_or("Text is unavailable.")?;
        Ok(pdf_core::ContentTextEmbeddedChange {
            identity: run.identity.clone(),
            replacement: (self.replacement != expected).then(|| self.replacement.clone()),
            expected,
            layout_policy: self.layout_policy(),
        })
    }
}
impl EditorApp {
    pub(super) fn open_content_text(&mut self) {
        if self.busy || !self.pending_saves.is_empty() || self.has_page_content_dialog() {
            return;
        }
        let Some(tab) = self.selected() else {
            return;
        };
        let (id, revision, page) = (tab.id, tab.status.revision, tab.page as u32 + 1);
        self.content_generation = self.content_generation.wrapping_add(1);
        let key = ContentTextKey {
            tab: id,
            revision,
            page,
            offset: 0,
            generation: self.content_generation,
        };
        self.content_dialog = Some(Dialog {
            key,
            inventory: None,
            selected: None,
            replacement: String::new(),
            allow_width_change: false,
            submitting: false,
            stale: false,
            error: None,
            focus: false,
            size_enabled: false,
            position_enabled: false,
            rgb_enabled: false,
            size: 12.0,
            position: [0.0; 2],
            rgb: [0.0; 3],
            properties_mode: false,
            face_mode: false,
            target_face: None,
            font_file: None,
        });
        self.send(Command::ContentText(key), "Inspecting existing page text…");
    }
    fn content_current(&self, key: ContentTextKey) -> bool {
        self.selected().is_some_and(|tab| {
            tab.id == key.tab
                && tab.status.revision == key.revision
                && tab.page as u32 + 1 == key.page
        })
    }
    pub(super) fn accept_content_text(&mut self, key: ContentTextKey, inventory: ContentTextPage) {
        if !self.content_current(key) {
            return;
        }
        let Some(dialog) = self
            .content_dialog
            .as_mut()
            .filter(|dialog| dialog.key == key && !dialog.stale)
        else {
            return;
        };
        let selected = inventory
            .runs
            .iter()
            .position(|run| run.writable)
            .or_else(|| (!inventory.runs.is_empty()).then_some(0));
        dialog.inventory = Some(inventory);
        dialog.error = None;
        if let Some(index) = selected {
            dialog.select(index);
        }
    }
    fn content_batch(&mut self, offset: u32) {
        let Some(dialog) = self.content_dialog.as_ref() else {
            return;
        };
        if self.busy
            || dialog.submitting
            || dialog.stale
            || dialog.has_changes()
            || !self.pending_saves.is_empty()
            || !self.content_current(dialog.key)
        {
            return;
        }
        self.content_generation = self.content_generation.wrapping_add(1);
        let key = ContentTextKey {
            offset,
            generation: self.content_generation,
            ..dialog.key
        };
        if self.send(
            Command::ContentText(key),
            "Inspecting another batch of existing runs…",
        ) && let Some(dialog) = &mut self.content_dialog
        {
            dialog.key = key;
            dialog.inventory = None;
            dialog.selected = None;
            dialog.replacement.clear();
            dialog.error = None;
        }
    }
    fn apply_content_text(&mut self) -> bool {
        let Some(dialog) = self.content_dialog.as_ref() else {
            return false;
        };
        if self.busy
            || !self.pending_saves.is_empty()
            || dialog.submitting
            || dialog.stale
            || !self.content_current(dialog.key)
            || !self.selected().is_some_and(|tab| tab.editable())
            || dialog.validate().is_err()
        {
            return false;
        }
        let Some(inventory) = &dialog.inventory else {
            return false;
        };
        let Some(run) = dialog.selected.and_then(|index| inventory.runs.get(index)) else {
            return false;
        };
        let Some(expected) = &run.text else {
            return false;
        };
        let key = dialog.key;
        let command = Command::Edit {
            id: key.tab,
            edit: Edit::ContentText {
                key,
                source_fingerprint: inventory.source_fingerprint,
                change: pdf_core::ContentTextChange {
                    layout_policy: dialog.layout_policy(),
                    identity: run.identity.clone(),
                    expected: expected.clone(),
                    replacement: dialog.replacement.clone(),
                },
            },
        };
        if self.send(command, "Replacing existing text in document history…") {
            if let Some(dialog) = &mut self.content_dialog {
                dialog.submitting = true;
                dialog.error = None;
            }
            true
        } else {
            false
        }
    }
    fn apply_content_properties(&mut self) -> bool {
        let Some(dialog) = self.content_dialog.as_ref() else {
            return false;
        };
        if self.busy
            || !self.pending_saves.is_empty()
            || dialog.submitting
            || dialog.stale
            || !self.content_current(dialog.key)
            || !self.selected().is_some_and(|tab| tab.editable())
        {
            return false;
        }
        let Ok(change) = dialog.property_change() else {
            return false;
        };
        let Some(inventory) = &dialog.inventory else {
            return false;
        };
        let key = dialog.key;
        if self.send(
            Command::Edit {
                id: key.tab,
                edit: Edit::ContentTextProperties {
                    key,
                    source_fingerprint: inventory.source_fingerprint,
                    change,
                },
            },
            "Updating original text properties in document history…",
        ) {
            if let Some(dialog) = &mut self.content_dialog {
                dialog.submitting = true;
                dialog.error = None;
            }
            true
        } else {
            false
        }
    }
    fn apply_content_face(&mut self) -> bool {
        let Some(dialog) = self.content_dialog.as_ref() else {
            return false;
        };
        if self.busy
            || !self.pending_saves.is_empty()
            || dialog.submitting
            || dialog.stale
            || !self.content_current(dialog.key)
            || !self.selected().is_some_and(|tab| tab.editable())
        {
            return false;
        }
        let Some(inventory) = &dialog.inventory else {
            return false;
        };
        let key = dialog.key;
        let edit = if let Some(font_file) = &dialog.font_file {
            let Ok(change) = dialog.embedded_change() else {
                return false;
            };
            Edit::ContentTextEmbeddedFont {
                key,
                source_fingerprint: inventory.source_fingerprint,
                change,
                font_file: font_file.clone(),
            }
        } else {
            let Ok(change) = dialog.face_change() else {
                return false;
            };
            Edit::ContentTextFace {
                key,
                source_fingerprint: inventory.source_fingerprint,
                change,
            }
        };
        if self.send(
            Command::Edit { id: key.tab, edit },
            "Changing the original text font in document history…",
        ) {
            if let Some(dialog) = &mut self.content_dialog {
                dialog.submitting = true;
                dialog.error = None;
            }
            true
        } else {
            false
        }
    }
    pub(super) fn content_text_dialog(&mut self, context: &egui::Context) {
        if self.content_dialog.is_none() || self.close_target.is_some() {
            return;
        }
        if self
            .content_dialog
            .as_ref()
            .is_some_and(|dialog| !self.content_current(dialog.key))
            && let Some(dialog) = &mut self.content_dialog
        {
            dialog.stale = true;
        }
        let editable = self.selected().is_some_and(|tab| tab.editable());
        let Some(dialog) = &mut self.content_dialog else {
            return;
        };
        let enabled =
            !self.busy && !dialog.submitting && !dialog.stale && self.pending_saves.is_empty();
        let mut apply = false;
        let mut apply_properties = false;
        let mut apply_face = false;
        let mut discard = false;
        let mut next = None;
        crate::style::tool_panel(context, "Edit existing text").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            if !editable {
                ui.colored_label(danger, "This document is read only.");
            }
            if dialog.stale {
                ui.colored_label(danger, "The document changed. Copy your text, then close and start again.");
            }
            if dialog.inventory.is_none() {
                if dialog.error.is_none() {
                    ui.weak("Reading the text of this page…");
                }
                if let Some(error) = &dialog.error {
                    ui.colored_label(danger, error);
                }
                discard = ui
                    .add_enabled(!dialog.submitting, egui::Button::new("Close"))
                    .clicked();
                return;
            }
            crate::style::body(ui, |ui| {
                let Some(inventory) = &dialog.inventory else {
                    return;
                };
            let free = enabled && !dialog.has_changes();
            if inventory.runs.is_empty() {
                ui.label("No text on this page can be edited in place.");
            }
            let mut selected = None;
            let width = ui.available_width();
            egui::ScrollArea::vertical()
                .id_salt("existing-text-runs")
                .max_height(if dialog.selected.is_some() { 150.0 } else { 320.0 })
                .show(ui, |ui| {
                    for (index, run) in inventory.runs.iter().enumerate() {
                        let text = run.text.as_deref().unwrap_or("Text that cannot be read");
                        let button = egui::Button::new(text)
                            .selected(dialog.selected == Some(index))
                            .frame_when_inactive(dialog.selected == Some(index))
                            .min_size(egui::vec2(width - 12.0, 0.0))
                            .truncate();
                        if ui.add_enabled(free, button).clicked() {
                            selected = Some(index);
                        }
                    }
                });
            if dialog.key.offset > 0 || inventory.next_offset.is_some() {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(free && dialog.key.offset > 0, egui::Button::new("First texts"))
                        .clicked()
                    {
                        next = Some(0);
                    }
                    if let Some(offset) = inventory.next_offset
                        && ui.add_enabled(free, egui::Button::new("Next texts")).clicked()
                    {
                        next = Some(offset);
                    }
                    ui.weak(format!(
                        "{} to {} of {}",
                        inventory.offset + 1,
                        inventory.offset as usize + inventory.runs.len(),
                        inventory.total_runs
                    ));
                });
            }
            if let Some(index) = selected {
                dialog.select(index);
            }
            let run = dialog
                .selected
                .and_then(|index| dialog.inventory.as_ref()?.runs.get(index));
            if let Some(run) = run {
                ui.separator();
                ui.add_enabled_ui(enabled, |ui| {
                    ui.horizontal(|ui| {
                        let text = !dialog.properties_mode && !dialog.face_mode;
                        if ui.selectable_label(text, "Text").clicked() {
                            dialog.properties_mode = false;
                            dialog.face_mode = false;
                        }
                        if ui.selectable_label(dialog.properties_mode, "Size and color").clicked() {
                            dialog.properties_mode = true;
                            dialog.face_mode = false;
                        }
                        if ui.selectable_label(dialog.face_mode, "Font").clicked() && !dialog.face_mode {
                            dialog.allow_width_change = false;
                            dialog.properties_mode = false;
                            dialog.face_mode = true;
                        }
                    });
                });
                let writable = enabled && editable && run.properties_writable;
                let reason = if dialog.properties_mode || dialog.face_mode {
                    &run.properties_refusal_reason
                } else {
                    &run.refusal_reason
                };
                if let Some(reason) = reason {
                    ui.label(reason);
                }
                if dialog.properties_mode {
                    ui.add_enabled_ui(writable, |ui| {
                        egui::Grid::new("existing-style").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                            ui.checkbox(&mut dialog.size_enabled, "Size");
                            ui.add_enabled(
                                dialog.size_enabled,
                                egui::DragValue::new(&mut dialog.size).speed(0.25).suffix(" pt"),
                            );
                            ui.end_row();
                            ui.checkbox(&mut dialog.rgb_enabled, "Color");
                            ui.add_enabled_ui(dialog.rgb_enabled, |ui| {
                                ui.color_edit_button_rgb(&mut dialog.rgb);
                            });
                            ui.end_row();
                            ui.checkbox(&mut dialog.position_enabled, "Position");
                            ui.add_enabled_ui(dialog.position_enabled, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut dialog.position[0]).speed(0.5).prefix("X "));
                                    ui.add(egui::DragValue::new(&mut dialog.position[1]).speed(0.5).prefix("Y "));
                                });
                            });
                            ui.end_row();
                        });
                    });
                } else if dialog.face_mode {
                    let current = run
                        .standard_font
                        .map(|font| font.pdf_name().to_owned())
                        .or_else(|| run.embedded_font.as_ref().map(|font| font.postscript_name.clone()));
                    if let Some(current) = current {
                        ui.label(format!("Current font: {current}"));
                    }
                    ui.add_enabled_ui(writable, |ui| {
                        let chosen = match (&dialog.font_file, dialog.target_face) {
                            (Some(path), _) => crate::fonts::title(path),
                            (None, Some(face)) => face.pdf_name().into(),
                            (None, None) => "Choose a font".into(),
                        };
                        egui::ComboBox::from_id_salt("existing-font-face")
                            .selected_text(chosen)
                            .width(ui.available_width() - 8.0)
                            .show_ui(ui, |ui| {
                                for font in pdf_core::ContentTextFont::ALL {
                                    let current = dialog.font_file.is_none() && dialog.target_face == Some(font);
                                    if ui.selectable_label(current, font.pdf_name()).clicked() {
                                        dialog.target_face = Some(font);
                                        dialog.font_file = None;
                                    }
                                }
                                if ui.selectable_label(false, "IBM Plex Sans (built in)").clicked() {
                                    dialog.font_file = Some(crate::fonts::built_in());
                                    dialog.target_face = None;
                                }
                                if ui.selectable_label(false, "Choose a font file…").clicked()
                                    && let Some(path) = rfd::FileDialog::new()
                                        .add_filter("TrueType font", &["ttf"])
                                        .pick_file()
                                {
                                    dialog.font_file = Some(path);
                                    dialog.target_face = None;
                                }
                            });
                        if dialog.font_file.is_some() {
                            crate::style::field(ui, "Text", |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut dialog.replacement)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .id_salt("chosen-font-text"),
                                )
                            });
                        }
                        ui.checkbox(&mut dialog.allow_width_change, "Let the line get longer or shorter");
                    });
                } else if run.text.is_some() {
                    crate::style::field(ui, "New text", |ui| {
                        let response = ui.add_enabled(
                            enabled && editable && run.writable,
                            egui::TextEdit::singleline(&mut dialog.replacement)
                                .desired_width(f32::INFINITY)
                                .id_salt(("existing-text-value", dialog.key.generation)),
                        );
                        if std::mem::take(&mut dialog.focus) {
                            response.request_focus();
                        }
                        apply = (response.has_focus() || response.lost_focus())
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        response
                    });
                    ui.add_enabled(
                        enabled && editable && run.writable && run.layout.is_some(),
                        egui::Checkbox::new(&mut dialog.allow_width_change, "Let the line get longer or shorter"),
                    );
                }
            }
            crate::style::limits(ui, "Edits one line at a time, in its own place. Lines do not wrap and nothing around them moves, so a longer line can cover its neighbor. Characters missing from the font are refused, never replaced. The earlier text can remain recoverable in the file: this is not redaction.");
            let problem = if dialog.face_draft() {
                if dialog.font_file.is_some() {
                    dialog.embedded_change().err()
                } else {
                    dialog.face_change().err()
                }
            } else if dialog.property_draft() {
                dialog.property_change().err()
            } else if dialog.text_changed() {
                dialog.validate().err()
            } else {
                None
            };
            if let Some(problem) = problem {
                ui.colored_label(danger, problem);
            }
            if let Some(error) = &dialog.error {
                ui.colored_label(danger, error);
            }
            });
            ui.horizontal_wrapped(|ui| {
                let ready = enabled && editable;
                let dark = ui.visuals().dark_mode;
                if dialog.selected.is_none() {
                } else if dialog.face_mode {
                    let valid = if dialog.font_file.is_some() {
                        dialog.embedded_change().is_ok()
                    } else {
                        dialog.face_change().is_ok()
                    };
                    apply_face = ui
                        .add_enabled(ready && valid, crate::style::primary("Change font", dark))
                        .clicked();
                } else if dialog.properties_mode {
                    apply_properties = ui
                        .add_enabled(
                            ready && dialog.property_change().is_ok(),
                            crate::style::primary("Change style", dark),
                        )
                        .clicked();
                } else {
                    apply |= ui
                        .add_enabled(
                            ready && dialog.validate().is_ok(),
                            crate::style::primary("Replace text", dark),
                        )
                        .clicked();
                }
                if dialog.has_changes()
                    && ui.add_enabled(enabled, egui::Button::new("Reset")).clicked()
                    && let Some(index) = dialog.selected
                {
                    dialog.select(index);
                }
                let label = if dialog.has_changes() { "Discard draft" } else { "Close" };
                discard = ui
                    .add_enabled(!dialog.submitting, egui::Button::new(label))
                    .clicked();
            });
        });
        if discard {
            self.content_dialog = None;
        } else if apply {
            self.apply_content_text();
        } else if apply_properties {
            self.apply_content_properties();
        } else if apply_face {
            self.apply_content_face();
        } else if let Some(offset) = next {
            self.content_batch(offset);
        }
    }
}
