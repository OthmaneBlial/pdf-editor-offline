//! Bookmarks and comments of the whole document beside the page, and links on it.

use super::{Action, EditorApp, text_overlay::placement::PageMap};
use crate::icons;
use crate::worker::{Command, Edit};
use eframe::egui;
use pdf_core::{Bookmark, NoteKind};
use std::collections::BTreeSet;
use std::ops::Range;

const ROW: f32 = 30.0;
/// Deeper bookmarks are not pushed further to the right.
const DEEPEST: u32 = 8;

#[derive(Default)]
pub(super) struct State {
    /// Bookmarks whose lower levels are folded, for this document.
    folded: (u64, BTreeSet<usize>),
    /// Name typed for a new bookmark, or for the one with this number.
    draft: Option<Draft>,
    filter: String,
}

struct Draft {
    tab: u64,
    revision: u64,
    index: Option<usize>,
    title: String,
    focus: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Change {
    Rename,
    Here,
    Up,
    Down,
    Inward,
    Outward,
    Delete,
}

/// A bookmark with everything below it.
fn branch(list: &[Bookmark], index: usize) -> Range<usize> {
    let level = list[index].level;
    let end = list[index + 1..]
        .iter()
        .position(|item| item.level <= level)
        .map_or(list.len(), |offset| index + 1 + offset);
    index..end
}

/// The bookmark before this one on the same level, under the same parent.
fn before(list: &[Bookmark], index: usize) -> Option<usize> {
    let level = list[index].level;
    list[..index]
        .iter()
        .rposition(|item| item.level <= level)
        .filter(|found| list[*found].level == level)
}

fn after(list: &[Bookmark], index: usize) -> Option<usize> {
    let end = branch(list, index).end;
    (list.get(end)?.level == list[index].level).then_some(end)
}

/// The list after a change, or nothing when it does not apply.
fn changed(list: &[Bookmark], index: usize, change: Change, page: u32) -> Option<Vec<Bookmark>> {
    let mut list = list.to_vec();
    let own = branch(&list, index);
    match change {
        Change::Rename => return None,
        Change::Here => {
            (list[index].page != Some(page)).then_some(())?;
            list[index].page = Some(page);
            list[index].address = None;
        }
        Change::Up => {
            let other = before(&list, index)?;
            list[other..own.end].rotate_left(own.start - other);
        }
        Change::Down => {
            let next = after(&list, index)?;
            let end = branch(&list, next).end;
            list[own.start..end].rotate_left(own.len());
        }
        Change::Inward => {
            before(&list, index)?;
            list[own].iter_mut().for_each(|item| item.level += 1);
        }
        Change::Outward => {
            let level = list[index].level.checked_sub(1)?;
            let parent = list[..index].iter().rposition(|item| item.level == level)?;
            let end = branch(&list, parent).end;
            list[own.clone()]
                .iter_mut()
                .for_each(|item| item.level -= 1);
            list[own.start..end].rotate_left(own.len());
        }
        Change::Delete => {
            list.drain(own);
        }
    }
    Some(list)
}

/// Put a new bookmark after the last one that leads to this page or an earlier one.
fn added(list: &[Bookmark], title: String, page: u32) -> Vec<Bookmark> {
    let mut list = list.to_vec();
    let place = list
        .iter()
        .rposition(|item| item.page.is_some_and(|old| old <= page))
        .map_or(0, |index| index + 1);
    let previous = place.checked_sub(1).map_or(0, |index| list[index].level);
    let level = list
        .get(place)
        .map_or(previous, |next| next.level.max(previous));
    list.insert(
        place,
        Bookmark {
            title,
            level: if place == 0 { 0 } else { level },
            page: Some(page),
            ..Bookmark::default()
        },
    );
    list
}

/// Numbers of the bookmarks not hidden below a folded one.
fn shown(list: &[Bookmark], folded: &BTreeSet<usize>) -> Vec<usize> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < list.len() {
        found.push(index);
        index = if folded.contains(&index) {
            branch(list, index).end
        } else {
            index + 1
        };
    }
    found
}

pub(super) fn kind_name(kind: NoteKind) -> (char, &'static str) {
    match kind {
        NoteKind::Text => (icons::MESSAGE_SQUARE_TEXT, "Note"),
        NoteKind::Highlight => (icons::HIGHLIGHTER, "Highlight"),
        NoteKind::Underline | NoteKind::Squiggly => (icons::UNDERLINE, "Underline"),
        NoteKind::StrikeOut => (icons::STRIKETHROUGH, "Strikeout"),
    }
}

impl EditorApp {
    fn save_bookmarks(&mut self, bookmarks: Vec<Bookmark>, message: &str) -> bool {
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
            return false;
        };
        let command = Command::Edit {
            id: tab.id,
            edit: Edit::Bookmarks {
                revision: tab.status.revision,
                bookmarks,
            },
        };
        self.send(command, message)
    }

    pub(super) fn bookmarks_panel(&mut self, ui: &mut egui::Ui) {
        let colors = crate::style::palette(ui.visuals().dark_mode);
        let Some(tab) = self.selected() else { return };
        let (id, revision, page) = (tab.id, tab.status.revision, tab.page as u32 + 1);
        let current = tab.current_guide().is_some();
        let list = match tab.guide() {
            None => {
                ui.weak("Reading the bookmarks…");
                return;
            }
            Some(Err(error)) => {
                let error = format!("The bookmarks cannot be read: {error}");
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
            Some(Ok(guide)) => guide.bookmarks.clone(),
        };
        let editable = tab.editable() && current && self.available(Action::NumberPages);
        if self.guide.folded.0 != id {
            self.guide.folded = (id, BTreeSet::new());
        }
        if self
            .guide
            .draft
            .as_ref()
            .is_some_and(|draft| (draft.tab, draft.revision) != (id, revision))
        {
            self.guide.draft = None;
        }
        let mut commit = None;
        if self
            .guide
            .draft
            .as_ref()
            .is_some_and(|draft| draft.index.is_none())
        {
            ui.label(egui::RichText::new(format!("New bookmark for page {page}")).weak());
            commit = self.draft_field(ui);
        } else if ui
            .add_enabled(editable, egui::Button::new("+ Bookmark this page"))
            .clicked()
        {
            let title = self
                .selected_words()
                .map(|words| words.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|words| !words.is_empty())
                .map_or_else(
                    || format!("Page {page}"),
                    |words| words.chars().take(120).collect(),
                );
            self.guide.draft = Some(Draft {
                tab: id,
                revision,
                index: None,
                title,
                focus: true,
            });
        }
        ui.add_space(6.0);
        if list.is_empty() {
            ui.weak("No bookmarks yet. They are the table of contents that readers show beside the pages.");
        }
        // The last bookmark at or before the page being read.
        let here = list
            .iter()
            .enumerate()
            .filter(|(_, item)| item.page.is_some_and(|target| target <= page))
            .max_by_key(|(index, item)| (item.page, std::cmp::Reverse(*index)))
            .map(|(index, _)| index);
        let rows = shown(&list, &self.guide.folded.1);
        let mut go = None;
        let mut asked = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt(("bookmarks", id))
            .auto_shrink([false, false])
            .show_rows(ui, ROW, rows.len(), |ui, range| {
                for index in rows[range].iter().copied() {
                    let item = &list[index];
                    if self
                        .guide
                        .draft
                        .as_ref()
                        .is_some_and(|draft| draft.index == Some(index))
                    {
                        if let Some(done) = self.draft_field(ui) {
                            commit = Some(done);
                        }
                        continue;
                    }
                    let (row, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), ROW),
                        egui::Sense::click(),
                    );
                    let selected = here == Some(index);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            ui.is_enabled(),
                            selected,
                            &item.title,
                        )
                    });
                    if selected || response.hovered() || response.has_focus() {
                        let fill = if selected { colors.tint } else { colors.inset };
                        ui.painter().rect_filled(row, 4.0, fill);
                    }
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            row,
                            4.0,
                            egui::Stroke::new(2.0, colors.selection),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let left = row.left() + 6.0 + 14.0 * item.level.min(DEEPEST) as f32;
                    let ink = if selected {
                        colors.on_tint
                    } else {
                        ui.visuals().text_color()
                    };
                    if branch(&list, index).len() > 1 {
                        let folded = self.guide.folded.1.contains(&index);
                        let area = egui::Rect::from_center_size(
                            egui::pos2(left + 7.0, row.center().y),
                            egui::vec2(20.0, ROW),
                        );
                        let fold = ui.interact(
                            area,
                            egui::Id::new(("fold", id, index)),
                            egui::Sense::click(),
                        );
                        fold.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                ui.is_enabled(),
                                format!(
                                    "{} {}",
                                    if folded { "Unfold" } else { "Fold" },
                                    item.title
                                ),
                            )
                        });
                        ui.painter().text(
                            area.center(),
                            egui::Align2::CENTER_CENTER,
                            if folded {
                                icons::CHEVRON_RIGHT
                            } else {
                                icons::CHEVRON_DOWN
                            },
                            crate::style::icon_font(14.0),
                            ink,
                        );
                        if fold.clicked() {
                            if folded {
                                self.guide.folded.1.remove(&index);
                            } else {
                                self.guide.folded.1.insert(index);
                            }
                        }
                    }
                    let number = item.page.map_or_else(String::new, |page| page.to_string());
                    let number = ui.painter().text(
                        egui::pos2(row.right() - 8.0, row.center().y),
                        egui::Align2::RIGHT_CENTER,
                        number,
                        egui::FontId::proportional(12.0),
                        if selected {
                            colors.on_tint
                        } else {
                            colors.muted
                        },
                    );
                    let start = left + 18.0;
                    let mut text = egui::text::LayoutJob::simple_singleline(
                        item.title.replace(['\n', '\r', '\t'], " "),
                        egui::FontId::proportional(14.0),
                        ink,
                    );
                    text.wrap = egui::text::TextWrapping::truncate_at_width(
                        (number.left() - 8.0 - start).max(10.0),
                    );
                    let text = ui.painter().layout_job(text);
                    let cut = text.elided;
                    let top = row.center().y - text.size().y / 2.0;
                    ui.painter().galley(egui::pos2(start, top), text, ink);
                    if response.clicked() {
                        go = Some((item.page, item.address.clone()));
                    }
                    let response = if cut {
                        response.on_hover_text(&item.title)
                    } else {
                        response
                    };
                    response.context_menu(|ui| {
                        for (label, change) in [
                            ("Rename…", Change::Rename),
                            ("Lead to the page shown now", Change::Here),
                            ("Move up", Change::Up),
                            ("Move down", Change::Down),
                            ("Put under the one above", Change::Inward),
                            ("Move one level out", Change::Outward),
                            ("Delete", Change::Delete),
                        ] {
                            let possible = change == Change::Rename
                                || changed(&list, index, change, page).is_some();
                            if ui
                                .add_enabled(editable && possible, egui::Button::new(label))
                                .clicked()
                            {
                                asked = Some((index, change));
                                ui.close();
                            }
                        }
                    });
                }
            });
        if let Some((index, title)) = commit {
            let new = match index {
                Some(index) => {
                    let mut new = list;
                    new[index].title = title;
                    new
                }
                None => added(&list, title, page),
            };
            if self.save_bookmarks(new, "Saving the bookmark…") {
                self.guide.draft = None;
                self.guide.folded.1.clear();
            }
        } else if let Some((index, change)) = asked {
            if change == Change::Rename {
                self.guide.draft = Some(Draft {
                    tab: id,
                    revision,
                    index: Some(index),
                    title: list[index].title.clone(),
                    focus: true,
                });
            } else if let Some(new) = changed(&list, index, change, page)
                && self.save_bookmarks(new, "Changing the bookmarks…")
            {
                self.guide.folded.1.clear();
            }
        } else if let Some((target, address)) = go {
            self.follow(target, address, ui.ctx());
        }
    }

    /// Returns the number and name once Enter is pressed.
    fn draft_field(&mut self, ui: &mut egui::Ui) -> Option<(Option<usize>, String)> {
        let draft = self.guide.draft.as_mut()?;
        let field = ui.add(
            egui::TextEdit::singleline(&mut draft.title)
                .char_limit(250)
                .desired_width(f32::INFINITY)
                .hint_text("Name")
                .id_salt("bookmark-name"),
        );
        if std::mem::take(&mut draft.focus) {
            field.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
                let end = egui::text::CCursor::new(draft.title.chars().count());
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
            return None;
        }
        if !field.lost_focus() {
            return None;
        }
        let title = draft.title.trim().to_owned();
        if ui.input(|input| input.key_pressed(egui::Key::Enter)) && !title.is_empty() {
            return Some((draft.index, title));
        }
        self.guide.draft = None;
        None
    }

    /// Go to a page. A web address is only copied: this program never goes online.
    fn follow(&mut self, target: Option<u32>, address: Option<String>, context: &egui::Context) {
        if let Some(page) = target {
            self.perform(Action::Page(page as usize - 1), context);
        } else if let Some(address) = address {
            self.message = format!("Web address copied: {address}");
            context.copy_text(address);
        }
    }

    pub(super) fn comments_panel(&mut self, ui: &mut egui::Ui) {
        let colors = crate::style::palette(ui.visuals().dark_mode);
        let Some(tab) = self.selected() else { return };
        let (id, page) = (tab.id, tab.page as u32 + 1);
        let guide = match tab.guide() {
            None => {
                ui.weak("Reading the comments…");
                return;
            }
            Some(Err(error)) => {
                let error = format!("The comments cannot be read: {error}");
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
            Some(Ok(guide)) if guide.remarks.is_empty() => {
                ui.weak("No comments yet. Select words to highlight them, or add a note.");
                ui.add_space(6.0);
                if ui.button("Add a note…").clicked() {
                    self.perform(Action::Notes, ui.ctx());
                }
                return;
            }
            Some(Ok(guide)) => guide.clone(),
        };
        ui.add(
            egui::TextEdit::singleline(&mut self.guide.filter)
                .char_limit(200)
                .hint_text("Filter by word or author…")
                .desired_width(f32::INFINITY)
                .margin(crate::style::FIELD)
                .id_salt("comment-filter"),
        );
        let wanted = self.guide.filter.trim().to_lowercase();
        let found = guide
            .remarks
            .iter()
            .filter(|remark| {
                wanted.is_empty()
                    || remark.contents.to_lowercase().contains(&wanted)
                    || remark.author.to_lowercase().contains(&wanted)
            })
            .collect::<Vec<_>>();
        ui.horizontal(|ui| {
            ui.weak(crate::style::count(found.len(), "comment"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!found.is_empty(), egui::Button::new("Copy list").small())
                    .clicked()
                {
                    let lines = found
                        .iter()
                        .map(|remark| {
                            let (_, kind) = kind_name(remark.kind);
                            let mut line = format!("Page {} · {kind}", remark.page);
                            for part in [&remark.author, &remark.contents] {
                                if !part.is_empty() {
                                    line = format!("{line} · {}", part.replace(['\r', '\n'], " "));
                                }
                            }
                            line
                        })
                        .collect::<Vec<_>>();
                    ui.ctx().copy_text(lines.join("\n"));
                    self.message = "The list of comments was copied.".into();
                }
            });
        });
        if guide.left_out > 0 {
            ui.small("Some entries are not listed because there are too many.");
        }
        ui.separator();
        let mut go = None;
        egui::ScrollArea::vertical()
            .id_salt(("comments", id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Enough for a reader; the filter reaches the rest.
                for (index, remark) in found.iter().take(500).enumerate() {
                    let (glyph, kind) = kind_name(remark.kind);
                    let area = egui::Frame::new()
                        .fill(if remark.page == page {
                            colors.tint
                        } else {
                            colors.inset
                        })
                        .corner_radius(4)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(crate::style::icon(glyph, 15.0));
                                ui.label(
                                    egui::RichText::new(kind).font(crate::style::medium(13.0)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| ui.small(format!("Page {}", remark.page)),
                                );
                            });
                            if !remark.contents.is_empty() {
                                ui.label(&remark.contents);
                            }
                            if !remark.author.is_empty() {
                                ui.small(&remark.author);
                            }
                        })
                        .response
                        .rect;
                    let response = ui.interact(
                        area,
                        egui::Id::new(("comment", id, index)),
                        egui::Sense::click(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            format!("{kind} on page {}", remark.page),
                        )
                    });
                    if response.hovered() || response.has_focus() {
                        ui.painter().rect_stroke(
                            area,
                            4.0,
                            egui::Stroke::new(1.5, colors.selection),
                            egui::StrokeKind::Inside,
                        );
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if response.clicked() {
                        go = Some(remark.page);
                    }
                    ui.add_space(6.0);
                }
                if found.len() > 500 {
                    ui.weak("Only the first 500 are shown. Use the filter to find others.");
                }
            });
        if let Some(target) = go {
            if self
                .notes_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.page != target && !dialog.has_changes())
            {
                self.notes_dialog = None;
            }
            self.perform(Action::Page(target as usize - 1), ui.ctx());
            if self.available(Action::Notes) {
                self.perform(Action::Notes, ui.ctx());
            }
        }
    }

    /// Links on the page can be clicked while no tool is open.
    pub(super) fn links_canvas(
        &mut self,
        ui: &mut egui::Ui,
        page: usize,
        info: &pdf_core::PageInfo,
        image: egui::Rect,
    ) {
        if self.tool_open() || self.words.marker.is_some() || !ui.is_enabled() {
            return;
        }
        let Some(map) = PageMap::new(info, image) else {
            return;
        };
        let Some(tab) = self.selected() else { return };
        let Some(Ok(guide)) = tab.current_guide() else {
            return;
        };
        let number = page as u32 + 1;
        let first = guide.links.partition_point(|link| link.page < number);
        let mut go = None;
        for (index, link) in guide.links[first..]
            .iter()
            .take_while(|link| link.page == number)
            .take(2000)
            .enumerate()
        {
            let Some(area) = map.rectangle(link.rectangle.map(f64::from)) else {
                continue;
            };
            let id = egui::Id::new(("link", tab.id, page, index));
            let response = ui.interact(area.intersect(image), id, egui::Sense::click());
            let name = match (link.target, &link.address) {
                (Some(page), _) => format!("Go to page {page}"),
                (None, Some(address)) => format!("Copy {address}"),
                (None, None) => continue,
            };
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Link, ui.is_enabled(), &name)
            });
            if response.has_focus() {
                ui.painter().rect_stroke(
                    area,
                    2.0,
                    egui::Stroke::new(2.0, crate::style::palette(false).selection),
                    egui::StrokeKind::Outside,
                );
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.on_hover_text(name).clicked() {
                go = Some((link.target, link.address.clone()));
            }
        }
        if let Some((target, address)) = go {
            self.follow(target, address, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SidebarMode, robot::Robot};
    use super::*;

    fn list(levels: &[u32]) -> Vec<Bookmark> {
        (1u32..)
            .zip(levels)
            .map(|(page, level)| Bookmark {
                title: page.to_string(),
                level: *level,
                page: Some(page),
                ..Bookmark::default()
            })
            .collect()
    }

    fn read(list: &[Bookmark]) -> String {
        list.iter()
            .map(|item| format!("{}{}", ".".repeat(item.level as usize), item.title))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn branches_move_as_a_whole() {
        // 1, .2, .3, ..4, .5, 6
        let start = list(&[0, 1, 1, 2, 1, 0]);
        let after = |index, change| changed(&start, index, change, 1).map(|list| read(&list));
        assert_eq!(after(2, Change::Up).unwrap(), "1 .3 ..4 .2 .5 6");
        assert_eq!(after(2, Change::Down).unwrap(), "1 .2 .5 .3 ..4 6");
        assert_eq!(after(2, Change::Inward).unwrap(), "1 .2 ..3 ...4 .5 6");
        assert_eq!(after(2, Change::Outward).unwrap(), "1 .2 .5 3 .4 6");
        assert_eq!(after(2, Change::Delete).unwrap(), "1 .2 .5 6");
        assert_eq!(after(5, Change::Up).unwrap(), "6 1 .2 .3 ..4 .5");
        assert_eq!(after(0, Change::Delete).unwrap(), "6");
        for (index, change) in [
            (0, Change::Up),
            (1, Change::Up),
            (1, Change::Inward),
            (4, Change::Down),
            (5, Change::Down),
            (0, Change::Outward),
            (0, Change::Here),
        ] {
            assert_eq!(after(index, change), None, "{index} {change:?}");
        }
        assert_eq!(shown(&start, &BTreeSet::from([2])), [0, 1, 2, 4, 5]);
        assert_eq!(shown(&start, &BTreeSet::from([0, 2])), [0, 5]);
        assert_eq!(
            read(&added(&start, "new".into(), 1)),
            "1 .new .2 .3 ..4 .5 6"
        );
        assert_eq!(
            read(&added(&start, "new".into(), 9)),
            "1 .2 .3 ..4 .5 6 new"
        );
        assert_eq!(read(&added(&[], "new".into(), 9)), "new");
    }

    #[test]
    fn a_bookmark_is_added_renamed_and_followed() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.show_sidebar = true;
        robot.app.sidebar_mode = SidebarMode::Bookmarks;
        let read = |app: &EditorApp| {
            app.selected()
                .is_some_and(|tab| tab.current_guide().is_some())
        };
        robot.wait("the bookmarks", read);
        robot.step(vec![]);
        robot.click_label("Chapter three");
        assert_eq!(robot.app.selected().unwrap().page, 2);
        robot.click_label("+ Bookmark this page");
        robot.step(vec![]);
        robot.write("My place");
        robot.key(egui::Key::Enter, egui::Modifiers::NONE);
        robot.wait("the new bookmark", |app| {
            !app.busy && app.selected().is_some_and(|tab| tab.status.revision == 1) && read(app)
        });
        let titles = |robot: &Robot| {
            let guide = robot.app.selected().unwrap().guide().unwrap();
            let guide = guide.as_ref().unwrap();
            guide
                .bookmarks
                .iter()
                .map(|item| (item.title.clone(), item.page))
                .collect::<Vec<_>>()
        };
        assert!(titles(&robot).contains(&("My place".into(), Some(3))));
        // Escape leaves the name alone.
        robot.step(vec![]);
        robot.click_label("+ Bookmark this page");
        robot.step(vec![]);
        robot.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(robot.app.guide.draft.is_none() && !robot.app.busy);
    }

    #[test]
    fn marks_are_listed_and_lead_to_their_page() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        let id = robot.app.selected().unwrap().id;
        let markup = pdf_core::Markup {
            page: 3,
            kind: NoteKind::Highlight,
            quads: vec![[[72.0, 700.0], [200.0, 700.0], [200.0, 720.0], [72.0, 720.0]]],
            color: [1.0, 0.9, 0.2],
            contents: "Look here".into(),
            author: "Ada".into(),
        };
        let edit = Edit::Markup {
            revision: 0,
            markup,
        };
        assert!(robot.app.send(Command::Edit { id, edit }, "…"));
        robot.app.show_sidebar = true;
        robot.app.sidebar_mode = SidebarMode::Comments;
        robot.wait("the comments", |app| {
            !app.busy
                && app
                    .selected()
                    .is_some_and(|tab| tab.status.revision == 1 && tab.current_guide().is_some())
        });
        robot.step(vec![]);
        assert!(robot.shows("Look here") && robot.shows("Ada"));
        robot.click_label("Look here");
        assert_eq!(robot.app.selected().unwrap().page, 2);
        robot.wait("the notes panel", |app| {
            app.notes_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.read())
        });
        robot.app.notes_dialog = None;
        robot.app.guide.filter = "nobody".into();
        robot.step(vec![]);
        assert!(!robot.shows("Look here"));
    }
}
