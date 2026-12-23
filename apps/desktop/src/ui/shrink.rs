//! A smaller file: photos and scans stored with less detail.

use super::{Action, EditorApp};
use crate::worker::{Command, Edit, Shrunk};
use eframe::egui;

pub(super) struct Dialog {
    pub tab: u64,
    revision: u64,
    options: pdf_convert::Shrink,
    pub waiting: bool,
    done: Option<Shrunk>,
    pub error: Option<String>,
}

const RESOLUTIONS: [(&str, Option<u16>); 4] = [
    ("Screen, 100 dpi", Some(100)),
    ("Good, 150 dpi", Some(150)),
    ("Print, 300 dpi", Some(300)),
    ("Keep every dot", None),
];

const LIMITATION: &str = "Text and drawings stay sharp. Pictures in special print colors, black and white scans, and pictures that would not get clearly smaller stay as they are. Each reduction loses some detail, so start from the original when you can.";

fn size(bytes: usize) -> String {
    match bytes.div_ceil(1024) {
        kilobytes @ 0..1024 => format!("{kilobytes} KB"),
        kilobytes => format!("{:.1} MB", kilobytes as f64 / 1024.0),
    }
}

impl EditorApp {
    pub(super) fn open_shrinking(&mut self) {
        if self.busy || !self.pending_saves.is_empty() {
            return;
        }
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
            return;
        };
        self.shrink_dialog = Some(Dialog {
            tab: tab.id,
            revision: tab.status.revision,
            options: pdf_convert::Shrink {
                quality: 75,
                dpi: Some(150),
            },
            waiting: false,
            done: None,
            error: None,
        });
    }

    pub(super) fn pictures_shrunk(&mut self, id: u64, revision: u64, outcome: Shrunk) {
        self.message = if outcome.report.changed == 0 {
            "No picture could be made smaller.".into()
        } else {
            format!(
                "File size: {} before, {} now",
                size(outcome.before),
                size(outcome.after)
            )
        };
        if let Some(dialog) = self
            .shrink_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id)
        {
            dialog.waiting = false;
            dialog.revision = revision;
            dialog.done = Some(outcome);
        }
    }

    pub(super) fn shrink_dialog_ui(&mut self, context: &egui::Context) {
        // The panel comes back with its settings once the pictures are restored.
        if self.shrink_again.is_some() && !self.busy {
            let options = self.shrink_again.take();
            self.open_shrinking();
            if let (Some(dialog), Some(options)) = (&mut self.shrink_dialog, options) {
                dialog.options = options;
            }
        }
        let ready = !self.busy
            && self.pending_saves.is_empty()
            && self.shrink_dialog.as_ref().is_some_and(|dialog| {
                self.selected().is_some_and(|tab| {
                    tab.id == dialog.tab && tab.status.revision == dialog.revision && tab.editable()
                })
            });
        let Some(dialog) = &mut self.shrink_dialog else {
            return;
        };
        let (mut start, mut undo, mut close) = (false, false, false);
        crate::style::tool_panel(context, "Reduce file size").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
                if let Some(done) = dialog.done {
                    result_ui(ui, &done);
                    return;
                }
                ui.label("Stores photos and scans with less detail.");
                ui.add_space(12.0);
                ui.add_enabled_ui(ready && !dialog.waiting, |ui| {
                    let options = &mut dialog.options;
                    ui.weak("Quality of the pictures");
                    ui.add(egui::Slider::new(&mut options.quality, 30..=95));
                    ui.weak(match options.quality {
                        0..50 => "Smallest file, visible flaws",
                        50..70 => "Small file, for reading on a screen",
                        70..85 => "Hardly any visible difference",
                        _ => "Very close to the original",
                    });
                    ui.add_space(12.0);
                    ui.weak("Detail at the size on the page");
                    for (label, dpi) in RESOLUTIONS {
                        ui.radio_value(&mut options.dpi, dpi, label);
                    }
                });
                if !ready && !dialog.waiting {
                    ui.colored_label(
                        danger,
                        "The document changed. Close this panel and start again.",
                    );
                }
                crate::style::limits(ui, LIMITATION);
                if let Some(error) = &dialog.error {
                    ui.colored_label(danger, error);
                }
            });
            ui.horizontal(|ui| {
                if let Some(done) = dialog.done {
                    close = ui
                        .add(crate::style::primary("Done", ui.visuals().dark_mode))
                        .clicked();
                    undo = done.report.changed > 0
                        && ui
                            .add_enabled(ready, egui::Button::new("Undo and change"))
                            .clicked();
                    return;
                }
                start = ui
                    .add_enabled(
                        ready && !dialog.waiting,
                        crate::style::primary("Reduce", ui.visuals().dark_mode),
                    )
                    .clicked();
                close = ui
                    .add_enabled(!dialog.waiting, egui::Button::new("Cancel"))
                    .clicked();
            });
        });
        let options = dialog.options;
        if start {
            let (id, edit) = (
                dialog.tab,
                Edit::ShrinkPictures {
                    revision: dialog.revision,
                    options,
                },
            );
            dialog.error = None;
            let sent = self.send(Command::Edit { id, edit }, "Reducing the pictures…");
            if let Some(dialog) = &mut self.shrink_dialog {
                dialog.waiting = sent;
            }
        }
        if undo {
            self.shrink_dialog = None;
            self.perform(Action::Undo, context);
            self.shrink_again = Some(options);
        }
        if close {
            self.shrink_dialog = None;
        }
    }
}

fn result_ui(ui: &mut egui::Ui, done: &Shrunk) {
    let report = &done.report;
    if report.changed == 0 {
        ui.label(if report.pictures == 0 {
            "This document has no photo or scan that could be made smaller."
        } else {
            "The pictures are already small. Nothing was changed."
        });
        return;
    }
    egui::Grid::new("shrink-result")
        .num_columns(2)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            for (name, bytes) in [("Before", done.before), ("Now", done.after)] {
                ui.weak(name);
                ui.label(egui::RichText::new(size(bytes)).size(20.0));
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    if done.after < done.before {
        let saved = (done.before - done.after) * 100 / done.before.max(1);
        ui.label(format!(
            "{saved}% smaller, {} changed",
            crate::style::count(report.changed, "picture")
        ));
    }
    ui.label("Look at the pages, then save the document as a new file.");
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::robot::Robot;

    /// One page showing a fine photo.
    fn photo(directory: &std::path::Path) -> std::path::PathBuf {
        let mut noise = 7u32;
        let rgba: Vec<u8> = (0..900 * 900)
            .flat_map(|at| {
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let grain = (noise >> 28) as u8;
                [(at % 900 / 4) as u8, (at / 3600) as u8 + grain, 90, 255]
            })
            .collect();
        let png = pdf_convert::encode_picture(
            &rgba,
            900,
            900,
            pdf_convert::PictureFormat::Png,
            Some(300),
        )
        .unwrap();
        let pdf = pdf_convert::images_to_pages(&[&png], pdf_convert::PageSize::Fit).unwrap();
        let path = directory.join("photo.pdf");
        std::fs::write(&path, pdf.document.verified_bytes().unwrap()).unwrap();
        path
    }

    #[test]
    fn a_photo_gets_smaller_and_undo_restores_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = photo(directory.path());
        let original = std::fs::metadata(&path).unwrap().len() as usize;
        let mut robot = Robot::open(path.to_str().unwrap());
        robot.app.open_shrinking();
        robot.step(vec![]);
        robot.step(vec![]);
        robot.click_label("Screen, 100 dpi");
        robot.click_label("Reduce");
        robot.wait("the smaller file", |app| {
            app.shrink_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.done.is_some())
        });
        let done = robot.app.shrink_dialog.as_ref().unwrap().done.unwrap();
        assert!(done.after * 5 < done.before, "{done:?}");
        assert!(robot.shows("% smaller, 1 picture changed"));
        let small = robot.saved();
        assert!(small.len() * 5 < original);

        robot.click_label("Undo and change");
        robot.wait("the settings", |app| {
            !app.busy && app.shrink_dialog.is_some() && app.shrink_again.is_none()
        });
        let dialog = robot.app.shrink_dialog.as_ref().unwrap();
        assert!(dialog.done.is_none());
        assert_eq!(dialog.options.dpi, Some(100), "the settings stay");
        assert!(robot.saved().len() * 2 > original);
        assert_eq!(std::fs::metadata(&path).unwrap().len() as usize, original);
    }

    #[test]
    fn a_document_without_photos_says_so_and_stays_clean() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.open_shrinking();
        robot.step(vec![]);
        robot.step(vec![]);
        robot.click_label("Reduce");
        robot.wait("the answer", |app| {
            app.shrink_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.done.is_some())
        });
        assert!(robot.shows("no photo or scan"));
        assert!(!robot.app.tabs[0].status.dirty);
    }
}
