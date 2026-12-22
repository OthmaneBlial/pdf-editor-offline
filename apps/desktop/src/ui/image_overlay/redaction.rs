use super::{EditorApp, instances};
use crate::{
    state::{DocumentStatus, FormsReadKey, Tab},
    worker::Command,
};
use eframe::egui;
use std::path::PathBuf;

impl EditorApp {
    pub(in crate::ui) fn open_image_redaction(&mut self) {
        if self.image_dialog.is_some() || self.tabs.len() >= crate::worker::MAX_TABS {
            return;
        }
        self.open_image_replacement();
        if let Some(d) = self.image_dialog.as_mut() {
            d.redaction_mode = true;
        }
    }
    fn apply_image_redaction(&mut self) -> bool {
        if self.busy
            || !self.pending_saves.is_empty()
            || !self.image_current()
            || self.tabs.len() >= crate::worker::MAX_TABS
            || self.next_id == 0
            || self.next_id == u64::MAX
        {
            return false;
        }
        let Some(d) = self.image_dialog.as_ref().filter(|d| {
            d.redaction_mode
                && !d.submitting
                && d.removal_report.is_none()
                && d.removal_confirmed
                && !d.removal_selections.is_empty()
                && d.removal_selections.len() <= 10000
        }) else {
            return false;
        };
        let command = Command::RedactImages {
            key: d.key,
            new_id: self.next_id,
            selections: d.removal_selections.clone(),
        };
        if !self.send(
            command,
            "Removing and verifying complete selected image assets in a separate copy…",
        ) {
            return false;
        }
        if let Some(d) = self.image_dialog.as_mut() {
            d.submitting = true;
            d.expected_copy = Some(self.next_id);
            d.error = None;
        }
        self.next_id += 1;
        true
    }
    pub(in crate::ui) fn accept_images_redacted(
        &mut self,
        key: FormsReadKey,
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: pdf_core::ImageRedactionReport,
        context: &egui::Context,
    ) {
        let expected = self.image_current()
            && self
                .image_dialog
                .as_ref()
                .is_some_and(|d| d.redaction_mode && d.key == key && d.expected_copy == Some(id));
        if !expected
            || id == 0
            || id == u64::MAX
            || self.tabs.len() >= crate::worker::MAX_TABS
            || self.tabs.iter().any(|t| t.id == id)
            || !status.dirty
            || status.can_undo
            || status.can_redo
            || !report.full_rewrite
            || report.removed_image_objects == 0
        {
            self.message =
                "Unexpected or stale image-removal result ignored; existing tabs retained.".into();
            if let Some(d) = self.image_dialog.as_mut().filter(|d| d.key == key) {
                d.submitting = false;
                d.expected_copy = None;
                d.error = Some(self.message.clone());
            }
            return;
        }
        let mut tab = Tab::new(id, path, status);
        tab.set_device_ratio(context.pixels_per_point());
        self.tabs.push(tab);
        self.active = Some(id);
        self.next_id = self.next_id.max(id + 1);
        if let Some(d) = self.image_dialog.as_mut() {
            d.removal_report = Some(report);
            d.removal_selections.clear();
            d.removal_confirmed = false;
            d.expected_copy = None;
            d.submitting = false;
        }
        self.message="Verified image-removed copy created in an unsaved tab. Original files, tabs and recovery copies remain.".into();
    }
    pub(super) fn image_redaction_dialog(&mut self, context: &egui::Context) {
        if self.close_target.is_some() {
            return;
        }
        let current = self.image_current();
        let page_count = self
            .tabs
            .iter()
            .find(|t| {
                self.image_dialog
                    .as_ref()
                    .is_some_and(|d| d.key.tab == t.id)
            })
            .map_or(0, |t| t.status.info.page_count);
        let Some(d) = self.image_dialog.as_mut() else {
            return;
        };
        if !current && d.removal_report.is_none() {
            d.stale = true;
        }
        let enabled = current && !d.submitting && !self.busy && self.pending_saves.is_empty();
        let mut page_change = None;
        let mut apply = false;
        let mut discard = false;
        crate::style::tool_panel(context, "Redact images").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            if let Some(report) = &d.removal_report {
                ui.label(format!(
                    "{} images removed from {} places. Save the new tab as a new file.",
                    report.removed_image_objects,
                    report.removed_draws.len()
                ));
                let cleanup = &report.cleanup;
                egui::Grid::new("image-redaction-report").num_columns(2).show(ui, |ui| {
                    for (name, count) in [
                        ("Image masks", report.removed_mask_objects),
                        ("Document properties", cleanup.info_links_removed),
                        ("XMP metadata", cleanup.xmp_links_removed),
                        ("Embedded file lists", cleanup.embedded_file_name_trees_removed),
                        ("Associated files", cleanup.associated_file_links_removed),
                        ("Attachment icons", cleanup.attachment_annotations_removed.len()),
                        ("Actions", cleanup.action_links_removed),
                        ("Automatic triggers", cleanup.automatic_triggers_removed),
                    ] {
                        if count > 0 {
                            ui.label(name);
                            ui.label(format!("{count} removed"));
                            ui.end_row();
                        }
                    }
                });
                crate::style::limits(ui, &report.limitations.join(" "));
                if ui.button("Close").clicked() {
                    discard = true;
                }
                return;
            }
            crate::style::body(ui, |ui| {
            ui.label("Pick each image to remove, on every page where it appears. The result is a new copy.");
            ui.horizontal(|ui| {
                use crate::{icons, style::icon_button};
                let page = d.request.page;
                if icon_button(ui, icons::CHEVRON_LEFT, "Previous page", enabled && page > 1, false).clicked() {
                    page_change = Some(page - 1);
                }
                ui.label(format!("Page {page} of {page_count}"));
                let more = enabled && (page as usize) < page_count;
                if icon_button(ui, icons::CHEVRON_RIGHT, "Next page", more, false).clicked() {
                    page_change = Some(page + 1);
                }
            });
            instances::controls(d, ui, enabled);
            let candidate = d
                .selected_instance
                .and_then(|i| d.instances.get(i))
                .filter(|image| image.replaceable)
                .map(|image| image.selection.clone());
            if ui
                .add_enabled(enabled && candidate.is_some(), egui::Button::new("Add to the list"))
                .clicked()
                && let Some(selection) = candidate
            {
                if d.removal_selections.len() >= 10000 {
                    d.error = Some("The list is full: at most 10000 images.".into());
                } else if !d.removal_selections.contains(&selection) {
                    d.removal_selections.push(selection);
                    d.removal_confirmed = false;
                }
            }
            if !d.removal_selections.is_empty() {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    for (index, selection) in d.removal_selections.iter().enumerate() {
                        ui.label(format!(
                            "{}. Page {}, image {}",
                            index + 1,
                            selection.page,
                            selection.image_id.0
                        ));
                    }
                });
                if ui.add_enabled(enabled, egui::Button::new("Clear the list")).clicked() {
                    d.removal_selections.clear();
                    d.removal_confirmed = false;
                }
            }
            ui.add_enabled(
                enabled,
                egui::Checkbox::new(&mut d.removal_confirmed, "Also remove document properties, attachments and actions"),
            );
            crate::style::limits(ui, "Removes whole images, not a part of one. Works on simple pages for now: 8-bit RGB or gray images without JPEG or color profiles, next to standard text. Other pages are refused. If an image is used in several places, add them all. The original file and its history still contain the images.");
            if d.stale {
                ui.colored_label(danger, "The document changed. Cancel and start again.");
            }
            if let Some(error) = &d.error {
                ui.colored_label(danger, error);
            }
            });
            ui.horizontal_wrapped(|ui| {
                let ready = enabled
                    && d.removal_confirmed
                    && !d.removal_selections.is_empty()
                    && self.tabs.len() < crate::worker::MAX_TABS;
                apply = ui
                    .add_enabled(ready, crate::style::primary("Create redacted copy", ui.visuals().dark_mode))
                    .clicked();
                discard = ui
                    .add_enabled(!d.submitting, egui::Button::new("Discard image"))
                    .clicked();
            });
        });
        if let Some(page) = page_change {
            let Some(key) = self.image_dialog.as_ref().map(|d| d.key) else {
                return;
            };
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == key.tab) {
                tab.set_page(page as usize - 1);
            }
            if let Some(d) = self.image_dialog.as_mut() {
                d.request.page = page;
                d.instances.clear();
                d.selected_instance = None;
                d.error = None;
            }
            self.send(
                Command::ImageInstances { key, page },
                "Reading image instances on the selected page…",
            );
        }
        if apply {
            self.apply_image_redaction();
        }
        if discard {
            self.image_dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    fn frame(
        app: &mut EditorApp,
        context: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 1000.0),
                )),
                events,
                ..Default::default()
            },
            |_| app.image_redaction_dialog(context),
        );
        output.textures_delta.clear();
        output
    }
    fn click(app: &mut EditorApp, context: &egui::Context, label: &str) {
        frame(app, context, vec![]);
        let out = frame(app, context, vec![]);
        let position = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t)
                    if t.galley.job.text == label
                        && s.clip_rect
                            .contains_rect(t.galley.rect.translate(t.pos.to_vec2())) =>
                {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing visible {label}"));
        for pressed in [true, false] {
            frame(
                app,
                context,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    fn settle(app: &mut EditorApp, context: &egui::Context) {
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs(pdf_worker::CPU_SECONDS + 5);
        while app.busy && std::time::Instant::now() < deadline {
            app.poll(context);
            std::thread::yield_now();
        }
        assert!(!app.busy, "{}", app.message);
    }
    #[test]
    fn actual_multi_page_selection_confirmation_failure_and_draft_guards() {
        let context = egui::Context::default();
        let mut app = super::super::tests::editor(&context);
        app.image_dialog = None;
        app.open_image_redaction();
        settle(&mut app, &context);
        let key = app.image_dialog.as_ref().unwrap().key;
        let source = crate::worker::image_redaction_tests::fixture::fixture();
        let pdf = pdf_core::PdfDocument::from_bytes(&source, None).unwrap();
        app.accept_image_instances(key, 1, pdf.list_image_instances(1).unwrap());
        click(&mut app, &context, "Add to the list");
        assert_eq!(
            app.image_dialog.as_ref().unwrap().removal_selections.len(),
            1
        );
        assert!(app.has_tab_draft(key.tab));
        assert!(app.needs_exit_guard());
        assert!(!app.apply_image_redaction());
        click(&mut app, &context, &crate::icons::CHEVRON_RIGHT.to_string());
        settle(&mut app, &context);
        app.accept_image_instances(key, 2, pdf.list_image_instances(2).unwrap());
        click(&mut app, &context, "Add to the list");
        assert_eq!(
            app.image_dialog.as_ref().unwrap().removal_selections.len(),
            2
        );
        click(
            &mut app,
            &context,
            "Also remove document properties, attachments and actions",
        );
        assert!(app.image_dialog.as_ref().unwrap().removal_confirmed);
        app.tabs[0].status.revision = 1;
        assert!(!app.apply_image_redaction());
        assert_eq!(
            app.image_dialog.as_ref().unwrap().removal_selections.len(),
            2
        );
        app.tabs[0].status.revision = 0;
        // This controls fixture has no actor document: real dispatch must fail
        // visibly and retain the confirmed selections instead of inventing a tab.
        click(&mut app, &context, "Create redacted copy");
        assert!(app.image_dialog.as_ref().unwrap().submitting);
        settle(&mut app, &context);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(
            app.image_dialog.as_ref().unwrap().removal_selections.len(),
            2
        );
        assert!(app.image_dialog.as_ref().unwrap().error.is_some());
        assert!(!app.image_dialog.as_ref().unwrap().submitting);
        click(&mut app, &context, "Clear the list");
        assert!(
            app.image_dialog
                .as_ref()
                .unwrap()
                .removal_selections
                .is_empty()
        );
        assert!(!app.image_dialog.as_ref().unwrap().removal_confirmed);
        click(&mut app, &context, "Discard image");
        assert!(app.image_dialog.is_none());
    }
    #[test]
    fn only_expected_copy_is_accepted_and_original_tab_is_retained() {
        let context = egui::Context::default();
        let mut app = super::super::tests::editor(&context);
        app.image_dialog = None;
        app.open_image_redaction();
        settle(&mut app, &context);
        let key = app.image_dialog.as_ref().unwrap().key;
        let source = crate::worker::image_redaction_tests::fixture::fixture();
        let selections = crate::worker::image_redaction_tests::fixture::selections(&source);
        let pdf = pdf_core::PdfDocument::from_bytes(&source, None).unwrap();
        let (copy, report) = pdf.redact_images_copy(&selections).unwrap();
        app.image_dialog.as_mut().unwrap().expected_copy = Some(2);
        let status = || DocumentStatus {
            info: copy.info().unwrap(),
            dirty: true,
            can_undo: false,
            can_redo: false,
            revision: 0,
        };
        app.accept_images_redacted(
            key,
            3,
            PathBuf::from("wrong.pdf"),
            status(),
            report.clone(),
            &context,
        );
        assert_eq!(app.tabs.len(), 1);
        app.image_dialog.as_mut().unwrap().expected_copy = Some(2);
        app.accept_images_redacted(
            key,
            2,
            PathBuf::from("copy.pdf"),
            status(),
            report,
            &context,
        );
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active, Some(2));
        assert_eq!(app.tabs[0].id, key.tab);
        assert!(app.image_dialog.as_ref().unwrap().removal_report.is_some());
        assert!(
            app.image_dialog
                .as_ref()
                .unwrap()
                .removal_selections
                .is_empty()
        );
        frame(&mut app, &context, vec![]);
        click(&mut app, &context, "Close");
        assert!(app.image_dialog.is_none());
    }
}
