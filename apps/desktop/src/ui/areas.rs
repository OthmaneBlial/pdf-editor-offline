//! Redaction by area: boxes drawn over the pages, or around everything a search finds.

use super::text_overlay::placement::PageMap;
use super::{Action, EditorApp};
use crate::{
    state::{DocumentStatus, Tab},
    worker::Command,
};
use eframe::egui;
use pdf_convert::{Area, AreaRedaction, AreaRedactionReport, AreaSearch, MAX_AREAS};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// "1 box" or "3 boxes".
fn boxes(count: usize) -> String {
    format!("{count} box{}", if count == 1 { "" } else { "es" })
}

/// A click is not a box.
const SMALLEST: f64 = 2.0;

struct Drag {
    page: usize,
    from: [f64; 2],
    to: [f64; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Waiting {
    Search,
    /// Number of the tab that will hold the copy.
    Copy(u64),
}

pub(super) struct Dialog {
    pub tab: u64,
    revision: u64,
    pub areas: Vec<Area>,
    drag: Option<Drag>,
    words: String,
    match_case: bool,
    emails: bool,
    numbers: bool,
    dpi: u16,
    searchable: bool,
    waiting: Option<Waiting>,
    note: Option<String>,
    error: Option<String>,
    report: Option<AreaRedactionReport>,
}

const LIMITATION: &str = "Each page with a box becomes one picture, so its text can no longer be edited, and it may take more space. Form fields and marks on these pages become part of the picture. Document properties, attachments, scripts and links to web addresses are removed from the whole copy. Words in scanned pictures are not found by the search: draw boxes over them. Text hidden outside the boxes stays unless you switch off “Keep the other words searchable”. The original file and other copies still hold everything.";

impl Dialog {
    pub fn has_changes(&self) -> bool {
        self.report.is_none() && !self.areas.is_empty()
    }

    fn search(&self) -> AreaSearch {
        AreaSearch {
            phrases: self
                .words
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
            match_case: self.match_case,
            emails: self.emails,
            numbers: self.numbers,
        }
    }

    fn add(&mut self, areas: impl IntoIterator<Item = Area>) -> usize {
        let before = self.areas.len();
        for area in areas {
            if self.areas.len() >= MAX_AREAS {
                self.error = Some("One copy takes up to 5,000 boxes.".into());
                break;
            }
            if !self.areas.contains(&area) {
                self.areas.push(area);
            }
        }
        self.areas.len() - before
    }

    fn pages(&self) -> BTreeMap<u32, usize> {
        let mut pages = BTreeMap::new();
        for area in &self.areas {
            *pages.entry(area.page).or_default() += 1;
        }
        pages
    }
}

impl EditorApp {
    pub(super) fn open_areas(&mut self) {
        if self.busy || self.tabs.len() >= crate::worker::MAX_TABS {
            return;
        }
        let chosen = self.selected_areas();
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
            return;
        };
        self.areas_dialog = Some(Dialog {
            tab: tab.id,
            revision: tab.status.revision,
            areas: chosen,
            drag: None,
            words: String::new(),
            match_case: false,
            emails: false,
            numbers: false,
            dpi: 200,
            searchable: true,
            waiting: None,
            note: None,
            error: None,
            report: None,
        });
    }

    fn areas_current(&self) -> bool {
        self.areas_dialog.as_ref().is_some_and(|dialog| {
            self.selected()
                .is_some_and(|tab| tab.id == dialog.tab && tab.status.revision == dialog.revision)
        })
    }

    fn start_areas(&mut self, waiting: Waiting) {
        if !self.areas_current() {
            return;
        }
        let Some(dialog) = self
            .areas_dialog
            .as_ref()
            .filter(|dialog| dialog.waiting.is_none())
        else {
            return;
        };
        let (id, revision) = (dialog.tab, dialog.revision);
        let sent = match waiting {
            Waiting::Search => {
                let search = dialog.search();
                if let Err(error) = search.validate() {
                    if let Some(dialog) = &mut self.areas_dialog {
                        dialog.error = Some(error.to_string());
                    }
                    return;
                }
                self.send(
                    Command::FindAreas {
                        id,
                        revision,
                        search,
                    },
                    "Looking through all pages…",
                )
            }
            Waiting::Copy(new_id) => {
                let request = AreaRedaction {
                    areas: dialog.areas.clone(),
                    dpi: dialog.dpi,
                    searchable: dialog.searchable,
                };
                self.send(
                    Command::RedactAreas {
                        id,
                        new_id,
                        revision,
                        request,
                    },
                    "Removing the areas and checking the result…",
                )
            }
        };
        if sent && let Some(dialog) = &mut self.areas_dialog {
            dialog.waiting = Some(waiting);
            dialog.error = None;
            dialog.note = None;
        }
        if sent && matches!(waiting, Waiting::Copy(_)) {
            self.next_id += 1;
        }
    }

    pub(super) fn accept_found(&mut self, id: u64, areas: Vec<Area>, context: &egui::Context) {
        let Some(dialog) = self
            .areas_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.waiting == Some(Waiting::Search))
        else {
            return;
        };
        dialog.waiting = None;
        let found = areas.len();
        let page = areas.first().map(|area| area.page);
        let added = dialog.add(areas);
        let note = match (found, added) {
            (0, _) => "Nothing was found.".to_owned(),
            (_, 0) => "Everything found already has a box.".into(),
            (_, added) => format!("{} added.", boxes(added)),
        };
        self.message.clone_from(&note);
        dialog.note = Some(note);
        if added > 0
            && let Some(page) = page
        {
            self.perform(Action::Page(page as usize - 1), context);
        }
    }

    pub(super) fn accept_areas(
        &mut self,
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: AreaRedactionReport,
        context: &egui::Context,
    ) {
        if id == 0 || self.tabs.iter().any(|tab| tab.id == id) {
            return;
        }
        let page = report.pages.first().map_or(0, |page| *page as usize - 1);
        let mut tab = Tab::new(id, path, status);
        tab.set_device_ratio(context.pixels_per_point());
        self.tabs.push(tab);
        self.active = Some(id);
        self.perform(Action::Page(page), context);
        self.message = "The redacted copy is in a new tab. Save it to keep it.".into();
        if let Some(dialog) = self
            .areas_dialog
            .as_mut()
            .filter(|dialog| dialog.waiting == Some(Waiting::Copy(id)))
        {
            dialog.waiting = None;
            dialog.areas.clear();
            dialog.words.clear();
            dialog.report = Some(report);
        }
    }

    pub(super) fn areas_refused(&mut self, id: u64, message: &str) -> bool {
        let Some(dialog) = self.areas_dialog.as_mut().filter(|dialog| {
            dialog.waiting.is_some()
                && (dialog.tab == id || dialog.waiting == Some(Waiting::Copy(id)))
        }) else {
            return false;
        };
        dialog.waiting = None;
        dialog.error = Some(message.to_owned());
        self.message = "Nothing was changed.".into();
        true
    }

    /// Draw, show and remove boxes on a page.
    pub(super) fn areas_canvas(
        &mut self,
        ui: &mut egui::Ui,
        page: usize,
        info: &pdf_core::PageInfo,
        image: egui::Rect,
    ) {
        let current = self.areas_current() && !self.busy && ui.is_enabled();
        let active = self.active;
        let Some(dialog) = self
            .areas_dialog
            .as_mut()
            .filter(|dialog| active == Some(dialog.tab) && dialog.report.is_none())
        else {
            return;
        };
        let Some(map) = PageMap::new(info, image) else {
            return;
        };
        let number = page as u32 + 1;
        let response = ui.interact(
            image,
            egui::Id::new(("redact-page", dialog.tab, page)),
            if current {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::hover()
            },
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Other,
                current,
                format!("Draw boxes on page {number}"),
            )
        });
        if response.drag_started()
            && let Some(place) = ui.input(|input| input.pointer.press_origin())
            && let Some(from) = map.inverse(place, false)
        {
            dialog.drag = Some(Drag {
                page,
                from,
                to: from,
            });
        }
        if let Some(drag) = dialog.drag.as_mut().filter(|drag| drag.page == page) {
            if let Some(to) = response
                .interact_pointer_pos()
                .and_then(|place| map.inverse(place, false))
            {
                drag.to = to;
            }
            let ([a, b], [c, d]) = (drag.from, drag.to);
            let rectangle = [a.min(c), b.min(d), a.max(c), b.max(d)];
            if response.drag_stopped() {
                dialog.drag = None;
                if rectangle[2] - rectangle[0] >= SMALLEST
                    && rectangle[3] - rectangle[1] >= SMALLEST
                {
                    dialog.note = None;
                    dialog.add([Area {
                        page: number,
                        rectangle,
                    }]);
                }
            } else if !response.dragged() {
                dialog.drag = None;
            } else {
                ui.painter().rect_filled(
                    egui::Rect::from_two_pos(map.point(drag.from), map.point(drag.to)),
                    0.0,
                    egui::Color32::from_black_alpha(170),
                );
            }
        }
        let shown = |area: &Area| {
            let [x0, y0, x1, y1] = area.rectangle;
            egui::Rect::from_two_pos(map.point([x0, y0]), map.point([x1, y1])).intersect(image)
        };
        let hovered = response.hover_pos().filter(|_| current).and_then(|place| {
            dialog
                .areas
                .iter()
                .rposition(|area| area.page == number && shown(area).contains(place))
        });
        let color = crate::style::palette(false).danger;
        for (index, area) in dialog.areas.iter().enumerate() {
            if area.page != number {
                continue;
            }
            let hot = hovered == Some(index) && dialog.drag.is_none();
            ui.painter().rect(
                shown(area),
                0.0,
                egui::Color32::from_black_alpha(if hot { 110 } else { 170 }),
                egui::Stroke::new(if hot { 2.0 } else { 1.0 }, color),
                egui::StrokeKind::Inside,
            );
        }
        let response = response.on_hover_cursor(if hovered.is_some() {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Crosshair
        });
        if let Some(index) = hovered.filter(|_| dialog.drag.is_none()) {
            if response.clicked() {
                dialog.areas.remove(index);
                dialog.note = None;
            }
            response.on_hover_text_at_pointer("Click to remove this box");
        }
    }

    pub(super) fn areas_dialog_ui(&mut self, context: &egui::Context) {
        let current = self.areas_current();
        let room = self.tabs.len() < crate::worker::MAX_TABS && self.next_id < u64::MAX;
        let next = self.next_id;
        let busy = self.busy;
        let Some(dialog) = &mut self.areas_dialog else {
            return;
        };
        let (mut start, mut close, mut go) = (None, false, None);
        crate::style::tool_panel(context, "Redact").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
                if let Some(report) = &dialog.report {
                    show_report(ui, report);
                } else {
                    ui.label("Drag over the page to cover what must go. Click a box to remove it.");
                    ui.add_space(8.0);
                    ui.add_enabled_ui(current && !busy, |ui| {
                        crate::style::field(ui, "Or find words, one phrase per line", |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut dialog.words)
                                    .id(egui::Id::new("redact-words"))
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY)
                                    .margin(crate::style::FIELD)
                                    .char_limit(20_000),
                            )
                        });
                        ui.checkbox(&mut dialog.match_case, "Match upper and lower case");
                        ui.checkbox(&mut dialog.emails, "All email addresses");
                        ui.checkbox(&mut dialog.numbers, "All numbers with 8 digits or more")
                            .on_hover_text("Phone, account and card numbers written on one line.");
                        let ready = dialog.search().validate().is_ok();
                        if ui
                            .add_enabled(ready, egui::Button::new("Cover all matches"))
                            .clicked()
                        {
                            start = Some(Waiting::Search);
                        }
                    });
                    if let Some(note) = &dialog.note {
                        ui.label(note);
                    }
                    ui.add_space(12.0);
                    let pages = dialog.pages();
                    if !pages.is_empty() {
                        ui.strong(format!(
                            "{} on {}",
                            boxes(dialog.areas.len()),
                            crate::style::count(pages.len(), "page")
                        ));
                        egui::ScrollArea::vertical()
                            .id_salt("redact-pages")
                            .max_height(150.0)
                            .show(ui, |ui| {
                                for (page, count) in &pages {
                                    let label = format!("Page {page}, {}", boxes(*count));
                                    if ui.link(label).clicked() {
                                        go = Some(*page as usize - 1);
                                    }
                                }
                            });
                        if ui
                            .add_enabled(!busy, egui::Button::new("Remove all boxes"))
                            .clicked()
                        {
                            dialog.areas.clear();
                            dialog.note = None;
                        }
                        ui.add_space(8.0);
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Sharpness");
                            for (dpi, name) in [(150, "Small file"), (200, "Normal"), (300, "Fine")]
                            {
                                ui.selectable_value(&mut dialog.dpi, dpi, name)
                                    .on_hover_text(format!("{dpi} dots per inch"));
                            }
                        });
                        ui.checkbox(&mut dialog.searchable, "Keep the other words searchable");
                    });
                    if !current {
                        ui.colored_label(
                            danger,
                            "The document changed. Close this panel and start again.",
                        );
                    }
                }
                if let Some(error) = &dialog.error {
                    ui.colored_label(danger, error);
                }
                crate::style::limits(ui, LIMITATION);
            });
            ui.horizontal(|ui| {
                if dialog.report.is_none() {
                    let ready = current && !busy && room && !dialog.areas.is_empty();
                    if ui
                        .add_enabled(
                            ready,
                            crate::style::primary("Create redacted copy", ui.visuals().dark_mode),
                        )
                        .clicked()
                    {
                        start = Some(Waiting::Copy(next));
                    }
                }
                let name = if dialog.report.is_some() {
                    "Done"
                } else {
                    "Cancel"
                };
                close = ui
                    .add_enabled(dialog.waiting.is_none(), egui::Button::new(name))
                    .clicked();
            });
        });
        if close {
            self.areas_dialog = None;
        }
        if let Some(page) = go {
            self.perform(Action::Page(page), context);
        }
        if let Some(waiting) = start {
            self.start_areas(waiting);
        }
    }
}

fn show_report(ui: &mut egui::Ui, report: &AreaRedactionReport) {
    ui.label(format!(
        "{} removed on {}. The finished copy was opened and checked again. Save the new tab to keep it.",
        crate::style::count(report.areas, "area"),
        crate::style::count(report.pages.len(), "page")
    ));
    ui.add_space(8.0);
    egui::Grid::new("areas-report")
        .num_columns(2)
        .show(ui, |ui| {
            let cleanup = &report.cleanup;
            for (name, count) in [
                ("Letters under the boxes", report.letters_removed),
                ("Links under the boxes", report.links_removed),
                ("Form fields, now a picture", report.fields_removed),
                ("Marks, now a picture", report.marks_removed),
                (
                    "Document properties",
                    cleanup.info_links_removed + cleanup.xmp_links_removed,
                ),
                (
                    "Attachments",
                    cleanup.embedded_file_name_trees_removed
                        + cleanup.attachment_annotations_removed.len(),
                ),
                (
                    "Actions and scripts",
                    cleanup.action_links_removed
                        + cleanup.automatic_triggers_removed
                        + cleanup.javascript_name_trees_removed,
                ),
            ] {
                if count > 0 {
                    ui.label(name);
                    ui.label(count.to_string());
                    ui.end_row();
                }
            }
        });
    if report.bookmarks_to_check > 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "Removed words are still in {}. Change them in the bookmarks list.",
                crate::style::count(report.bookmarks_to_check, "bookmark title")
            ),
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::robot::Robot;
    use super::*;
    use eframe::egui::Event;

    fn text(robot: &mut Robot, page: usize) -> String {
        let bytes = robot.saved();
        pdf_render::page_layout(&bytes, page).unwrap().text()
    }

    #[test]
    fn drawn_and_found_boxes_become_a_checked_copy() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        let before = text(&mut robot, 0);
        let word = before
            .split_whitespace()
            .find(|word| word.len() > 3)
            .unwrap()
            .to_owned();
        robot.app.open_areas();
        robot.step(vec![]);
        robot.step(vec![]);
        // A drawn box, removed again with a click.
        let map = robot.map();
        let [x0, _, _, y1] = map.bounds;
        let (from, to) = (
            map.point([x0 + 20.0, y1 - 60.0]),
            map.point([x0 + 80.0, y1 - 20.0]),
        );
        robot.move_to(from);
        robot.button(true);
        robot.move_to(from + (to - from) / 2.0);
        robot.move_to(to);
        robot.button(false);
        robot.step(vec![]);
        let areas = &robot.app.areas_dialog.as_ref().unwrap().areas;
        assert_eq!(areas.len(), 1);
        let wanted = [x0 + 20.0, y1 - 60.0, x0 + 80.0, y1 - 20.0];
        for (value, wanted) in areas[0].rectangle.iter().zip(wanted) {
            assert!((value - wanted).abs() < 1.5, "{areas:?}");
        }
        robot.click(from + (to - from) / 2.0);
        assert!(robot.app.areas_dialog.as_ref().unwrap().areas.is_empty());
        // Boxes around a word on every page.
        robot
            .context
            .memory_mut(|memory| memory.request_focus(egui::Id::new("redact-words")));
        robot.step(vec![]);
        robot.step(vec![Event::Text(word.to_uppercase())]);
        robot.click_label("Cover all matches");
        robot.wait("the search", |app| !app.busy);
        assert!(!robot.app.areas_dialog.as_ref().unwrap().areas.is_empty());
        assert!(robot.app.needs_exit_guard());
        robot.click_label("Create redacted copy");
        robot.wait("the copy", |app| app.tabs.len() == 2 && !app.busy);
        robot.step(vec![]);
        assert!(robot.shows("Letters under the boxes"));
        assert!(robot.app.selected().unwrap().status.dirty);
        robot.click_label("Done");
        assert!(robot.app.areas_dialog.is_none());
        assert!(before.contains(&word));
        assert!(
            !text(&mut robot, 0)
                .to_lowercase()
                .contains(&word.to_lowercase())
        );
    }

    #[test]
    fn a_search_without_result_and_a_changed_document_are_explained() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.open_areas();
        robot.app.areas_dialog.as_mut().unwrap().words = "not in this file".into();
        robot.app.start_areas(Waiting::Search);
        robot.wait("the search", |app| !app.busy);
        robot.step(vec![]);
        assert!(robot.shows("Nothing was found."));
        robot.app.areas_dialog.as_mut().unwrap().revision += 1;
        robot.step(vec![]);
        assert!(robot.shows("The document changed."));
        robot.click_label("Cancel");
        assert!(robot.app.areas_dialog.is_none());
    }
}
