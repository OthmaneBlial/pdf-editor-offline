//! Making scans searchable: one page after the other is read, then all words are added as
//! one change.

use super::EditorApp;
use crate::worker::{Command, Edit};
use eframe::egui;
use pdf_convert::Reader;
use pdf_core::{PageWord, WordLayer};

#[derive(PartialEq)]
enum State {
    Ready,
    /// Place in the list of pages.
    Reading(usize),
    /// What to say once the words are in the document.
    Adding(String),
    Done(String),
}

pub(super) struct Dialog {
    pub tab: u64,
    revision: u64,
    reader: Option<Reader>,
    languages: Vec<String>,
    this_page: bool,
    /// Also read pages that have text already.
    all: bool,
    pages: Vec<u32>,
    layers: Vec<WordLayer>,
    skipped: usize,
    stop: bool,
    state: State,
    error: Option<String>,
}

const LIMITATION: &str = "Reading happens on this computer with Tesseract; nothing is sent anywhere. The page looks the same: the words lie over it without being painted, so you can search, select and copy them. Recognition makes mistakes, above all with small, slanted or handwritten text. Pages must be the right way up; turn them first. The words of a scan cannot be edited on the page.";

/// Names of common languages; others keep the short name Tesseract uses.
fn language_name(code: &str) -> &str {
    match code {
        "ara" => "Arabic",
        "ces" => "Czech",
        "chi_sim" => "Chinese, simplified",
        "chi_tra" => "Chinese, traditional",
        "dan" => "Danish",
        "deu" => "German",
        "ell" => "Greek",
        "eng" => "English",
        "fin" => "Finnish",
        "fra" => "French",
        "heb" => "Hebrew",
        "hin" => "Hindi",
        "hun" => "Hungarian",
        "ind" => "Indonesian",
        "ita" => "Italian",
        "jpn" => "Japanese",
        "kor" => "Korean",
        "nld" => "Dutch",
        "nor" => "Norwegian",
        "pol" => "Polish",
        "por" => "Portuguese",
        "ron" => "Romanian",
        "rus" => "Russian",
        "spa" => "Spanish",
        "swe" => "Swedish",
        "tur" => "Turkish",
        "ukr" => "Ukrainian",
        "vie" => "Vietnamese",
        code => code,
    }
}

/// The language of the desktop when it can be read, otherwise English or the first one.
fn usual_language(installed: &[String]) -> Vec<String> {
    let locale = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default();
    let code = match locale.get(..2).unwrap_or_default() {
        "ar" => "ara",
        "de" => "deu",
        "es" => "spa",
        "fr" => "fra",
        "it" => "ita",
        "nl" => "nld",
        "pl" => "pol",
        "pt" => "por",
        "ru" => "rus",
        "tr" => "tur",
        _ => "eng",
    };
    [code, "eng"]
        .into_iter()
        .find(|code| installed.iter().any(|name| name == code))
        .map(str::to_owned)
        .or_else(|| installed.first().cloned())
        .into_iter()
        .collect()
}

impl Dialog {
    fn look(&mut self) {
        self.reader = Reader::find();
        self.languages = self
            .reader
            .as_ref()
            .map(|reader| usual_language(&reader.languages))
            .unwrap_or_default();
    }

    pub fn working(&self) -> bool {
        matches!(self.state, State::Reading(_) | State::Adding(_))
    }

    fn words(&self) -> usize {
        self.layers.iter().map(|layer| layer.words.len()).sum()
    }
}

impl EditorApp {
    pub(super) fn open_ocr(&mut self) {
        if self.busy {
            return;
        }
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
            return;
        };
        let mut dialog = Dialog {
            tab: tab.id,
            revision: tab.status.revision,
            reader: None,
            languages: Vec::new(),
            this_page: false,
            all: false,
            pages: Vec::new(),
            layers: Vec::new(),
            skipped: 0,
            stop: false,
            state: State::Ready,
            error: None,
        };
        dialog.look();
        self.ocr_dialog = Some(dialog);
    }

    fn start_ocr(&mut self) {
        let Some((id, page, count, revision)) = self.selected().map(|tab| {
            (
                tab.id,
                tab.page as u32 + 1,
                tab.status.info.page_count as u32,
                tab.status.revision,
            )
        }) else {
            return;
        };
        let Some(dialog) = self
            .ocr_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.revision == revision && !dialog.working())
        else {
            return;
        };
        dialog.pages = if dialog.this_page {
            vec![page]
        } else {
            (1..=count).collect()
        };
        dialog.layers.clear();
        dialog.skipped = 0;
        dialog.stop = false;
        dialog.error = None;
        self.read_next(0);
    }

    fn read_next(&mut self, place: usize) {
        let Some(dialog) = &mut self.ocr_dialog else {
            return;
        };
        let page = dialog.pages.get(place).copied().filter(|_| !dialog.stop);
        let (id, revision) = (dialog.tab, dialog.revision);
        if let (Some(page), Some(reader)) = (page, &dialog.reader) {
            let command = Command::ReadPage {
                id,
                revision,
                page,
                reader: reader.clone(),
                languages: dialog.languages.clone(),
                all: dialog.all,
            };
            let message = format!("Reading page {page}…");
            dialog.state = State::Reading(place);
            if !self.send(command, &message) {
                self.ocr_refused(id, "Reading could not start. Try again.");
            }
            return;
        }
        if dialog.words() == 0 {
            let text = if dialog.stop {
                "Stopped. Nothing was changed."
            } else if dialog.skipped == dialog.pages.len() {
                "These pages have text already. Nothing was changed."
            } else {
                "No words were recognized. Nothing was changed."
            };
            dialog.state = State::Done(text.into());
            self.message = text.into();
            return;
        }
        let layers = std::mem::take(&mut dialog.layers);
        let words = layers.iter().map(|layer| layer.words.len()).sum::<usize>();
        let pages = layers.len();
        dialog.state = State::Adding(format!(
            "{} found on {}. You can search and copy them now.",
            crate::style::count(words, "word"),
            crate::style::count(pages, "page")
        ));
        let edit = Edit::Words { revision, layers };
        if !self.send(Command::Edit { id, edit }, "Adding the words…") {
            self.ocr_refused(id, "The words could not be added. Try again.");
        }
    }

    pub(super) fn accept_read(&mut self, id: u64, page: u32, words: Option<Vec<PageWord>>) {
        let Some(dialog) = self.ocr_dialog.as_mut().filter(|dialog| dialog.tab == id) else {
            return;
        };
        let State::Reading(place) = dialog.state else {
            return;
        };
        match words {
            Some(words) if !words.is_empty() => dialog.layers.push(WordLayer { page, words }),
            Some(_) => {}
            None => dialog.skipped += 1,
        }
        self.read_next(place + 1);
    }

    /// The change with the words has arrived.
    pub(super) fn ocr_updated(&mut self, id: u64, revision: u64) {
        let Some(dialog) = self.ocr_dialog.as_mut().filter(|dialog| dialog.tab == id) else {
            return;
        };
        if let State::Adding(text) = &mut dialog.state {
            let text = std::mem::take(text);
            self.message.clone_from(&text);
            dialog.state = State::Done(text);
            dialog.revision = revision;
        }
    }

    pub(super) fn ocr_refused(&mut self, id: u64, message: &str) -> bool {
        let Some(dialog) = self
            .ocr_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.working())
        else {
            return false;
        };
        dialog.state = State::Ready;
        dialog.layers.clear();
        dialog.error = Some(message.to_owned());
        self.message = "Nothing was changed.".into();
        true
    }

    pub(super) fn ocr_dialog_ui(&mut self, context: &egui::Context) {
        let current = self.ocr_dialog.as_ref().is_some_and(|dialog| {
            self.selected()
                .is_some_and(|tab| tab.id == dialog.tab && tab.status.revision == dialog.revision)
        });
        let busy = self.busy;
        let Some(dialog) = &mut self.ocr_dialog else {
            return;
        };
        let (mut start, mut close, mut find) = (false, false, false);
        crate::style::tool_panel(context, "Read text in scans").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            let dark = ui.visuals().dark_mode;
            crate::style::body(ui, |ui| {
                match (&dialog.state, &dialog.reader) {
                    (State::Done(text), _) => {
                        ui.label(text);
                    }
                    (State::Reading(place), _) => {
                        let (at, count) = (*place, dialog.pages.len());
                        ui.label(format!("Page {} of {count}", at + 1));
                        ui.add(egui::ProgressBar::new(at as f32 / count.max(1) as f32).fill(crate::style::palette(ui.visuals().dark_mode).selection).desired_height(6.0));
                        ui.label(format!(
                            "{} so far",
                            crate::style::count(dialog.words(), "word")
                        ));
                        if dialog.stop {
                            ui.weak("Stopping after this page…");
                        }
                    }
                    (State::Adding(_), _) => {
                        ui.label("Adding the words…");
                    }
                    (State::Ready, None) => {
                        ui.label("This needs Tesseract, a free program for reading text in pictures. It works on this computer, without a network.");
                        ui.add_space(8.0);
                        ui.label(if cfg!(target_os = "macos") {
                            "Install it with Homebrew: brew install tesseract tesseract-lang"
                        } else if cfg!(windows) {
                            "Install Tesseract for Windows and choose your languages in its setup."
                        } else {
                            "Install the package tesseract-ocr and one for each language, such as tesseract-ocr-fra."
                        });
                        ui.add_space(8.0);
                        find = ui.button("Look again").clicked();
                    }
                    (State::Ready, Some(reader)) => {
                        ui.label("Adds words over scanned pages, so that you can search and copy them. The pages look the same.");
                        ui.add_space(8.0);
                        ui.strong("Languages in the document");
                        egui::ScrollArea::vertical()
                            .id_salt("ocr-languages")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for code in &reader.languages {
                                    let mut chosen = dialog.languages.contains(code);
                                    if ui.checkbox(&mut chosen, language_name(code)).changed() {
                                        if chosen {
                                            dialog.languages.push(code.clone());
                                        } else {
                                            dialog.languages.retain(|name| name != code);
                                        }
                                    }
                                }
                            });
                        ui.add_space(8.0);
                        ui.strong("Pages");
                        ui.radio_value(&mut dialog.this_page, false, "The whole document");
                        ui.radio_value(&mut dialog.this_page, true, "This page");
                        ui.checkbox(&mut dialog.all, "Also pages that have text already")
                            .on_hover_text("Their words will be found twice.");
                    }
                }
                if !current && !dialog.working() {
                    ui.colored_label(danger, "The document changed. Close this panel and start again.");
                }
                if dialog.state == State::Ready && let Some(error) = &dialog.error {
                    ui.colored_label(danger, error);
                }
                crate::style::limits(ui, LIMITATION);
            });
            ui.horizontal(|ui| match &dialog.state {
                State::Ready => {
                    let ready = current && !busy && dialog.reader.is_some() && !dialog.languages.is_empty();
                    start = ui
                        .add_enabled(ready, crate::style::primary("Read text", dark))
                        .clicked();
                    close = ui.button("Cancel").clicked();
                }
                State::Reading(_) => {
                    if ui.add_enabled(!dialog.stop, egui::Button::new("Stop")).on_hover_text("Words read so far are added.").clicked() {
                        dialog.stop = true;
                    }
                }
                State::Adding(_) => {}
                State::Done(_) => close = ui.button("Done").clicked(),
            });
        });
        if find {
            dialog.look();
        }
        if start {
            self.start_ocr();
        }
        if close {
            self.ocr_dialog = None;
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::robot::Robot;
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A program that speaks like Tesseract and always sees the same two words.
    fn fake(folder: &std::path::Path) -> Reader {
        let path = folder.join("tesseract");
        let script = "#!/bin/sh\nif [ \"$1\" = --list-langs ]; then printf 'List of available languages (4):\\neng\\nfra\\nosd\\nsnum\\n'; exit; fi\ncat > /dev/null\nprintf 'level\\tpage_num\\tblock_num\\tpar_num\\tline_num\\tword_num\\tleft\\ttop\\twidth\\theight\\tconf\\ttext\\n5\\t1\\t1\\t1\\t1\\t1\\t300\\t300\\t200\\t50\\t95\\tRecognizable\\n5\\t1\\t1\\t1\\t1\\t2\\t520\\t300\\t200\\t50\\t95\\thandwriting\\n'\n";
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Reader::at(path).unwrap()
    }

    #[test]
    fn a_scan_can_be_searched_after_reading() {
        let place = tempfile::tempdir().unwrap();
        let reader = fake(place.path());
        assert_eq!(reader.languages, ["eng", "fra"]);
        let mut robot = Robot::open("../../tests/fixtures/pdfs/image-scan.pdf");
        robot.app.open_ocr();
        let dialog = robot.app.ocr_dialog.as_mut().unwrap();
        dialog.reader = Some(reader);
        dialog.languages = vec!["eng".into()];
        robot.step(vec![]);
        robot.step(vec![]);
        assert!(robot.shows("French"));
        robot.click_label("Read text");
        robot.wait("the words", |app| {
            app.ocr_dialog
                .as_ref()
                .is_some_and(|dialog| matches!(dialog.state, State::Done(_)))
        });
        assert!(robot.shows("You can search and copy them now."));
        robot.click_label("Done");
        assert!(robot.app.selected().unwrap().status.can_undo);
        let bytes = robot.saved();
        let layout = pdf_render::page_layout(&bytes, 0).unwrap();
        assert_eq!(layout.text().trim(), "Recognizable handwriting");
        // 300 pixels at 300 dots per inch are 72 points from the top left corner.
        let quad = layout.quads(0..1)[0];
        let top = robot.app.selected().unwrap().status.info.pages[0].crop_box[3];
        assert!((quad[3][0] - 72.0).abs() < 1.0 && (top - quad[3][1] - 72.0).abs() < 1.0);
        // A second run leaves pages with text alone.
        robot.app.open_ocr();
        let dialog = robot.app.ocr_dialog.as_mut().unwrap();
        dialog.reader = Some(fake(place.path()));
        dialog.languages = vec!["eng".into()];
        robot.app.start_ocr();
        robot.wait("the check", |app| !app.busy);
        robot.step(vec![]);
        assert!(robot.shows("These pages have text already."));
    }

    #[test]
    fn a_failing_program_changes_nothing() {
        let place = tempfile::tempdir().unwrap();
        let reader = fake(place.path());
        std::fs::write(place.path().join("tesseract"), "#!/bin/sh\nexit 1\n").unwrap();
        let mut robot = Robot::open("../../tests/fixtures/pdfs/image-scan.pdf");
        robot.app.open_ocr();
        let dialog = robot.app.ocr_dialog.as_mut().unwrap();
        dialog.reader = Some(reader);
        dialog.languages = vec!["fra".into()];
        robot.app.start_ocr();
        robot.wait("the refusal", |app| !app.busy);
        robot.step(vec![]);
        assert!(robot.shows("Tesseract could not read this page"));
        assert!(!robot.app.selected().unwrap().status.can_undo);
    }
}
