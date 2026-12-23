use super::{EditorApp, text_overlay::placement::PageMap};
use crate::worker::{Command, Edit, NotesKey};
use eframe::egui;
use pdf_core::NoteKind;
use pdf_worker::document::{NoteChange, NoteEntry};
pub(super) struct Dialog {
    pub key: NotesKey,
    pub submitting: bool,
    pub stale: bool,
    pub error: Option<String>,
    entries: Option<Vec<NoteEntry>>,
    next_offset: Option<u32>,
    selected: Option<usize>,
    contents: String,
    author: String,
    rectangle: [f32; 4],
    initial_rectangle: [f32; 4],
    confirm_remove: bool,
    /// Continue typing after a click on the page.
    focus: bool,
}

impl Dialog {
    pub(super) fn has_changes(&self) -> bool {
        match self
            .selected
            .and_then(|index| self.entries.as_ref()?.get(index))
        {
            Some(entry) => self.contents != entry.note.contents || self.author != entry.note.author,
            None => {
                !self.contents.is_empty()
                    || !self.author.is_empty()
                    || self.rectangle != self.initial_rectangle
            }
        }
    }
    #[cfg(test)]
    pub(super) fn read(&self) -> bool {
        self.entries.is_some()
    }
    #[cfg(test)]
    pub(super) fn listed(&self) -> Vec<&pdf_core::Note> {
        self.entries
            .iter()
            .flatten()
            .map(|entry| &entry.note)
            .collect()
    }
    fn valid(&self) -> bool {
        self.contents.len() <= pdf_core::MAX_NOTE_CONTENT_BYTES
            && self.author.len() <= pdf_core::MAX_NOTE_AUTHOR_BYTES
            && !self.contents.contains('\0')
            && !self.author.contains('\0')
            && self.rectangle.iter().all(|n| n.is_finite())
    }
    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.confirm_remove = false;
        self.error = None;
        if let Some(entry) = index.and_then(|index| self.entries.as_ref()?.get(index)) {
            self.contents = entry.note.contents.clone();
            self.author = entry.note.author.clone();
            self.rectangle = entry.note.rectangle;
        } else {
            self.contents.clear();
            self.author.clear();
            self.rectangle = self.initial_rectangle;
        }
    }
}
impl EditorApp {
    pub(super) fn open_notes(&mut self) {
        if self.busy || self.notes_dialog.is_some() {
            return;
        }
        let Some(tab) = self.selected() else {
            return;
        };
        let (tab, revision, page, geometry) = (
            tab.id,
            tab.status.revision,
            tab.page as u32 + 1,
            tab.status.info.pages[tab.page].clone(),
        );
        self.notes_generation = self.notes_generation.wrapping_add(1);
        let key = NotesKey {
            tab,
            revision,
            page,
            offset: 0,
            generation: self.notes_generation,
        };
        let left = geometry.media_box[0].max(geometry.crop_box[0]);
        let top = geometry.media_box[3].min(geometry.crop_box[3]);
        self.notes_dialog = Some(Dialog {
            key,
            submitting: false,
            stale: false,
            error: None,
            entries: None,
            next_offset: None,
            selected: None,
            contents: String::new(),
            author: String::new(),
            rectangle: [left + 12.0, top - 36.0, left + 36.0, top - 12.0],
            initial_rectangle: [left + 12.0, top - 36.0, left + 36.0, top - 12.0],
            confirm_remove: false,
            focus: true,
        });
        if !self.send(Command::Notes(key), "Reading the notes…")
            && let Some(dialog) = self.notes_dialog.as_mut()
        {
            dialog.error = Some("Cannot request notes".into());
        }
    }
    pub(super) fn accept_notes(
        &mut self,
        key: NotesKey,
        entries: Vec<NoteEntry>,
        next_offset: Option<u32>,
    ) {
        if self.active == Some(key.tab)
            && self
                .tabs
                .iter()
                .any(|tab| tab.id == key.tab && tab.status.revision == key.revision)
            && let Some(dialog) = self
                .notes_dialog
                .as_mut()
                .filter(|dialog| dialog.key == key && !dialog.stale)
        {
            dialog.entries = Some(entries);
            dialog.next_offset = next_offset;
            dialog.error = None;
        }
    }
    /// Notes are chosen and placed on the page itself.
    pub(super) fn notes_canvas(
        &mut self,
        ui: &mut egui::Ui,
        page: usize,
        info: &pdf_core::PageInfo,
        image: egui::Rect,
    ) {
        let (Some(active), Some(map)) = (self.active, PageMap::new(info, image)) else {
            return;
        };
        let editable = self.selected().is_some_and(|tab| tab.editable());
        let Some(dialog) = self
            .notes_dialog
            .as_mut()
            .filter(|dialog| dialog.key.tab == active && dialog.key.page as usize == page + 1)
        else {
            return;
        };
        let place = |rectangle: [f32; 4]| map.rectangle(rectangle.map(f64::from));
        let colors = crate::style::palette(false);
        let response = ui.interact(
            image,
            egui::Id::new(("page-notes", active, page)),
            egui::Sense::click(),
        );
        let hit = |dialog: &Dialog, at: egui::Pos2| {
            dialog.entries.iter().flatten().position(|entry| {
                place(entry.note.rectangle).is_some_and(|area| area.expand(2.0).contains(at))
            })
        };
        let hovered = response.hover_pos().and_then(|at| hit(dialog, at));
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if editable && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if response.clicked()
            && !dialog.submitting
            && !dialog.stale
            && let Some(at) = response.interact_pointer_pos()
        {
            let written = match dialog.selected {
                Some(_) => dialog.has_changes(),
                None => !dialog.contents.is_empty(),
            };
            if let Some(index) = hit(dialog, at) {
                if !written {
                    dialog.select(Some(index));
                }
            } else if editable && !(written && dialog.selected.is_some()) {
                if dialog.selected.is_some() {
                    dialog.select(None);
                }
                if let Some([x, y]) = map.inverse(at, false) {
                    let [left, bottom, right, top] = map.bounds.map(|value| value as f32);
                    let x = (x as f32 - 12.0).min(right - 24.0).max(left);
                    let y = (y as f32 - 12.0).min(top - 24.0).max(bottom);
                    dialog.rectangle = [x, y, x + 24.0, y + 24.0];
                    dialog.focus = true;
                }
            }
        }
        let painter = ui.painter();
        let outline = egui::Stroke::new(2.0, colors.selection);
        let chosen = dialog
            .selected
            .and_then(|index| dialog.entries.as_ref()?.get(index));
        if let Some(entry) = chosen {
            if let Some(area) = place(entry.note.rectangle) {
                let outside = egui::StrokeKind::Outside;
                painter.rect_stroke(area.expand(2.0), 3.0, outline, outside);
            }
        } else if editable
            && dialog.entries.is_some()
            && let Some(area) = place(dialog.rectangle)
        {
            let paper = egui::Color32::from_rgb(255, 224, 64);
            painter.rect(area, 3.0, paper, outline, egui::StrokeKind::Outside);
        }
    }

    /// For each listed mark, the start of the words it covers.
    fn marked_words(&self) -> Vec<String> {
        let layout = self.notes_dialog.as_ref().and_then(|dialog| {
            self.selected()?
                .layout(dialog.key.page as usize - 1)?
                .as_ref()
                .ok()
        });
        let entries = self
            .notes_dialog
            .as_ref()
            .and_then(|dialog| dialog.entries.as_ref());
        let (Some(layout), Some(entries)) = (layout, entries) else {
            return vec![];
        };
        entries
            .iter()
            .map(|entry| {
                if entry.note.kind == NoteKind::Text {
                    return String::new();
                }
                layout
                    .words_in(entry.note.rectangle)
                    .chars()
                    .take(48)
                    .collect()
            })
            .collect()
    }
    fn apply_note(&mut self, remove: bool) -> bool {
        let Some(dialog) = self.notes_dialog.as_ref() else {
            return false;
        };
        if self.busy
            || !self.pending_saves.is_empty()
            || dialog.submitting
            || dialog.stale
            || !dialog.valid()
            || dialog.entries.is_none()
            || !self.tabs.iter().any(|tab| {
                Some(tab.id) == self.active
                    && tab.id == dialog.key.tab
                    && tab.status.revision == dialog.key.revision
                    && tab.editable()
            })
        {
            return false;
        }
        let selected = dialog
            .selected
            .and_then(|index| dialog.entries.as_ref()?.get(index));
        let change = if let Some(entry) = selected {
            if !entry.editable {
                return false;
            }
            if remove {
                if !dialog.confirm_remove {
                    return false;
                }
                NoteChange::Remove {
                    page: dialog.key.page,
                    annotation_index: entry.note.annotation_index,
                    expected_id: entry.note.object_id,
                }
            } else {
                if !dialog.has_changes() {
                    return false;
                }
                NoteChange::Edit {
                    page: dialog.key.page,
                    annotation_index: entry.note.annotation_index,
                    expected_id: entry.note.object_id,
                    contents: Some(dialog.contents.clone()),
                    author: Some(dialog.author.clone()),
                }
            }
        } else {
            if remove {
                return false;
            }
            NoteChange::Add {
                page: dialog.key.page,
                rectangle: dialog.rectangle,
                contents: dialog.contents.clone(),
                author: dialog.author.clone(),
            }
        };
        let key = dialog.key;
        if self.send(
            Command::Edit {
                id: key.tab,
                edit: Edit::Note { key, change },
            },
            if remove {
                "Removing the note…"
            } else {
                "Saving the note…"
            },
        ) {
            if let Some(dialog) = self.notes_dialog.as_mut() {
                dialog.submitting = true;
                dialog.error = None;
            }
            true
        } else {
            false
        }
    }
    pub(super) fn notes_dialog_ui(&mut self, context: &egui::Context) {
        if self.notes_dialog.is_none() || self.close_target.is_some() {
            return;
        }
        let editable = self.selected().is_some_and(|tab| tab.editable());
        // Words below each mark tell the marks apart.
        let marked = self.marked_words();
        let mut apply = false;
        let mut remove = false;
        let mut close = false;
        let mut offset = None;
        let Some(dialog) = self.notes_dialog.as_mut() else {
            return;
        };
        crate::style::tool_panel(context, "Notes and marks").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            let mut allowed = false;
            crate::style::body(ui, |ui| {
            if dialog.stale {
                ui.colored_label(danger, "The document changed. Copy your note, then close and reopen this panel.");
            }
            if let Some(entries) = &dialog.entries {
                let mut select = None;
                let free = !dialog.submitting && !dialog.has_changes();
                for (index, entry) in entries.iter().enumerate() {
                    let text = &entry.note.contents;
                    let mut line = text.lines().next().unwrap_or_default().chars().take(48).collect::<String>();
                    let kind = match entry.note.kind {
                        NoteKind::Text => "Note",
                        NoteKind::Highlight => "Highlight",
                        NoteKind::Underline => "Underline",
                        NoteKind::Squiggly => "Wavy line",
                        NoteKind::StrikeOut => "Strike out",
                    };
                    if line.trim().is_empty() {
                        line = marked.get(index).cloned().unwrap_or_default();
                    }
                    if line.trim().is_empty() {
                        line = "no text".into();
                    }
                    let button = egui::Button::new(format!(
                        "{kind}: {line}{}",
                        if entry.editable { "" } else { " (read only)" }
                    ))
                    .selected(dialog.selected == Some(index))
                    .min_size(egui::vec2(ui.available_width(), 0.0))
                    .truncate();
                    if ui.add_enabled(free, button).clicked() {
                        select = Some(Some(index));
                    }
                }
                if !entries.is_empty()
                    && ui
                        .add_enabled(free && dialog.selected.is_some(), egui::Button::new("New note"))
                        .clicked()
                {
                    select = Some(None);
                }
                if let Some(index) = select {
                    dialog.select(index);
                }
            } else {
                ui.weak("Reading the notes of this page…");
            }
            let selected = dialog
                .selected
                .and_then(|index| dialog.entries.as_ref()?.get(index));
            allowed = editable
                && !dialog.stale
                && !dialog.submitting
                && !self.busy
                && self.pending_saves.is_empty()
                && selected.is_none_or(|entry| entry.editable);
            if let Some(reason) = selected.and_then(|entry| entry.refusal_reason.as_ref()) {
                ui.label(reason);
            }
            ui.add_enabled_ui(allowed, |ui| {
                crate::style::field(ui, "Note", |ui| {
                    let field = ui.add(
                        egui::TextEdit::multiline(&mut dialog.contents)
                            .desired_rows(5)
                            .desired_width(f32::INFINITY).margin(crate::style::FIELD),
                    );
                    if std::mem::take(&mut dialog.focus) && ui.is_enabled() {
                        field.request_focus();
                    }
                    field
                });
                crate::style::field(ui, "Author", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.author).desired_width(f32::INFINITY).margin(crate::style::FIELD),
                    )
                });
                if dialog.selected.is_none() {
                    ui.label("Click on the page to place the note.");
                    egui::CollapsingHeader::new("Exact position")
                        .id_salt("note-position")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for value in &mut dialog.rectangle {
                                    ui.add(egui::DragValue::new(value).speed(1.0));
                                }
                            });
                            ui.small("Left, bottom, right and top in points, from the bottom left corner.");
                        });
                }
            });
            crate::style::limits(ui, "A note holds up to 64 KiB of text and an author name up to 1 KiB. Editing keeps the place and look of an existing note. A removed note can remain recoverable in the file.");
            if !dialog.valid() {
                ui.colored_label(danger, "The note is too long or its position is invalid.");
            }
            if let Some(error) = &dialog.error {
                ui.colored_label(danger, error);
            }
            });
            ui.horizontal_wrapped(|ui| {
                let label = if dialog.selected.is_some() { "Save note" } else { "Add note" };
                apply = ui
                    .add_enabled(
                        allowed
                            && dialog.entries.is_some()
                            && dialog.valid()
                            && (dialog.selected.is_none() || dialog.has_changes()),
                        crate::style::primary(label, ui.visuals().dark_mode),
                    )
                    .clicked();
                if dialog.selected.is_some() {
                    let label = if dialog.confirm_remove { "Confirm removal" } else { "Remove note…" };
                    if ui.add_enabled(allowed, egui::Button::new(label)).clicked() {
                        remove = dialog.confirm_remove;
                        dialog.confirm_remove = true;
                    }
                }
                let label = if dialog.has_changes() { "Discard draft" } else { "Close" };
                close = ui
                    .add_enabled(!dialog.submitting, egui::Button::new(label))
                    .clicked();
                if dialog.has_changes() && ui.button("Copy draft").clicked() {
                    context.copy_text(format!(
                        "Author: {}\nPosition: {:?}\n{}",
                        dialog.author, dialog.rectangle, dialog.contents
                    ));
                }
            });
            if !dialog.has_changes()
                && !dialog.submitting
                && (dialog.key.offset > 0 || dialog.next_offset.is_some())
            {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(dialog.key.offset > 0 && !self.busy, egui::Button::new("First notes"))
                        .clicked()
                    {
                        offset = Some(0);
                    }
                    if let Some(next) = dialog.next_offset
                        && ui.add_enabled(!self.busy, egui::Button::new("Next notes")).clicked()
                    {
                        offset = Some(next);
                    }
                });
            }
        });
        if let Some(offset) = offset
            && let Some(dialog) = self.notes_dialog.as_mut()
        {
            self.notes_generation = self.notes_generation.wrapping_add(1);
            dialog.key.offset = offset;
            dialog.key.generation = self.notes_generation;
            dialog.entries = None;
            dialog.selected = None;
            let key = dialog.key;
            self.send(Command::Notes(key), "Reading more notes…");
        }
        if apply {
            self.apply_note(false);
        }
        if remove {
            self.apply_note(true);
        }
        if close {
            self.notes_dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::state::{DocumentStatus, Tab};
    fn app() -> EditorApp {
        let context = egui::Context::default();
        let mut app = EditorApp::new(&eframe::CreationContext::_new_kittest(context.clone()));
        let info = pdf_core::PdfDocument::from_bytes(
            include_bytes!("../../../../tests/fixtures/pdfs/bookmarks.pdf"),
            None,
        )
        .unwrap()
        .info()
        .unwrap();
        app.tabs.push(Tab::new(
            1,
            "source.pdf".into(),
            DocumentStatus {
                info,
                revision: 0,
                dirty: false,
                can_undo: false,
                can_redo: false,
            },
        ));
        app.active = Some(1);
        app.open_notes();
        // Complete the real discovery request before injecting UI fixture entries.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.notes_dialog.as_ref().unwrap().error.is_none()
            && std::time::Instant::now() < deadline
        {
            app.poll(&context);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.notes_dialog.as_ref().unwrap().error.is_some());
        assert!(!app.busy);
        let key = app.notes_dialog.as_ref().unwrap().key;
        app.accept_notes(
            key,
            vec![NoteEntry {
                note: pdf_core::Note {
                    page: 1,
                    annotation_index: 1,
                    object_id: Some((90, 0)),
                    rectangle: [30.0, 30.0, 54.0, 54.0],
                    contents: "Old comment".into(),
                    author: "Reviewer".into(),
                    flags: 4,
                    kind: pdf_core::NoteKind::Text,
                    color: None,
                },
                editable: true,
                refusal_reason: None,
            }],
            None,
        );
        app
    }
    fn draw(
        app: &mut EditorApp,
        context: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |_| app.notes_dialog_ui(context),
        );
        output.textures_delta.clear();
        output
    }
    fn click(app: &mut EditorApp, context: &egui::Context, label: &str) {
        let _ = draw(app, context, vec![]);
        let output = draw(app, context, vec![]);
        let position = output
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
            .expect("fully visible control");
        let _ = draw(
            app,
            context,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = draw(
            app,
            context,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    #[test]
    fn actual_selection_keyboard_draft_byte_limits_and_stale_apply_preserve_draft() {
        let mut app = app();
        let context = egui::Context::default();
        click(&mut app, &context, "Note: Old comment");
        click(&mut app, &context, "Old comment");
        let _ = draw(&mut app, &context, vec![egui::Event::Text(" 中文".into())]);
        assert!(app.notes_dialog.as_ref().unwrap().contents.contains("中文"));
        let _ = draw(
            &mut app,
            &context,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = draw(
            &mut app,
            &context,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.notes_dialog.as_ref().unwrap().contents.contains('\n'));
        assert!(!app.notes_dialog.as_ref().unwrap().submitting);
        app.tabs[0].status.revision += 1;
        assert!(!app.apply_note(false));
        assert!(app.notes_dialog.as_ref().unwrap().contents.contains("中文"));
        app.notes_dialog.as_mut().unwrap().author = "😀".repeat(257);
        assert!(!app.notes_dialog.as_ref().unwrap().valid());
        assert!(!app.apply_note(false));
        assert_eq!(app.notes_dialog.as_ref().unwrap().author.len(), 1028);
    }
    #[test]
    fn removal_requires_confirmation_and_failed_actor_keeps_original_and_dialog() {
        let mut app = app();
        let context = egui::Context::default();
        click(&mut app, &context, "Note: Old comment");
        assert!(!app.apply_note(true));
        click(&mut app, &context, "Remove note…");
        assert!(!app.busy);
        assert!(app.notes_dialog.as_ref().unwrap().confirm_remove);
        click(&mut app, &context, "Confirm removal");
        assert!(
            app.notes_dialog.as_ref().unwrap().submitting,
            "confirmation did not submit: message={:?}, busy={}, stale={}, selected={:?}, confirm={}, valid={}",
            app.message,
            app.busy,
            app.notes_dialog.as_ref().unwrap().stale,
            app.notes_dialog.as_ref().unwrap().selected,
            app.notes_dialog.as_ref().unwrap().confirm_remove,
            app.notes_dialog.as_ref().unwrap().valid(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.notes_dialog.as_ref().unwrap().submitting && std::time::Instant::now() < deadline
        {
            app.poll(&context);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!app.notes_dialog.as_ref().unwrap().submitting);
        assert!(app.notes_dialog.as_ref().unwrap().error.is_some());
        assert_eq!(app.tabs.len(), 1);
        assert!(!app.tabs[0].status.dirty);
        assert_eq!(app.notes_dialog.as_ref().unwrap().contents, "Old comment");
    }
    #[test]
    fn readonly_eligibility_and_pending_saves_never_apply() {
        let mut app = app();
        app.notes_dialog.as_mut().unwrap().select(Some(0));
        app.notes_dialog.as_mut().unwrap().entries.as_mut().unwrap()[0].editable = false;
        app.notes_dialog.as_mut().unwrap().contents = "Changed".into();
        assert!(!app.apply_note(false));
        app.notes_dialog.as_mut().unwrap().entries.as_mut().unwrap()[0].editable = true;
        app.tabs[0].status.info.signature_fields = 1;
        assert!(!app.apply_note(false));
        assert_eq!(app.notes_dialog.as_ref().unwrap().contents, "Changed");
        app.tabs[0].status.info.signature_fields = 0;
        app.pending_saves.insert(
            1,
            super::super::recovery::PendingSave::new(
                "pending.pdf".into(),
                "Resolve recorded save".into(),
            ),
        );
        assert!(!app.apply_note(false));
        assert_eq!(app.notes_dialog.as_ref().unwrap().contents, "Changed");
    }
    #[test]
    fn clean_tab_note_draft_requires_explicit_close_choice_and_remains_on_return() {
        let mut app = app();
        app.notes_dialog.as_mut().unwrap().contents = "Unapplied draft".into();
        assert!(!app.tabs[0].status.dirty);
        assert!(app.needs_exit_guard());
        app.request_close(1);
        assert_eq!(app.close_target, Some(super::super::CloseTarget::Tab(1)));
        assert!(!app.busy);
        app.close_target = None;
        assert_eq!(
            app.notes_dialog.as_ref().unwrap().contents,
            "Unapplied draft"
        );
        assert_eq!(app.tabs.len(), 1);
    }
}
