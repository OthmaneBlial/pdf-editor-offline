//! All pages side by side: choose several, drag them to a new place, turn, copy,
//! remove or extract them, and bring in pages of another PDF.

use super::{Action, EditorApp};
use crate::icons;
use crate::state::Tab;
use crate::style::{icon, icon_button};
use crate::thumbnails::{MAX_GRID, ThumbnailKey};
use crate::worker::{Command, Edit};
use eframe::egui::{self, Key, Modifiers, vec2};
use std::collections::BTreeSet;
use std::path::PathBuf;

const TILE: egui::Vec2 = vec2(156.0, 176.0);
const MARGIN: f32 = 20.0;

/// What an accepted change does to the pages, to keep pictures and selection.
enum Change {
    /// The earlier page behind each new one, and the pages selected then.
    Pages(Vec<Option<usize>>, BTreeSet<usize>),
    /// New pages before this one.
    Insert(usize),
}

pub(super) struct Grid {
    pub tab: u64,
    pub selected: BTreeSet<usize>,
    /// The page the keyboard is on, and where a range starts.
    cursor: usize,
    anchor: usize,
    dragging: bool,
    pending: Option<Change>,
    /// Document number given to extracted pages.
    pub expected: Option<u64>,
    pub error: Option<String>,
    columns: usize,
    reveal: bool,
}

impl Grid {
    fn new(tab: &Tab) -> Self {
        Self {
            tab: tab.id,
            selected: BTreeSet::from([tab.page]),
            cursor: tab.page,
            anchor: tab.page,
            dragging: false,
            pending: None,
            expected: None,
            error: None,
            columns: 1,
            reveal: true,
        }
    }

    fn numbers(&self) -> Vec<u32> {
        self.selected.iter().map(|page| *page as u32 + 1).collect()
    }

    fn choose(&mut self, page: usize, modifiers: Modifiers) {
        if modifiers.shift {
            if !modifiers.command {
                self.selected.clear();
            }
            self.selected
                .extend(self.anchor.min(page)..=self.anchor.max(page));
        } else {
            if !modifiers.command {
                self.selected.clear();
                self.selected.insert(page);
            } else if !self.selected.remove(&page) {
                self.selected.insert(page);
            }
            self.anchor = page;
        }
        self.cursor = page;
        self.error = None;
    }
}

/// The order after moving the selected pages, together, before the page at `target`.
fn moved(count: usize, selected: &BTreeSet<usize>, target: usize) -> Vec<usize> {
    let rest = |range: std::ops::Range<usize>| range.filter(|page| !selected.contains(page));
    rest(0..target)
        .chain(selected.iter().copied())
        .chain(rest(target..count))
        .collect()
}

impl EditorApp {
    pub(super) fn toggle_grid(&mut self) {
        self.leave_tool();
        self.grid = match self.selected() {
            Some(tab) if self.grid_tab().is_none() => Some(Grid::new(tab)),
            _ => None,
        };
        self.words = Default::default();
    }

    /// The document whose pages are being arranged, when it is the one in front.
    pub(super) fn grid_tab(&self) -> Option<&Tab> {
        let grid = self.grid.as_ref()?;
        self.selected().filter(|tab| tab.id == grid.tab)
    }

    fn grid_edit(&mut self, edit: Edit, change: Change, message: &str) -> bool {
        let Some(id) = self
            .grid_tab()
            .filter(|tab| tab.editable())
            .map(|tab| tab.id)
        else {
            return false;
        };
        let sent = self.pending_saves.is_empty() && self.send(Command::Edit { id, edit }, message);
        if let Some(grid) = self.grid.as_mut().filter(|_| sent) {
            grid.pending = Some(change);
            grid.error = None;
        }
        sent
    }

    /// Commands about pages act on the selected ones here. Returns whether this did.
    pub(super) fn grid_action(&mut self, action: Action) -> bool {
        let Some(tab) = self.grid_tab() else {
            return false;
        };
        let (id, revision, count, page) = (
            tab.id,
            tab.status.revision,
            tab.status.info.page_count,
            tab.page as u32 + 1,
        );
        let Some(grid) = &self.grid else {
            return false;
        };
        let pages = grid.numbers();
        let selected = grid.selected.clone();
        let same = || (0..count).map(Some).collect::<Vec<_>>();
        match action {
            Action::Rotate(_)
            | Action::Move(_)
            | Action::DuplicatePages
            | Action::DeletePages
            | Action::ExtractPages
                if pages.is_empty() =>
            {
                self.message = "Select pages first.".into();
            }
            Action::Rotate(degrees) => {
                let mut from = same();
                for page in &selected {
                    from[*page] = None;
                }
                self.grid_edit(
                    Edit::RotatePages {
                        revision,
                        pages,
                        degrees,
                    },
                    Change::Pages(from, selected),
                    "Rotating the pages…",
                );
            }
            Action::Move(earlier) => {
                let (first, last) = (selected.first(), selected.last());
                let target = if earlier {
                    first.and_then(|page| page.checked_sub(1))
                } else {
                    last.map(|page| page + 2).filter(|page| *page <= count)
                };
                if let Some(target) = target {
                    self.move_selected(target);
                }
            }
            Action::DuplicatePages => {
                let mut from = Vec::new();
                let mut copies = BTreeSet::new();
                for page in 0..count {
                    from.push(Some(page));
                    if selected.contains(&page) {
                        copies.insert(from.len());
                        from.push(Some(page));
                    }
                }
                self.grid_edit(
                    Edit::DuplicatePages {
                        revision,
                        pages,
                        page,
                    },
                    Change::Pages(from, copies),
                    "Copying the pages…",
                );
            }
            Action::DeletePages if pages.len() == count => {
                self.message = "A document needs at least one page.".into();
            }
            Action::DeletePages => {
                let from = (0..count)
                    .filter(|page| !selected.contains(page))
                    .map(Some)
                    .collect();
                self.grid_edit(
                    Edit::DeletePages {
                        revision,
                        pages,
                        page,
                    },
                    Change::Pages(from, BTreeSet::new()),
                    "Deleting the pages…",
                );
            }
            Action::ExtractPages => {
                let new_id = self.next_id;
                if self.tabs.len() < crate::worker::MAX_TABS
                    && new_id < u64::MAX - 1
                    && self.send(
                        Command::ExtractPages {
                            id,
                            new_id,
                            revision,
                            pages,
                        },
                        "Extracting the pages…",
                    )
                {
                    self.next_id = new_id + 1;
                    if let Some(grid) = &mut self.grid {
                        grid.expected = Some(new_id);
                    }
                }
            }
            // Leave the overview for commands about one page or its words.
            Action::Crop
            | Action::InsertBlank
            | Action::Page(_)
            | Action::Next
            | Action::Previous
            | Action::LastPage
            | Action::Search
            | Action::PageText
            | Action::Bookmarks
            | Action::Comments
            | Action::Notes
            | Action::Forms
            | Action::TextOverlay
            | Action::NumberPages
            | Action::VectorOverlay
            | Action::ImageOverlay
            | Action::ContentText
            | Action::Mark(_)
            | Action::VisualSignature
            | Action::TypedSignature
            | Action::ImageSignature
            | Action::ReplaceImage
            | Action::RedactText
            | Action::RedactImages
            | Action::Fit(_)
            | Action::View(_)
            | Action::Zoom(_)
            | Action::ZoomBy(_) => {
                let first = grid.selected.first().copied();
                self.grid = None;
                if let (Some(first), Some(tab)) = (first, self.selected_mut()) {
                    tab.set_page(first);
                }
                return false;
            }
            Action::Scroll(_) => {}
            _ => return false,
        }
        true
    }

    fn move_selected(&mut self, target: usize) {
        let Some(tab) = self.grid_tab() else { return };
        let (count, revision, page) = (
            tab.status.info.page_count,
            tab.status.revision,
            tab.page as u32 + 1,
        );
        let Some(selected) = self.grid.as_ref().map(|grid| grid.selected.clone()) else {
            return;
        };
        let order = moved(count, &selected, target);
        if order.is_sorted() {
            return;
        }
        let places = (0..count)
            .filter(|place| selected.contains(&order[*place]))
            .collect::<BTreeSet<_>>();
        let sent = self.grid_edit(
            Edit::Arrange {
                revision,
                order: order.iter().map(|page| *page as u32 + 1).collect(),
                page,
            },
            Change::Pages(order.into_iter().map(Some).collect(), places.clone()),
            "Moving the pages…",
        );
        if let (true, Some(grid)) = (sent, &mut self.grid) {
            grid.cursor = places.first().copied().unwrap_or(0);
            grid.anchor = grid.cursor;
        }
    }

    /// Bring in every page of another PDF after the selection, or at the end.
    pub(super) fn insert_file(&mut self, path: PathBuf) {
        let Some(tab) = self.grid_tab() else { return };
        let revision = tab.status.revision;
        let place = self
            .grid
            .as_ref()
            .and_then(|grid| grid.selected.last())
            .map_or(tab.status.info.page_count, |last| last + 1);
        self.grid_edit(
            Edit::InsertPages {
                revision,
                path,
                position: place as u32 + 1,
            },
            Change::Insert(place),
            "Inserting the pages…",
        );
    }

    /// Keep pictures and the selection right after a change to the document.
    pub(super) fn grid_updated(&mut self, id: u64, old_revision: u64, old_count: usize) {
        let Some(grid) = self.grid.as_mut().filter(|grid| grid.tab == id) else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let count = tab.status.info.page_count;
        let change = match grid.pending.take() {
            Some(Change::Insert(place)) => {
                let added = count.saturating_sub(old_count);
                let from = (0..place)
                    .map(Some)
                    .chain(std::iter::repeat_n(None, added))
                    .chain((place..old_count).map(Some))
                    .collect();
                grid.cursor = place;
                grid.reveal = true;
                Some((from, (place..place + added).collect()))
            }
            Some(Change::Pages(from, selected)) => Some((from, selected)),
            None => None,
        };
        if let Some((from, selected)) = change.filter(|(from, _)| from.len() == count) {
            for (page, old) in from.into_iter().enumerate() {
                let key = |revision, page, index: usize| {
                    let info = tab.status.info.pages.get(index)?;
                    ThumbnailKey::new(id, revision, page, info, tab.device_ratio).ok()
                };
                if let Some(old) = old
                    && let (Some(before), Some(after)) = (
                        key(old_revision, old, page),
                        key(tab.status.revision, page, page),
                    )
                {
                    self.thumbnails.share(before, after);
                }
            }
            grid.selected = selected;
        } else {
            // Undo can bring back any other state.
            grid.selected.clear();
        }
        grid.selected.retain(|page| *page < count);
        grid.cursor = grid.cursor.min(count.saturating_sub(1));
        grid.anchor = grid.anchor.min(count.saturating_sub(1));
    }

    /// A refused change is explained above the pages.
    pub(super) fn grid_refused(&mut self, id: u64, message: &str) -> bool {
        let Some(grid) = self.grid.as_mut().filter(|grid| {
            (grid.tab == id && grid.pending.is_some())
                || grid.expected == Some(id)
                || (grid.tab == id && grid.expected.is_some())
        }) else {
            return false;
        };
        grid.pending = None;
        grid.expected = None;
        grid.error = Some(message.into());
        self.message = message.into();
        true
    }

    /// Keys of the overview come before those for reading.
    pub(super) fn grid_keys(&mut self, context: &egui::Context) {
        if self.palette_open || self.shortcuts_open || egui::Popup::is_any_open(context) {
            return;
        }
        let Some(count) = self.grid_tab().map(|tab| tab.status.info.page_count) else {
            return;
        };
        // A focused button keeps Enter and Space for itself.
        let on_control = context.memory(|memory| memory.focused().is_some());
        let mut action = None;
        let mut open = None;
        let mut leave = false;
        let Some(grid) = &mut self.grid else { return };
        context.input_mut(|input| {
            let columns = grid.columns.max(1);
            if input.consume_key(Modifiers::ALT, Key::ArrowLeft)
                || input.consume_key(Modifiers::ALT, Key::ArrowUp)
            {
                action = Some(Action::Move(true));
            }
            if input.consume_key(Modifiers::ALT, Key::ArrowRight)
                || input.consume_key(Modifiers::ALT, Key::ArrowDown)
            {
                action = Some(Action::Move(false));
            }
            for (key, next) in [
                (Key::ArrowLeft, grid.cursor.checked_sub(1)),
                (Key::ArrowRight, Some(grid.cursor + 1)),
                (Key::ArrowUp, grid.cursor.checked_sub(columns)),
                (Key::ArrowDown, Some(grid.cursor + columns)),
                (Key::Home, Some(0)),
                (Key::End, Some(count - 1)),
            ] {
                let range = input.consume_key(Modifiers::SHIFT, key);
                if (range || input.consume_key(Modifiers::NONE, key))
                    && let Some(next) = next.filter(|next| *next < count)
                {
                    let modifiers = if range {
                        Modifiers::SHIFT
                    } else {
                        Modifiers::NONE
                    };
                    grid.choose(next, modifiers);
                    grid.reveal = true;
                    break;
                }
            }
            if input.consume_key(Modifiers::COMMAND, Key::A) {
                grid.selected = (0..count).collect();
            }
            if input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
            {
                action = Some(Action::DeletePages);
            }
            if !on_control && input.consume_key(Modifiers::NONE, Key::Enter) {
                open = Some(grid.cursor);
            }
            if input.consume_key(Modifiers::NONE, Key::Escape) {
                if grid.dragging {
                    grid.dragging = false;
                } else {
                    leave = true;
                }
            }
        });
        if let Some(action) = action
            && !self.busy
        {
            self.grid_action(action);
        }
        if leave || open.is_some() {
            self.leave_grid(open);
        }
    }

    fn leave_grid(&mut self, page: Option<usize>) {
        self.grid = None;
        if let (Some(page), Some(tab)) = (page, self.selected_mut()) {
            tab.set_page(page);
        }
    }

    pub(super) fn grid_ui(&mut self, ui: &mut egui::Ui) {
        let colors = crate::style::palette(ui.visuals().dark_mode);
        egui::Panel::top("grid-actions")
            .resizable(false)
            .exact_size(crate::style::TOOLBAR)
            .frame(
                egui::Frame::new()
                    .fill(colors.inset)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| self.grid_actions(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(colors.canvas))
            .show(ui, |ui| self.grid_pages(ui));
    }

    fn grid_actions(&mut self, ui: &mut egui::Ui) {
        let Some(tab) = self.grid_tab() else { return };
        let count = tab.status.info.page_count;
        let ready = tab.editable() && !self.busy && self.pending_saves.is_empty();
        let read_only = !tab.editable();
        let room = self.tabs.len() < crate::worker::MAX_TABS;
        let Some(grid) = &self.grid else { return };
        let chosen = grid.selected.len();
        let some = ready && chosen > 0;
        let error = grid.error.clone();
        let dark = ui.visuals().dark_mode;
        let wide = ui.available_width() > 900.0;
        let mut action = None;
        let mut insert = false;
        let mut done = false;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let status = match chosen {
                0 => "No page selected".into(),
                chosen => format!(
                    "{chosen} of {} selected",
                    crate::style::count(count, "page")
                ),
            };
            ui.add_sized(
                [168.0, 28.0],
                egui::Label::new(egui::RichText::new(status).font(crate::style::medium(13.5)))
                    .halign(egui::Align::Min),
            );
            for (glyph, name, command, enabled) in [
                (icons::ROTATE_CCW, "Rotate left", Action::Rotate(-90), some),
                (icons::ROTATE_CW, "Rotate right", Action::Rotate(90), some),
                (
                    icons::CHEVRON_LEFT,
                    "Move earlier (Alt+Left)",
                    Action::Move(true),
                    some && !grid.selected.contains(&0),
                ),
                (
                    icons::CHEVRON_RIGHT,
                    "Move later (Alt+Right)",
                    Action::Move(false),
                    some && !grid.selected.contains(&(count - 1)),
                ),
            ] {
                if icon_button(ui, glyph, name, enabled, false).clicked() {
                    action = Some(command);
                }
            }
            crate::style::flat(ui);
            for (glyph, name, help, command, enabled) in [
                (
                    icons::COPY,
                    "Duplicate",
                    "Put a copy after each selected page",
                    Action::DuplicatePages,
                    some,
                ),
                (
                    icons::FILE_OUTPUT,
                    "Extract",
                    "Open the selected pages as a new document",
                    Action::ExtractPages,
                    some && room,
                ),
                (
                    icons::TRASH_2,
                    "Delete",
                    "Remove the selected pages",
                    Action::DeletePages,
                    some && chosen < count,
                ),
            ] {
                let clicked = if wide {
                    ui.add_enabled(enabled, egui::Button::new((icon(glyph, 16.0), name)))
                        .on_hover_text(help)
                        .clicked()
                } else {
                    icon_button(ui, glyph, name, enabled, false).clicked()
                };
                if clicked {
                    action = Some(command);
                }
            }
            let help = "Add all pages of another PDF after the selected ones, or at the end";
            insert = if wide {
                let button = egui::Button::new((icon(icons::PLUS, 16.0), "Insert PDF…"));
                ui.add_enabled(ready, button).on_hover_text(help).clicked()
            } else {
                icon_button(ui, icons::PLUS, "Insert PDF…", ready, false).clicked()
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                done = ui.add(crate::style::primary("Done", dark)).clicked();
                if let Some(error) = &error {
                    ui.add(
                        egui::Label::new(egui::RichText::new(error).color(colors_danger(ui)))
                            .truncate(),
                    )
                    .on_hover_text(error);
                } else if read_only {
                    ui.weak("This document is read only.");
                } else if ui.available_width() > 210.0 {
                    ui.weak("Drag pages to move them.");
                }
            });
        });
        if let Some(action) = action {
            self.grid_action(action);
        }
        if done {
            let page = self
                .grid
                .as_ref()
                .and_then(|grid| grid.selected.first().copied());
            self.leave_grid(page);
        }
        if insert
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("PDF document", &["pdf"])
                .pick_file()
        {
            self.insert_file(path);
        }
    }

    fn grid_pages(&mut self, ui: &mut egui::Ui) {
        self.visible_thumbnails.clear();
        let colors = crate::style::palette(ui.visuals().dark_mode);
        let busy = self.busy;
        let Some(mut grid) = self.grid.take() else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == grid.tab) else {
            return;
        };
        let movable = tab.editable() && !busy;
        let count = tab.status.info.page_count;
        let columns = (((ui.available_width() - MARGIN * 2.0) / TILE.x) as usize).max(1);
        grid.columns = columns;
        let left = ((ui.available_width() - columns as f32 * TILE.x) / 2.0).max(0.0);
        let rows = count.div_ceil(columns);
        let height = ui.available_height();
        let view = ui.available_rect_before_wrap();
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("page-grid", tab.id))
            .auto_shrink([false, false]);
        let offset_id = egui::Id::new(("page-grid-offset", tab.id));
        if std::mem::take(&mut grid.reveal) {
            let offset = ui
                .data(|data| data.get_temp::<f32>(offset_id))
                .unwrap_or(0.0);
            let top = MARGIN + (grid.cursor / columns) as f32 * TILE.y;
            let offset = offset.clamp((top + TILE.y + MARGIN - height).max(0.0), top.max(0.0));
            area = area.vertical_scroll_offset(offset);
        }
        let mut open = None;
        let mut target = None;
        let output = area.show_viewport(ui, |ui, viewport| {
            ui.set_height(rows as f32 * TILE.y + MARGIN * 2.0);
            let origin = ui.min_rect().min + vec2(left, MARGIN);
            let first = (((viewport.top() - MARGIN) / TILE.y).floor().max(0.0) as usize) * columns;
            let last = (((viewport.bottom() - MARGIN) / TILE.y).ceil().max(0.0) as usize * columns)
                .min(count);
            for page in first..last {
                let place = vec2((page % columns) as f32, (page / columns) as f32) * TILE;
                let tile = egui::Rect::from_min_size(origin + place, TILE).shrink(4.0);
                let response = ui.interact(
                    tile,
                    ui.id().with(("page", page)),
                    egui::Sense::click_and_drag(),
                );
                let chosen = grid.selected.contains(&page);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        chosen,
                        format!("Page {}", page + 1),
                    )
                });
                if response.double_clicked() {
                    open = Some(page);
                } else if response.clicked() {
                    grid.choose(page, ui.input(|input| input.modifiers));
                }
                if response.drag_started() && movable {
                    if !grid.selected.contains(&page) {
                        grid.choose(page, Modifiers::NONE);
                    }
                    grid.dragging = true;
                }
                let key = tab.status.info.pages.get(page).and_then(|info| {
                    ThumbnailKey::new(tab.id, tab.status.revision, page, info, tab.device_ratio)
                        .ok()
                });
                if let Some(key) = key
                    && self.visible_thumbnails.len() < MAX_GRID
                {
                    self.visible_thumbnails.push(key);
                }
                let chosen = grid.selected.contains(&page);
                let painter = ui.painter();
                if chosen || response.hovered() {
                    let fill = if chosen { colors.tint } else { colors.inset };
                    painter.rect_filled(tile, 6.0, fill);
                }
                if chosen {
                    painter.rect_stroke(
                        tile,
                        6.0,
                        egui::Stroke::new(2.0, colors.selection),
                        egui::StrokeKind::Inside,
                    );
                }
                let size = key.map_or(vec2(96.0, 128.0), |key| key.display_size());
                let middle = egui::pos2(tile.center().x, tile.top() + 10.0 + 64.0);
                let sheet = egui::Rect::from_center_size(middle, size);
                painter.rect_filled(sheet, 0.0, egui::Color32::WHITE);
                let picture = key.and_then(|key| self.thumbnails.get(key));
                if let Some(texture) = picture.and_then(|entry| entry.texture.as_ref()) {
                    let faded = grid.dragging && chosen;
                    painter.image(
                        texture.id(),
                        sheet,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE.gamma_multiply(if faded { 0.4 } else { 1.0 }),
                    );
                }
                painter.rect_stroke(
                    sheet,
                    0.0,
                    egui::Stroke::new(1.0, colors.border),
                    egui::StrokeKind::Outside,
                );
                painter.text(
                    egui::pos2(tile.center().x, tile.bottom() - 12.0),
                    egui::Align2::CENTER_CENTER,
                    page + 1,
                    crate::style::medium(13.0),
                    if chosen { colors.on_tint } else { colors.text },
                );
            }
            let pointer = ui.input(|input| input.pointer.latest_pos());
            if let Some(pointer) = pointer.filter(|_| grid.dragging) {
                let at = pointer - origin;
                let row = ((at.y / TILE.y).floor().max(0.0) as usize).min(rows - 1);
                let column = ((at.x / TILE.x).round().max(0.0) as usize).min(columns);
                let place = (row * columns + column).min(count);
                target = Some(place);
                // The gap is drawn in the row the pointer is on.
                let column = place - row * columns;
                let x = origin.x + column as f32 * TILE.x;
                let y = origin.y + row as f32 * TILE.y;
                ui.painter().line_segment(
                    [egui::pos2(x, y + 6.0), egui::pos2(x, y + TILE.y - 6.0)],
                    egui::Stroke::new(4.0, colors.selection),
                );
                // Long documents scroll while the pointer waits at an edge.
                let above = (view.top() + 48.0 - pointer.y).max(0.0);
                let below = (pointer.y - view.bottom() + 48.0).max(0.0);
                if above > 0.0 || below > 0.0 {
                    ui.scroll_with_delta(vec2(0.0, (above - below).clamp(-48.0, 48.0) * 0.4));
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.data_mut(|data| data.insert_temp(offset_id, output.state.offset.y));
        if grid.dragging {
            ui.set_cursor_icon(egui::CursorIcon::Grabbing);
            let many = grid.selected.len();
            if let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) {
                let text = crate::style::count(many, "page");
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("dragged-pages"),
                ));
                let galley =
                    painter.layout_no_wrap(text, crate::style::medium(13.0), colors.on_selection);
                let label = egui::Rect::from_min_size(
                    pointer + vec2(14.0, 10.0),
                    galley.size() + vec2(20.0, 12.0),
                );
                painter.rect_filled(label, 4.0, colors.selection);
                painter.galley(label.min + vec2(10.0, 6.0), galley, colors.on_selection);
            }
        }
        let released = grid.dragging && !ui.input(|input| input.pointer.any_down());
        if released {
            grid.dragging = false;
        }
        self.grid = Some(grid);
        if let Some(target) = target.filter(|_| released) {
            self.move_selected(target);
        }
        if open.is_some() {
            self.leave_grid(open);
        }
    }
}

fn colors_danger(ui: &egui::Ui) -> egui::Color32 {
    crate::style::palette(ui.visuals().dark_mode).danger
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::robot::Robot;
    use super::*;

    #[test]
    fn selected_pages_move_together() {
        let some = |pages: &[usize]| pages.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(moved(5, &some(&[1, 3]), 0), [1, 3, 0, 2, 4]);
        assert_eq!(moved(5, &some(&[0, 3]), 5), [1, 2, 4, 0, 3]);
        assert_eq!(moved(5, &some(&[1, 2]), 2), [0, 1, 2, 3, 4]);
        assert_eq!(moved(3, &some(&[0, 1, 2]), 1), [0, 1, 2]);
    }

    /// Five pages that say PAGE 1 to PAGE 5, opened in the overview.
    fn robot(directory: &tempfile::TempDir) -> Robot {
        use lopdf::{Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.7");
        let root = doc.new_object_id();
        let font =
            doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
        let mut kids = vec![];
        for page in 1..=5 {
            let content = doc.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 20 Tf 30 120 Td (PAGE {page}) Tj ET").into_bytes(),
            ));
            let page =
                doc.add_object(dictionary! {"Type"=>"Page","Parent"=>root,"Contents"=>content});
            kids.push(Object::Reference(page));
        }
        doc.objects.insert(
            root,
            dictionary! {"Type"=>"Pages","Count"=>5,"Kids"=>kids,
            "MediaBox"=>vec![0.into(),0.into(),200.into(),300.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}}
            .into(),
        );
        let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
        doc.trailer.set("Root", catalog);
        let path = directory.path().join("five.pdf");
        doc.save(&path).unwrap();
        let mut robot = Robot::open(path.to_str().unwrap());
        robot.click_label("Arrange");
        assert!(robot.app.grid.is_some());
        robot.wait("the pictures", |app| {
            app.visible_thumbnails.len() == 5
                && app
                    .visible_thumbnails
                    .iter()
                    .all(|key| app.thumbnails.contains(*key))
        });
        robot
    }

    /// Middle of a page in the overview, from its number below the picture.
    fn tile(robot: &Robot, page: usize) -> egui::Pos2 {
        let label = page.to_string();
        robot
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label && text.pos.y > 120.0 => {
                    Some(text.pos + vec2(3.0, -70.0))
                }
                _ => None,
            })
            .unwrap()
    }

    /// The words of every page after saving to a new file and reading it back.
    fn saved(robot: &mut Robot, directory: &tempfile::TempDir) -> Vec<String> {
        let id = robot.app.active.unwrap();
        let path = directory.path().join(format!("out-{}.pdf", robot.time));
        assert!(robot.app.send(
            Command::Save {
                id,
                path: path.clone()
            },
            "Saving"
        ));
        robot.wait("saving", |app| !app.busy);
        let doc = pdf_core::PdfDocument::open(path, None).unwrap();
        (1..=doc.page_count() as u32)
            .map(|page| {
                let text = doc.extract_text(&[page]).unwrap();
                text.trim().trim_start_matches("PAGE ").to_owned()
            })
            .collect()
    }

    fn selection(robot: &Robot) -> Vec<usize> {
        let grid = robot.app.grid.as_ref().unwrap();
        grid.selected.iter().map(|page| page + 1).collect()
    }

    fn press(robot: &mut Robot, page: usize, modifiers: Modifiers) {
        robot.held = modifiers;
        robot.click(tile(robot, page));
        robot.held = Modifiers::NONE;
        robot.time += 1.0;
        robot.step(vec![]);
    }

    #[test]
    fn dragging_moves_the_selected_pages_and_keeps_their_pictures() {
        let directory = tempfile::tempdir().unwrap();
        let mut robot = robot(&directory);
        let (from, to) = (tile(&robot, 2), tile(&robot, 5));
        robot.move_to(from);
        robot.button(true);
        robot.move_to(from + vec2(30.0, 5.0));
        robot.move_to(to + vec2(60.0, 0.0));
        assert!(robot.shows("1 page"));
        robot.button(false);
        assert!(robot.app.busy);
        robot.wait("the move", |app| !app.busy);
        assert_eq!(selection(&robot), [5]);
        // Every picture was carried over, so none is asked for again.
        assert!(robot.app.wanted_views(false).is_empty());
        assert_eq!(saved(&mut robot, &directory), ["1", "3", "4", "5", "2"]);
        robot.key(Key::Z, Modifiers::COMMAND);
        robot.wait("undo", |app| !app.busy);
        assert_eq!(saved(&mut robot, &directory), ["1", "2", "3", "4", "5"]);
    }

    #[test]
    fn ranges_and_single_pages_are_chosen_with_mouse_and_keyboard() {
        let directory = tempfile::tempdir().unwrap();
        let mut robot = robot(&directory);
        press(&mut robot, 2, Modifiers::NONE);
        assert_eq!(selection(&robot), [2]);
        press(&mut robot, 4, Modifiers::SHIFT);
        assert_eq!(selection(&robot), [2, 3, 4]);
        press(&mut robot, 3, Modifiers::COMMAND);
        assert_eq!(selection(&robot), [2, 4]);
        robot.key(Key::A, Modifiers::COMMAND);
        assert_eq!(selection(&robot).len(), 5);
        assert!(robot.shows("5 of 5 pages selected"));
        robot.key(Key::Home, Modifiers::NONE);
        robot.key(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(selection(&robot), [1, 2]);
        // Alt with an arrow moves them without a mouse.
        robot.key(Key::ArrowRight, Modifiers::ALT);
        robot.wait("the move", |app| !app.busy);
        assert_eq!(selection(&robot), [2, 3]);
        assert_eq!(saved(&mut robot, &directory), ["3", "1", "2", "4", "5"]);
        robot.key(Key::Enter, Modifiers::NONE);
        assert!(robot.app.grid.is_none());
    }

    #[test]
    fn pages_are_turned_copied_deleted_and_extracted() {
        let directory = tempfile::tempdir().unwrap();
        let mut robot = robot(&directory);
        press(&mut robot, 2, Modifiers::NONE);
        press(&mut robot, 4, Modifiers::COMMAND);
        robot.key(Key::R, Modifiers::COMMAND);
        robot.wait("turning", |app| !app.busy);
        let turned = robot.app.selected().unwrap().status.info.pages.iter();
        assert_eq!(
            turned.map(|page| page.rotation).collect::<Vec<_>>(),
            [0, 90, 0, 90, 0]
        );
        assert_eq!(selection(&robot), [2, 4]);
        robot.click_label("Duplicate");
        robot.wait("copying", |app| !app.busy);
        assert_eq!(selection(&robot), [3, 6]);
        assert_eq!(
            saved(&mut robot, &directory),
            ["1", "2", "2", "3", "4", "4", "5"]
        );
        robot.key(Key::Delete, Modifiers::NONE);
        robot.wait("deleting", |app| !app.busy);
        assert!(selection(&robot).is_empty());
        assert_eq!(saved(&mut robot, &directory), ["1", "2", "3", "4", "5"]);
        press(&mut robot, 5, Modifiers::NONE);
        press(&mut robot, 1, Modifiers::COMMAND);
        robot.click_label("Extract");
        robot.wait("extracting", |app| !app.busy && app.tabs.len() == 2);
        assert_eq!(saved(&mut robot, &directory), ["1", "5"]);
    }

    #[test]
    fn another_pdf_goes_after_the_selected_page_and_bad_files_change_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let mut robot = robot(&directory);
        press(&mut robot, 1, Modifiers::NONE);
        let bad = directory.path().join("bad.pdf");
        std::fs::write(&bad, "nothing useful").unwrap();
        robot.app.insert_file(bad);
        robot.wait("the refusal", |app| !app.busy);
        let grid = robot.app.grid.as_ref().unwrap();
        assert!(grid.error.is_some());
        assert_eq!(selection(&robot), [1]);
        robot.app.insert_file(directory.path().join("five.pdf"));
        robot.wait("the pages", |app| !app.busy);
        assert_eq!(selection(&robot), [2, 3, 4, 5, 6]);
        assert_eq!(
            saved(&mut robot, &directory),
            ["1", "1", "2", "3", "4", "5", "2", "3", "4", "5"]
        );
        // All but one page can go.
        robot.key(Key::A, Modifiers::COMMAND);
        robot.key(Key::Delete, Modifiers::NONE);
        assert!(!robot.app.busy);
        assert!(robot.app.message.contains("at least one page"));
        robot.key(Key::Escape, Modifiers::NONE);
        assert!(robot.app.grid.is_none());
    }
}
