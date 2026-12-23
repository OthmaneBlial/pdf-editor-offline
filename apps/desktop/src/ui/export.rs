//! Save pages as pictures, the pictures of a document, or its text.

use super::EditorApp;
use crate::worker::{Command, ExportTarget};
use eframe::egui;
use pdf_convert::PictureFormat;
use pdf_core::TextFormat;
use pdf_worker::document::ExportRequest;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Pages,
    Pictures,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    All,
    Current,
    Some,
}

/// Work that goes page by page, so that it can stop at any time.
struct Run {
    folder: PathBuf,
    stem: String,
    left: VecDeque<u32>,
    total: usize,
    files: usize,
    left_out: usize,
    seen: Vec<[u8; 32]>,
    stop: bool,
}

pub(super) struct Dialog {
    pub tab: u64,
    revision: u64,
    what: What,
    which: Which,
    pages: String,
    dpi: u16,
    jpeg: bool,
    quality: u8,
    markdown: bool,
    run: Option<Run>,
    pub waiting: bool,
    done: Option<String>,
    pub error: Option<String>,
}

const LIMITATION: &str = "Pictures inside the document are saved as PNG files at their own size, each one once. Titles, lists and tables in Markdown are found by letter size, bullets and position, so check them. A scanned page has no text to export.";

/// A folder that does not exist yet, next to the others.
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    for number in 1..1000 {
        let folder = if number == 1 {
            parent.join(name)
        } else {
            parent.join(format!("{name} {number}"))
        };
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("The folder could not be made: {error}")),
        }
    }
    Err("There are too many folders with this name. Choose another place.".into())
}

impl EditorApp {
    pub(super) fn open_export(&mut self) {
        if self.busy {
            return;
        }
        let Some(tab) = self.selected().filter(|tab| !tab.status.info.encrypted) else {
            return;
        };
        self.export_dialog = Some(Dialog {
            tab: tab.id,
            revision: tab.status.revision,
            what: What::Pages,
            which: Which::All,
            pages: String::new(),
            dpi: 150,
            jpeg: false,
            quality: 85,
            markdown: true,
            run: None,
            waiting: false,
            done: None,
            error: None,
        });
    }

    fn export_stem(&self, id: u64) -> String {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .and_then(|tab| tab.path.file_stem())
            .map_or_else(
                || "document".into(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    fn export_pages(&self) -> Result<Vec<u32>, String> {
        let dialog = self.export_dialog.as_ref().ok_or("")?;
        let tab = self
            .selected()
            .filter(|tab| tab.id == dialog.tab)
            .ok_or("")?;
        let count = tab.status.info.page_count;
        match dialog.which {
            Which::All => Ok((1..=count as u32).collect()),
            Which::Current => Ok(vec![tab.page as u32 + 1]),
            Which::Some => pdf_core::selection::parse_unique(&dialog.pages, count)
                .map_err(|_| "Enter page numbers of this document, such as 1-3, 5.".into()),
        }
    }

    /// Start with the place the person chose: a folder, or a file for text.
    fn start_export(&mut self, place: PathBuf) {
        let pages = match self.export_pages() {
            Ok(pages) => pages,
            Err(error) => {
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.error = Some(error);
                }
                return;
            }
        };
        let Some((id, what)) = self
            .export_dialog
            .as_ref()
            .map(|dialog| (dialog.tab, dialog.what))
        else {
            return;
        };
        let stem = self.export_stem(id);
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        dialog.error = None;
        dialog.done = None;
        if what == What::Text {
            let request = ExportRequest::Text {
                pages,
                format: if dialog.markdown {
                    TextFormat::Markdown
                } else {
                    TextFormat::Plain
                },
            };
            let command = Command::Export {
                id,
                revision: dialog.revision,
                request,
                target: ExportTarget::File(place),
                seen: vec![],
            };
            let sent = self.send(command, "Exporting the text…");
            if let Some(dialog) = &mut self.export_dialog {
                dialog.waiting = sent;
            }
            return;
        }
        let name = match what {
            What::Pages => format!("{stem} pages"),
            _ => format!("{stem} pictures"),
        };
        match new_folder(&place, &name) {
            Ok(folder) => {
                dialog.run = Some(Run {
                    folder,
                    stem,
                    total: pages.len(),
                    left: pages.into(),
                    files: 0,
                    left_out: 0,
                    seen: vec![],
                    stop: false,
                });
                self.continue_export();
            }
            Err(error) => dialog.error = Some(error),
        }
    }

    /// Send the next page, or end the work.
    fn continue_export(&mut self) {
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        let Some(run) = &mut dialog.run else {
            return;
        };
        let next = (!run.stop).then(|| run.left.pop_front()).flatten();
        let Some(page) = next else {
            let files = crate::style::count(run.files, "file");
            let mut text = if run.files == 0 && !run.stop {
                // An empty folder helps nobody. This never removes a folder with files.
                let _ = std::fs::remove_dir(&run.folder);
                "These pages show no pictures.".to_owned()
            } else if run.stop {
                format!("Stopped. {files} saved in {}", run.folder.display())
            } else {
                format!("{files} saved in {}", run.folder.display())
            };
            if run.left_out > 0 {
                text.push_str(&format!(
                    ". {} could not be read.",
                    crate::style::count(run.left_out, "picture")
                ));
            }
            dialog.run = None;
            self.message.clone_from(&text);
            dialog.done = Some(text);
            return;
        };
        let request = match dialog.what {
            What::Pages => ExportRequest::Page {
                page,
                dpi: dialog.dpi,
                format: if dialog.jpeg {
                    PictureFormat::Jpeg(dialog.quality)
                } else {
                    PictureFormat::Png
                },
            },
            _ => ExportRequest::Pictures { page },
        };
        let command = Command::Export {
            id: dialog.tab,
            revision: dialog.revision,
            request,
            target: ExportTarget::Folder {
                folder: run.folder.clone(),
                stem: run.stem.clone(),
            },
            seen: std::mem::take(&mut run.seen),
        };
        let sent = self.send(command, "Exporting…");
        if let Some(dialog) = &mut self.export_dialog {
            dialog.waiting = sent;
            if !sent {
                dialog.run = None;
            }
        }
    }

    pub(super) fn accept_exported(
        &mut self,
        id: u64,
        files: &[PathBuf],
        left_out: usize,
        seen: Vec<[u8; 32]>,
    ) {
        let Some(dialog) = self
            .export_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.waiting)
        else {
            return;
        };
        dialog.waiting = false;
        if let Some(run) = &mut dialog.run {
            run.files += files.len();
            run.left_out += left_out;
            run.seen = seen;
            self.continue_export();
        } else {
            let text = files
                .first()
                .map(|file| format!("Saved as {}", file.display()))
                .unwrap_or_default();
            self.message.clone_from(&text);
            dialog.done = Some(text);
        }
    }

    /// Whether the error belonged to an export.
    pub(super) fn export_refused(&mut self, id: u64, message: &str) -> bool {
        let Some(dialog) = self
            .export_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.waiting)
        else {
            return false;
        };
        dialog.waiting = false;
        let mut text = message.to_owned();
        if let Some(run) = dialog.run.take() {
            if run.files == 0 {
                let _ = std::fs::remove_dir(&run.folder);
            } else {
                text = format!(
                    "{message} {} saved before that in {}",
                    crate::style::count(run.files, "file"),
                    run.folder.display()
                );
            }
        }
        dialog.error = Some(text);
        self.message = "The export stopped.".into();
        true
    }

    pub(super) fn export_dialog_ui(&mut self, context: &egui::Context) {
        let pages = self.export_pages();
        let current = self.export_dialog.as_ref().is_some_and(|dialog| {
            self.selected()
                .is_some_and(|tab| tab.id == dialog.tab && tab.status.revision == dialog.revision)
        });
        let busy = self.busy;
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        let working = dialog.waiting || dialog.run.is_some();
        let (mut start, mut close) = (false, false);
        crate::style::tool_panel(context, "Export").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
                ui.add_enabled_ui(!working && current, |ui| {
                    let before = (dialog.what, dialog.which);
                    ui.radio_value(&mut dialog.what, What::Pages, "Pages as pictures");
                    ui.radio_value(
                        &mut dialog.what,
                        What::Pictures,
                        "Pictures inside the document",
                    );
                    ui.radio_value(&mut dialog.what, What::Text, "Text");
                    ui.add_space(12.0);
                    ui.weak("From");
                    ui.radio_value(&mut dialog.which, Which::All, "All pages");
                    ui.radio_value(&mut dialog.which, Which::Current, "This page");
                    ui.radio_value(&mut dialog.which, Which::Some, "Some pages");
                    if dialog.which == Which::Some {
                        crate::style::field(ui, "Pages", |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut dialog.pages)
                                    .hint_text("1-3, 5")
                                    .char_limit(4096)
                                    .margin(crate::style::FIELD)
                                    .desired_width(f32::INFINITY),
                            )
                        });
                        if let (Err(error), false) = (&pages, dialog.pages.trim().is_empty()) {
                            ui.colored_label(danger, error);
                        }
                    }
                    ui.add_space(12.0);
                    match dialog.what {
                        What::Pages => {
                            ui.weak("Resolution");
                            for (label, dpi) in [
                                ("Screen, 96 dpi", 96),
                                ("Good, 150 dpi", 150),
                                ("Print, 300 dpi", 300),
                            ] {
                                ui.radio_value(&mut dialog.dpi, dpi, label);
                            }
                            ui.add_space(12.0);
                            ui.weak("File type");
                            ui.radio_value(&mut dialog.jpeg, false, "PNG, exact");
                            ui.radio_value(&mut dialog.jpeg, true, "JPEG, smaller");
                            if dialog.jpeg {
                                ui.add(
                                    egui::Slider::new(&mut dialog.quality, 30..=100)
                                        .text("Quality"),
                                );
                            }
                        }
                        What::Text => {
                            ui.weak("File type");
                            ui.radio_value(
                                &mut dialog.markdown,
                                true,
                                "Markdown, with titles and lists",
                            );
                            ui.radio_value(&mut dialog.markdown, false, "Plain text");
                        }
                        What::Pictures => {}
                    }
                    if before != (dialog.what, dialog.which) {
                        dialog.done = None;
                        dialog.error = None;
                    }
                });
                if !current {
                    ui.colored_label(
                        danger,
                        "The document changed. Close this panel and start again.",
                    );
                }
                if let Some(run) = &dialog.run {
                    ui.add_space(12.0);
                    let done = run.total - run.left.len();
                    ui.add(
                        egui::ProgressBar::new(done as f32 / run.total.max(1) as f32)
                            .fill(crate::style::palette(ui.visuals().dark_mode).selection)
                            .desired_height(6.0),
                    );
                    ui.label(format!("Page {done} of {}", run.total));
                }
                if let Some(text) = &dialog.done {
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(text).wrap());
                }
                if let Some(error) = &dialog.error {
                    ui.add_space(12.0);
                    ui.colored_label(danger, error);
                }
                crate::style::limits(ui, LIMITATION);
            });
            ui.horizontal(|ui| {
                if let Some(run) = &mut dialog.run {
                    if ui
                        .add_enabled(!run.stop, egui::Button::new("Stop"))
                        .clicked()
                    {
                        run.stop = true;
                    }
                    return;
                }
                let label = if dialog.what == What::Text {
                    "Save as…"
                } else {
                    "Choose a folder…"
                };
                start = ui
                    .add_enabled(
                        current && !busy && !working && pages.is_ok(),
                        crate::style::primary(label, ui.visuals().dark_mode),
                    )
                    .clicked();
                close = ui
                    .add_enabled(!working, egui::Button::new("Close"))
                    .clicked();
            });
        });
        if close {
            self.export_dialog = None;
        }
        if start && let Some(place) = self.export_place() {
            self.start_export(place);
        }
    }

    fn export_place(&self) -> Option<PathBuf> {
        let dialog = self.export_dialog.as_ref()?;
        let tab = self.tabs.iter().find(|tab| tab.id == dialog.tab)?;
        let mut picker = rfd::FileDialog::new();
        if let Some(parent) = tab.path.parent().filter(|parent| parent.is_dir()) {
            picker = picker.set_directory(parent);
        }
        if dialog.what != What::Text {
            return picker.pick_folder();
        }
        let (label, extension) = if dialog.markdown {
            ("Markdown", "md")
        } else {
            ("Text", "txt")
        };
        picker
            .add_filter(label, &[extension])
            .set_file_name(format!("{}.{extension}", self.export_stem(dialog.tab)))
            .save_file()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::robot::Robot;
    use super::*;

    const BOOKMARKS: &str = "../../tests/fixtures/pdfs/bookmarks.pdf";

    fn names(folder: &Path) -> Vec<String> {
        let mut names = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn every_page_becomes_a_picture_in_a_new_folder() {
        let place = tempfile::tempdir().unwrap();
        std::fs::create_dir(place.path().join("bookmarks pages")).unwrap();
        let mut robot = Robot::open(BOOKMARKS);
        robot.app.open_export();
        robot.step(vec![]);
        robot.click_label("JPEG, smaller");
        robot.click_label("Screen, 96 dpi");
        robot.app.start_export(place.path().into());
        robot.wait("the pictures", |app| {
            app.export_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.done.is_some())
        });
        assert!(robot.shows("3 files saved in"));
        assert_eq!(
            names(&place.path().join("bookmarks pages 2")),
            [
                "bookmarks page 1.jpg",
                "bookmarks page 2.jpg",
                "bookmarks page 3.jpg"
            ]
        );
        assert!(names(&place.path().join("bookmarks pages")).is_empty());
        robot.click_label("Close");
        assert!(robot.app.export_dialog.is_none());
    }

    #[test]
    fn text_of_some_pages_goes_into_one_file_that_is_never_replaced() {
        let place = tempfile::tempdir().unwrap();
        let file = place.path().join("text.md");
        let mut robot = Robot::open(BOOKMARKS);
        robot.app.open_export();
        robot.step(vec![]);
        robot.click_label("Text");
        robot.click_label("Some pages");
        robot.app.export_dialog.as_mut().unwrap().pages = "9".into();
        robot.step(vec![]);
        assert!(robot.shows("Enter page numbers"));
        robot.app.export_dialog.as_mut().unwrap().pages = "2".into();
        robot.app.start_export(file.clone());
        robot.wait("the text", |app| !app.busy);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("chapter 2") && !text.contains("chapter 1"));
        robot.app.start_export(file.clone());
        robot.wait("the refusal", |app| {
            app.export_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.error.is_some())
        });
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }

    #[test]
    fn a_document_without_pictures_leaves_no_folder_behind() {
        let place = tempfile::tempdir().unwrap();
        let mut robot = Robot::open(BOOKMARKS);
        robot.app.open_export();
        robot.step(vec![]);
        robot.click_label("Pictures inside the document");
        robot.app.start_export(place.path().into());
        robot.wait("the end", |app| {
            app.export_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.done.is_some())
        });
        assert!(robot.shows("no pictures"));
        assert!(names(place.path()).is_empty());
    }

    #[test]
    fn an_export_can_be_stopped() {
        let place = tempfile::tempdir().unwrap();
        let mut robot = Robot::open(BOOKMARKS);
        robot.app.open_export();
        robot.app.start_export(place.path().into());
        robot.step(vec![]);
        robot.click_label("Stop");
        robot.wait("the end", |app| {
            app.export_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.done.is_some())
        });
        assert!(robot.shows("Stopped."));
        assert!(names(&place.path().join("bookmarks pages")).len() < 3);
    }
}
