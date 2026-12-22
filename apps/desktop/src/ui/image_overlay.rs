use super::{EditorApp, text_overlay::placement::PageMap};
use crate::{
    state::FormsReadKey,
    worker::{Command, Edit},
};
use eframe::egui;
use std::path::PathBuf;
mod instances;
mod placement;
mod redaction;
pub(super) struct Dialog {
    pub key: FormsReadKey,
    pub request: pdf_core::ImageOverlay,
    replacement_mode: bool,
    redaction_mode: bool,
    removal_selections: Vec<pdf_core::ImageSelection>,
    removal_confirmed: bool,
    expected_copy: Option<u64>,
    removal_report: Option<pdf_core::ImageRedactionReport>,
    visual_signature: bool,
    instances: Vec<pdf_core::ImageInstance>,
    selected_instance: Option<usize>,
    initial: [f64; 4],
    bounds: [f64; 4],
    image_file: Option<PathBuf>,
    pub submitting: bool,
    pub stale: bool,
    pub error: Option<String>,
    pub canvas_mode: bool,
    gesture: Option<placement::Gesture>,
}
impl Dialog {
    pub fn has_changes(&self) -> bool {
        !self.removal_selections.is_empty()
            || self.image_file.is_some()
            || self.request.rectangle != self.initial
            || self.request.rotation != 0
    }
    fn validate(&self) -> Result<(), &'static str> {
        if self.image_file.is_none() {
            return Err("Choose a PNG or JPEG image.");
        }
        if self.replacement_mode {
            let image = self
                .selected_instance
                .and_then(|index| self.instances.get(index))
                .ok_or("Select an existing image instance.")?;
            if !image.replaceable {
                return Err("This image instance is structurally read-only.");
            }
            return Ok(());
        }
        let [x0, y0, x1, y1] = self.request.rectangle;
        if self
            .request
            .rectangle
            .iter()
            .any(|value| !value.is_finite())
            || x0 >= x1
            || y0 >= y1
            || x0 < self.bounds[0]
            || y0 < self.bounds[1]
            || x1 > self.bounds[2]
            || y1 > self.bounds[3]
        {
            return Err("Choose a nonempty rectangle within the visible page.");
        }
        if !matches!(self.request.rotation, 0 | 90 | 180 | 270) {
            return Err("Image rotation must be 0, 90, 180 or 270 degrees.");
        }
        Ok(())
    }
}
impl EditorApp {
    pub(super) fn open_image_signature(&mut self) {
        if self.image_dialog.is_some() {
            return;
        }
        self.open_image_overlay();
        if let Some(dialog) = self.image_dialog.as_mut() {
            dialog.visual_signature = true;
        }
    }
    pub(super) fn open_image_overlay(&mut self) {
        if self.busy || !self.pending_saves.is_empty() || self.has_page_content_dialog() {
            return;
        }
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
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
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return;
        }
        let initial = [
            bounds[0] + w * 0.1,
            bounds[1] + h * 0.1,
            bounds[0] + w * 0.4,
            bounds[1] + h * 0.4,
        ];
        let id = tab.id;
        let revision = tab.status.revision;
        let page = page.number;
        let Some(generation) = self.forms_generation.checked_add(1) else {
            self.message = "Draft counter exhausted".into();
            return;
        };
        self.forms_generation = generation;
        self.image_dialog = Some(Dialog {
            key: FormsReadKey {
                tab: id,
                revision,
                generation,
            },
            request: pdf_core::ImageOverlay {
                page,
                rectangle: initial,
                rotation: 0,
            },
            replacement_mode: false,
            redaction_mode: false,
            removal_selections: Vec::new(),
            removal_confirmed: false,
            expected_copy: None,
            removal_report: None,
            visual_signature: false,
            instances: vec![],
            selected_instance: None,
            initial,
            bounds,
            image_file: None,
            submitting: false,
            stale: false,
            error: None,
            canvas_mode: true,
            gesture: None,
        });
    }
    pub(super) fn image_current(&self) -> bool {
        self.image_dialog.as_ref().is_some_and(|dialog| {
            !dialog.stale
                && self.active == Some(dialog.key.tab)
                && self.tabs.iter().any(|tab| {
                    tab.id == dialog.key.tab
                        && tab.status.revision == dialog.key.revision
                        && tab.page + 1 == dialog.request.page as usize
                        && tab.editable()
                })
        })
    }
    pub(super) fn apply_image_overlay(&mut self) -> bool {
        if self.busy || !self.pending_saves.is_empty() || !self.image_current() {
            return false;
        }
        let Some(dialog) = self
            .image_dialog
            .as_ref()
            .filter(|dialog| !dialog.submitting && dialog.validate().is_ok())
        else {
            return false;
        };
        let Some(image_file) = dialog.image_file.clone() else {
            return false;
        };
        let command = Command::Edit {
            id: dialog.key.tab,
            edit: if dialog.replacement_mode {
                let Some(image) = dialog
                    .selected_instance
                    .and_then(|index| dialog.instances.get(index))
                else {
                    return false;
                };
                Edit::ReplaceImage {
                    key: dialog.key,
                    selection: image.selection.clone(),
                    image_file,
                }
            } else {
                Edit::ImageOverlay {
                    key: dialog.key,
                    overlay: dialog.request.clone(),
                    image_file,
                }
            },
        };
        let message = if dialog.replacement_mode {
            "Decoding and replacing selected image locally…"
        } else if dialog.visual_signature {
            "Decoding and adding visual signature image locally…"
        } else {
            "Decoding and inserting image locally…"
        };
        if !self.send(command, message) {
            return false;
        }
        if let Some(dialog) = self.image_dialog.as_mut() {
            dialog.submitting = true;
            dialog.error = None;
            dialog.gesture = None;
        }
        true
    }
    pub(super) fn image_overlay_dialog(&mut self, context: &egui::Context) {
        if self.image_dialog.as_ref().is_some_and(|d| d.redaction_mode) {
            self.image_redaction_dialog(context);
            return;
        }
        if self.close_target.is_some() {
            return;
        }
        if !self.image_current()
            && let Some(dialog) = self.image_dialog.as_mut()
        {
            dialog.stale = true;
            dialog.gesture = None;
        }
        let Some(dialog) = self.image_dialog.as_mut() else {
            return;
        };
        let enabled =
            !dialog.submitting && !dialog.stale && !self.busy && self.pending_saves.is_empty();
        let mut pick = false;
        let mut apply = false;
        let mut discard = false;
        let title = if dialog.replacement_mode {
            "Replace an image"
        } else if dialog.visual_signature {
            "Add a signature image"
        } else {
            "Insert an image"
        };
        crate::style::tool_panel(context, title).show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
            if dialog.replacement_mode {
                ui.label("Choose an image of this page, then the picture that takes its place. Size and position stay the same.");
                instances::controls(dialog, ui, enabled);
            }
            let name = dialog.image_file.as_ref().map(|path| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(enabled, egui::Button::new("Choose picture…"))
                    .clicked()
                {
                    pick = true;
                }
                ui.label(name.as_deref().unwrap_or("PNG or JPEG"));
            });
            if !dialog.replacement_mode {
                ui.label("Drag on the page to place it. Drag a corner to resize it.");
                ui.add_enabled_ui(enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Rotation").weak());
                        for rotation in [0, 90, 180, 270] {
                            ui.selectable_value(
                                &mut dialog.request.rotation,
                                rotation,
                                format!("{rotation}°"),
                            );
                        }
                    });
                    egui::CollapsingHeader::new("Exact position")
                        .id_salt("image-position")
                        .show(ui, |ui| {
                            egui::Grid::new("image-coordinate-grid").num_columns(2).show(ui, |ui| {
                                for (label, value) in ["Left", "Bottom", "Right", "Top"]
                                    .into_iter()
                                    .zip(dialog.request.rectangle.iter_mut())
                                {
                                    let label = ui.label(label);
                                    ui.add(egui::DragValue::new(value).speed(1.0).suffix(" pt"))
                                        .labelled_by(label.id);
                                    ui.end_row();
                                }
                            });
                        });
                });
            }
            crate::style::limits(ui, if dialog.replacement_mode {
                "The new picture is stretched to the old one's frame. PNG or JPEG up to 32 MiB, 8192 pixels per side and 8 million pixels. The old picture can remain in the file: this is not redaction."
            } else {
                "PNG or JPEG up to 32 MiB, 8192 pixels per side and 8 million pixels. The picture fills the frame and can stretch. Its own metadata is kept. Tagged pages are refused for now."
            });
            if dialog.visual_signature {
                ui.small("This is a picture, not a certified digital signature.");
            }
            if let Some(error) = &dialog.error {
                ui.colored_label(danger, error);
            }
            if dialog.stale {
                ui.colored_label(danger, "The document changed. Discard this image and start again.");
            }
            if dialog.image_file.is_some() && let Err(reason) = dialog.validate() {
                ui.colored_label(danger, reason);
            }
            });
            ui.horizontal_wrapped(|ui| {
                let label = if dialog.replacement_mode {
                    "Replace image"
                } else if dialog.visual_signature {
                    "Add signature"
                } else {
                    "Insert image"
                };
                apply = ui
                    .add_enabled(
                        enabled && dialog.validate().is_ok(),
                        crate::style::primary(label, ui.visuals().dark_mode),
                    )
                    .clicked();
                discard = ui
                    .add_enabled(!dialog.submitting, egui::Button::new("Discard image"))
                    .clicked();
            });
        });
        if pick
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("PNG/JPEG image", &["png", "jpg", "jpeg"])
                .pick_file()
            && let Some(dialog) = self.image_dialog.as_mut()
        {
            dialog.image_file = Some(path);
            dialog.error = None;
        }
        if apply {
            self.apply_image_overlay();
        }
        if discard {
            self.image_dialog = None;
        }
    }
}
#[cfg(test)]
mod tests;
