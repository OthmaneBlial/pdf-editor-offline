use super::EditorApp;
use crate::worker::{Command, RecoveredDocument, RecoverySession};
use eframe::egui;

#[derive(Default)]
pub(super) struct State {
    pub open: bool,
    offered: bool,
    pub sessions: Vec<RecoverySession>,
    pub pending: Option<Pending>,
    confirm_discard: Option<String>,
    pub error: Option<String>,
}

pub(super) struct PendingSave {
    pub path: std::path::PathBuf,
    pub message: String,
    pub submitting: bool,
    confirm_cancel: bool,
}
impl PendingSave {
    pub fn new(path: std::path::PathBuf, message: String) -> Self {
        Self {
            path,
            message,
            submitting: false,
            confirm_cancel: false,
        }
    }
}

pub(super) enum Pending {
    List,
    Restore,
    Discard,
}

fn restore_blocker(session: &RecoverySession, tabs: usize, busy: bool) -> Option<&'static str> {
    if busy {
        Some("Wait for the current operation to finish.")
    } else if session.busy {
        Some("This session is still in use by another app window.")
    } else if session.error.is_some() && session.documents == 0 {
        Some("These copies are damaged and cannot be restored.")
    } else if session.documents == 0 {
        Some("This session is empty.")
    } else if session.documents > crate::worker::MAX_TABS.saturating_sub(tabs) {
        Some("Close some documents first: at most 16 can be open.")
    } else {
        None
    }
}

/// The documents of a session by name.
fn title(session: &RecoverySession) -> String {
    let names: Vec<_> = session
        .paths
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy())
        .collect();
    let more = |shown: usize| session.documents.saturating_sub(shown);
    match names.as_slice() {
        [] if session.documents == 1 => "Untitled document".into(),
        [] if session.documents > 0 => format!("{} untitled documents", session.documents),
        [] => "Copies of closed documents".into(),
        [name] if more(1) == 0 => (*name).to_string(),
        [name] => format!("{name} and {} more", more(1)),
        [first, second] if more(2) == 0 => format!("{first} and {second}"),
        [first, second, ..] => format!("{first}, {second} and {} more", more(2)),
    }
}

fn age(past: std::time::SystemTime, now: std::time::SystemTime) -> String {
    let minutes = now.duration_since(past).unwrap_or_default().as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

fn size(bytes: usize) -> String {
    match bytes.div_ceil(1024) {
        kilobytes @ 0..1024 => format!("{kilobytes} KB"),
        kilobytes => format!("{:.1} MB", kilobytes as f64 / 1024.0),
    }
}

/// Tell screen readers which document a repeated button belongs to.
fn named(button: &egui::Response, enabled: bool, name: String) {
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &name));
}

impl EditorApp {
    pub(super) fn open_recovery(&mut self) {
        if self.text_tool.is_some() {
            self.message = "Finish the text edit first.".into();
            return;
        }
        self.recovery.open = true;
        self.recovery.confirm_discard = None;
        self.refresh_recovery();
    }

    fn refresh_recovery(&mut self) {
        if self.send(Command::RecoveryList, "Looking for unsaved work…") {
            self.recovery.pending = Some(Pending::List);
            self.recovery.error = None;
        }
    }

    pub(super) fn accept_recovery_list(&mut self, sessions: Vec<RecoverySession>) {
        if matches!(
            self.recovery.pending,
            Some(Pending::List | Pending::Discard)
        ) {
            self.message = if matches!(self.recovery.pending, Some(Pending::Discard)) {
                "Recovery copies discarded. Original PDFs and saved files preserved."
            } else {
                "Recovery sessions checked. No documents opened."
            }
            .into();
            self.recovery.pending = None;
        }
        if !self.recovery.offered {
            self.recovery.offered = true;
            self.recovery.open |= sessions
                .iter()
                .any(|s| !s.busy && s.documents > 0 && s.unsaved);
        }
        self.recovery.sessions = sessions;
        self.recovery.confirm_discard = None;
    }

    fn restore_session(&mut self, id: &str) {
        if self.recovery.pending.is_some()
            || !self
                .recovery
                .sessions
                .iter()
                .any(|s| s.id == id && restore_blocker(s, self.tabs.len(), self.busy).is_none())
        {
            return;
        }
        if self.send(
            Command::RestoreSession { session: id.into() },
            "Restoring your work…",
        ) {
            self.recovery.pending = Some(Pending::Restore);
            self.recovery.error = None;
        }
    }

    fn discard_session(&mut self, id: &str) {
        if self.busy
            || self.recovery.pending.is_some()
            || self.recovery.confirm_discard.as_deref() != Some(id)
            || !self.recovery.sessions.iter().any(|s| s.id == id && !s.busy)
        {
            return;
        }
        if self.send(
            Command::DiscardSession { session: id.into() },
            "Deleting the copies…",
        ) {
            self.recovery.pending = Some(Pending::Discard);
            self.recovery.error = None;
        }
    }

    pub(super) fn accept_recovered(
        &mut self,
        documents: Vec<RecoveredDocument>,
        context: &egui::Context,
    ) {
        if !matches!(self.recovery.pending, Some(Pending::Restore)) {
            self.message =
                "The session could not be recovered. Your open documents are unchanged.".into();
            return;
        }
        self.recovery.pending = None;
        let mut ids: std::collections::HashSet<u64> = self.tabs.iter().map(|t| t.id).collect();
        let valid = !documents.is_empty()
            && self.tabs.len().saturating_add(documents.len()) <= crate::worker::MAX_TABS
            && documents
                .iter()
                .all(|d| d.id != 0 && d.id != u64::MAX && ids.insert(d.id));
        if !valid {
            self.recovery.error = Some(
                "Recovery result could not be added safely. Existing tabs have been retained."
                    .into(),
            );
            return;
        }
        for document in documents {
            if let Some(path) = document.pending_save {
                self.pending_saves.insert(document.id, PendingSave::new(path, "A save attempt was interrupted. Verify the recorded destination or cancel the attempt.".into()));
            }
            self.next_id = self.next_id.max(document.id + 1);
            let mut tab = crate::state::Tab::new(document.id, document.path, document.status);
            tab.set_device_ratio(context.pixels_per_point());
            if self.active.is_none() {
                self.active = Some(tab.id);
            }
            self.tabs.push(tab);
        }
        self.recovery.open = false;
        self.message = "Your unsaved work is back. Save it to keep it.".into();
    }

    pub(super) fn recovery_dialog(&mut self, context: &egui::Context) {
        if !self.recovery.open
            || self.close_target.is_some()
            || self.metadata_dialog.is_some()
            || self.forms_dialog.is_some()
            || self.text_tool.is_some()
            || self.organizer_dialog.is_some()
        {
            return;
        }
        let mut restore = None;
        let mut confirm = None;
        let mut discard = None;
        let mut cancel = false;
        let mut close = false;
        let mut refresh = false;
        let pending = self.recovery.pending.is_some();
        let dismissed = crate::style::modal(context, "Recover unsaved work", 540.0, |ui| {
            let danger = ui.visuals().error_fg_color;
            let dark = ui.visuals().dark_mode;
            if let Some(error) = &self.recovery.error {
                ui.colored_label(danger, error);
            }
            if self.recovery.sessions.is_empty() {
                ui.label(if pending {
                    "Looking for unsaved work…"
                } else {
                    "There is no unsaved work to recover."
                });
            } else {
                ui.weak(
                    "The app kept these copies on this computer when it closed without saving.",
                );
            }
            for session in &self.recovery.sessions {
                ui.push_id(&session.id, |ui| {
                    ui.separator();
                    let title = title(session);
                    let files: Vec<_> = session
                        .paths
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    let heading =
                        ui.label(egui::RichText::new(&title).text_style(egui::TextStyle::Button));
                    if !files.is_empty() {
                        heading.on_hover_text(files.join("\n"));
                    }
                    let now = std::time::SystemTime::now();
                    ui.weak(match session.modified {
                        Some(modified) => {
                            format!(
                                "Last change {}, {}",
                                age(modified, now),
                                size(session.bytes)
                            )
                        }
                        None => size(session.bytes),
                    });
                    if let Some(error) = &session.error {
                        ui.colored_label(danger, error);
                    }
                    let reason = restore_blocker(session, self.tabs.len(), self.busy);
                    if let Some(reason) = reason {
                        ui.label(reason);
                    }
                    let free = !self.busy && !pending && !session.busy;
                    if self.recovery.confirm_discard.as_deref() == Some(&session.id) {
                        ui.label("Delete these copies? Your PDF files are not touched.");
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(free, egui::Button::new("Delete copies"))
                                .clicked()
                            {
                                discard = Some(session.id.clone());
                            }
                            if ui
                                .add_enabled(!pending, egui::Button::new("Keep copies"))
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let restorable = reason.is_none() && !pending;
                            let button =
                                ui.add_enabled(restorable, crate::style::primary("Restore", dark));
                            named(&button, restorable, format!("Restore {title}"));
                            if button.clicked() {
                                restore = Some(session.id.clone());
                            }
                            let button = ui.add_enabled(free, egui::Button::new("Delete…"));
                            named(&button, free, format!("Delete the copies of {title}"));
                            if button.clicked() {
                                confirm = Some(session.id.clone());
                            }
                        });
                    }
                });
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                close = ui
                    .add_enabled(!pending, egui::Button::new("Close"))
                    .clicked();
                refresh = ui
                    .add_enabled(!self.busy && !pending, egui::Button::new("Check again"))
                    .clicked();
            });
        });
        if !pending {
            self.recovery.open = !close && !dismissed;
            if !self.recovery.open {
                self.recovery.confirm_discard = None;
            }
        }
        if refresh {
            self.refresh_recovery();
        }
        if cancel {
            self.recovery.confirm_discard = None;
        }
        if let Some(id) = confirm {
            self.recovery.confirm_discard = Some(id);
        }
        if let Some(id) = restore {
            self.restore_session(&id);
        }
        if let Some(id) = discard {
            self.discard_session(&id);
        }
    }

    pub(super) fn pending_save_dialog(&mut self, context: &egui::Context) {
        if self.close_target.is_some() {
            return;
        }
        let Some((&id, pending)) = self.pending_saves.first_key_value() else {
            return;
        };
        let path = pending.path.display().to_string();
        let message = pending.message.clone();
        let submitting = pending.submitting;
        let confirm = pending.confirm_cancel;
        let mut retry = false;
        let mut ask_cancel = false;
        let mut cancel = false;
        let mut keep = false;
        crate::style::modal(context, "This save did not finish", 520.0, |ui| {
            ui.label(&message);
            ui.weak(&path);
            ui.label(if confirm {
                "Give up on this save? Files already written stay where they are, and the document keeps its unsaved changes."
            } else {
                "Try again checks the same file and completes the save. If another file has taken its place, that file is left alone."
            });
            ui.add_space(14.0);
            let free = !self.busy && !submitting;
            ui.horizontal_wrapped(|ui| {
                if confirm {
                    cancel = ui
                        .add_enabled(free, egui::Button::new("Give up this save"))
                        .clicked();
                    keep = ui
                        .add_enabled(!submitting, egui::Button::new("Go back"))
                        .clicked();
                } else {
                    retry = ui
                        .add_enabled(
                            free,
                            crate::style::primary("Try again", ui.visuals().dark_mode),
                        )
                        .clicked();
                    ask_cancel = ui
                        .add_enabled(free, egui::Button::new("Give up…"))
                        .clicked();
                }
            });
            if submitting {
                ui.label("Checking the file…");
            }
        });
        if let Some(pending) = self.pending_saves.get_mut(&id) {
            if ask_cancel {
                pending.confirm_cancel = true;
            }
            if keep {
                pending.confirm_cancel = false;
            }
        }
        let command = if retry {
            Some(Command::ResolveSave { id })
        } else if cancel {
            Some(Command::CancelSave { id })
        } else {
            None
        };
        if let Some(command) = command
            && self.send(command, "Checking the save…")
            && let Some(pending) = self.pending_saves.get_mut(&id)
        {
            pending.submitting = true;
        }
    }

    pub(super) fn discard_edits_and_quit(&mut self, context: &egui::Context) {
        if self.busy || !self.pending_saves.is_empty() {
            return;
        }
        self.metadata_dialog = None;
        self.redaction_dialog = None;
        self.notes_dialog = None;
        self.forms_dialog = None;
        self.numbering_dialog = None;
        self.overlay_dialog = None;
        self.vector_dialog = None;
        self.image_dialog = None;
        self.text_tool = None;
        self.organizer_dialog = None;
        self.discard_quit = true;
        self.continue_discard_quit(context);
    }

    pub(super) fn continue_discard_quit(&mut self, context: &egui::Context) {
        if !self.discard_quit || self.busy {
            return;
        }
        if let Some(id) = self.tabs.iter().find(|t| t.status.dirty).map(|t| t.id) {
            if !self.send(Command::Close(id), "Closing the documents…") {
                self.discard_quit = false;
            }
        } else {
            self.close_target = None;
            self.allow_exit = true;
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DocumentStatus, Tab};

    fn app() -> EditorApp {
        EditorApp::new(&eframe::CreationContext::_new_kittest(
            egui::Context::default(),
        ))
    }
    fn session(busy: bool) -> RecoverySession {
        RecoverySession {
            id: "opaque-session".into(),
            documents: 2,
            unsaved: true,
            bytes: 4096,
            busy,
            error: None,
            paths: vec!["/work/budget.pdf".into(), "/work/letter.pdf".into()],
            modified: None,
        }
    }
    #[test]
    fn sessions_are_shown_by_file_name_and_age() {
        let mut session = session(false);
        assert_eq!(title(&session), "budget.pdf and letter.pdf");
        session.documents = 5;
        assert_eq!(title(&session), "budget.pdf, letter.pdf and 3 more");
        session.paths.pop();
        assert_eq!(title(&session), "budget.pdf and 4 more");
        session.documents = 1;
        assert_eq!(title(&session), "budget.pdf");
        session.paths.clear();
        assert_eq!(title(&session), "Untitled document");
        session.documents = 3;
        assert_eq!(title(&session), "3 untitled documents");
        session.documents = 0;
        assert_eq!(title(&session), "Copies of closed documents");

        let now = std::time::SystemTime::now();
        let before = |seconds| age(now - std::time::Duration::from_secs(seconds), now);
        assert_eq!(before(20), "just now");
        assert_eq!(before(60), "1 minute ago");
        assert_eq!(before(59 * 60 + 59), "59 minutes ago");
        assert_eq!(before(7200), "2 hours ago");
        assert_eq!(before(26 * 3600), "1 day ago");
        assert_eq!(before(9 * 86400), "9 days ago");
        let later = now + std::time::Duration::from_secs(500);
        assert_eq!(age(later, now), "just now", "the clock was changed");

        assert_eq!(size(0), "0 KB");
        assert_eq!(size(1025), "2 KB");
        assert_eq!(size(3 << 20), "3.0 MB");
    }
    fn status() -> DocumentStatus {
        DocumentStatus {
            info: pdf_core::DocumentInfo {
                version: "1.7".into(),
                page_count: 1,
                object_count: 5,
                encrypted: false,
                signature_fields: 0,
                repaired: false,
                pages: vec![],
            },
            revision: 8,
            dirty: true,
            can_undo: true,
            can_redo: true,
        }
    }
    #[test]
    fn startup_offers_only_inactive_recoverable_summary_and_never_opens_documents() {
        let mut app = app();
        app.busy = true;
        app.accept_recovery_list(vec![session(false)]);
        assert!(app.recovery.open);
        assert!(app.tabs.is_empty());
        assert!(app.busy);
        app.recovery.open = false;
        app.accept_recovery_list(vec![session(false)]);
        assert!(
            !app.recovery.open,
            "refresh does not reopen a dismissed startup offer"
        );
        let mut app = self::app();
        app.accept_recovery_list(vec![session(true)]);
        assert!(!app.recovery.open);
        let mut app = self::app();
        app.accept_recovery_list(vec![RecoverySession {
            unsaved: false,
            ..session(false)
        }]);
        assert!(!app.recovery.open, "nothing would be lost");
    }
    #[test]
    fn restore_guards_active_errors_busy_and_capacity_but_allows_existing_tabs() {
        assert!(restore_blocker(&session(false), 1, false).is_none());
        assert!(restore_blocker(&session(true), 0, false).is_some());
        assert!(restore_blocker(&session(false), 0, true).is_some());
        assert!(restore_blocker(&session(false), 15, false).is_some());
        let mut broken = session(false);
        broken.error = Some("Unreadable recovery manifest".into());
        assert!(
            restore_blocker(&broken, 0, false).is_none(),
            "a warning keeps the documents available"
        );
        broken.documents = 0;
        assert!(restore_blocker(&broken, 0, false).is_some());
    }
    #[test]
    fn restored_ids_history_flags_and_existing_dirty_work_are_preserved_atomically() {
        let mut app = app();
        app.tabs.push(Tab::new(4, "original.pdf".into(), status()));
        app.active = Some(4);
        app.next_id = 50;
        app.recovery.pending = Some(Pending::Restore);
        app.accept_recovered(
            vec![RecoveredDocument {
                id: 7,
                path: "recovered.pdf".into(),
                status: status(),
                pending_save: None,
            }],
            &egui::Context::default(),
        );
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active, Some(4));
        assert_eq!(app.next_id, 50);
        assert_eq!(app.tabs[0].status.revision, 8);
        assert!(app.tabs[0].status.dirty);
        assert!(
            app.tabs[1].status.can_undo && app.tabs[1].status.can_redo && app.tabs[1].status.dirty
        );
        app.recovery.pending = Some(Pending::Restore);
        app.accept_recovered(
            vec![RecoveredDocument {
                id: 4,
                path: "wrong.pdf".into(),
                status: status(),
                pending_save: None,
            }],
            &egui::Context::default(),
        );
        assert_eq!(app.tabs.len(), 2);
        assert!(app.recovery.error.is_some());
        app.recovery.pending = Some(Pending::Restore);
        app.accept_recovered(
            vec![RecoveredDocument {
                id: 90,
                path: "new.pdf".into(),
                status: status(),
                pending_save: None,
            }],
            &egui::Context::default(),
        );
        assert_eq!(app.next_id, 91);
        app.accept_recovered(
            vec![RecoveredDocument {
                id: 92,
                path: "stale.pdf".into(),
                status: status(),
                pending_save: None,
            }],
            &egui::Context::default(),
        );
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.next_id, 91);
    }
    fn draw(
        app: &mut EditorApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 420.0),
                )),
                events,
                ..Default::default()
            },
            |_| {
                if app.pending_saves.is_empty() {
                    app.recovery_dialog(ctx);
                } else {
                    app.pending_save_dialog(ctx);
                }
            },
        );
        output.textures_delta.clear();
        output
    }
    fn click_label(app: &mut EditorApp, ctx: &egui::Context, label: &str) {
        let _ = draw(app, ctx, vec![]);
        let output = draw(app, ctx, vec![]);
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
            .expect("visible button text");
        let _ = draw(
            app,
            ctx,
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
            ctx,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    #[test]
    fn real_egui_discard_needs_confirmation_and_cancel_preserves_session() {
        let mut app = app();
        app.recovery.open = true;
        app.recovery.sessions = vec![session(false)];
        let context = egui::Context::default();
        click_label(&mut app, &context, "Delete…");
        assert_eq!(
            app.recovery.confirm_discard.as_deref(),
            Some("opaque-session")
        );
        assert!(
            app.recovery.pending.is_none(),
            "first step sends no deletion command"
        );
        click_label(&mut app, &context, "Keep copies");
        assert!(app.recovery.confirm_discard.is_none());
        assert_eq!(app.recovery.sessions.len(), 1);
    }
    #[test]
    fn real_egui_active_session_restore_is_disabled_and_footer_reachable() {
        let mut app = app();
        app.recovery.open = true;
        app.recovery.sessions = vec![session(true)];
        let context = egui::Context::default();
        click_label(&mut app, &context, "Restore");
        assert!(app.recovery.pending.is_none());
        assert!(app.tabs.is_empty());
        click_label(&mut app, &context, "Close");
        assert!(!app.recovery.open);
    }
    #[test]
    fn global_recovery_error_preserves_dirty_tabs_and_cancels_pending_exit() {
        let mut app = app();
        let tab = Tab::new(4, "original.pdf".into(), status());
        app.tabs.push(tab);
        app.active = Some(4);
        app.recovery.pending = Some(Pending::Restore);
        app.discard_quit = true;
        let (sender, events) = std::sync::mpsc::channel();
        app.worker.events = events;
        sender
            .send(crate::worker::Event::Error {
                id: 0,
                task: None,
                message: "Recovery session changed; refresh and retry.".into(),
            })
            .expect("event");
        app.poll(&egui::Context::default());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active, Some(4));
        assert!(app.tabs[0].status.dirty && app.tabs[0].error.is_none());
        assert!(app.recovery.error.is_some());
        assert!(app.recovery.pending.is_none());
        assert!(!app.discard_quit && !app.allow_exit);
        assert!(app.message.contains("Recovery session changed"));
    }
    #[test]
    fn explicit_discard_quit_waits_for_close_and_failure_retains_the_dirty_document() {
        let mut app = app();
        let tab = Tab::new(4, "original.pdf".into(), status());
        app.tabs.push(tab);
        app.active = Some(4);
        app.close_target = Some(super::super::CloseTarget::Exit);
        let (sender, events) = std::sync::mpsc::channel();
        app.worker.events = events;
        let context = egui::Context::default();
        app.discard_edits_and_quit(&context);
        assert!(app.busy && app.discard_quit && !app.allow_exit);
        assert_eq!(
            app.tabs.len(),
            1,
            "close request alone must not remove a tab"
        );
        sender
            .send(crate::worker::Event::Error {
                id: 4,
                task: None,
                message: "Recovery commit failed.".into(),
            })
            .expect("event");
        app.poll(&context);
        assert!(!app.discard_quit && !app.allow_exit);
        assert_eq!(app.tabs.len(), 1);
        assert!(app.tabs[0].status.dirty);
    }
    #[test]
    fn real_egui_pending_save_cancel_is_explicit_and_failed_retry_keeps_work() {
        let mut app = app();
        let tab = Tab::new(4, "original.pdf".into(), status());
        app.tabs.push(tab);
        app.active = Some(4);
        app.pending_saves.insert(
            4,
            PendingSave::new(
                "destination.pdf".into(),
                "Save completion is uncertain.".into(),
            ),
        );
        let context = egui::Context::default();
        click_label(&mut app, &context, "Give up…");
        assert!(app.pending_saves[&4].confirm_cancel);
        assert!(!app.pending_saves[&4].submitting && !app.busy);
        click_label(&mut app, &context, "Go back");
        assert!(!app.pending_saves[&4].confirm_cancel);
        let (sender, events) = std::sync::mpsc::channel();
        app.worker.events = events;
        click_label(&mut app, &context, "Try again");
        assert!(app.pending_saves[&4].submitting && app.busy);
        sender
            .send(crate::worker::Event::Error {
                id: 4,
                task: None,
                message: "Destination differs; preserved.".into(),
            })
            .expect("event");
        app.poll(&context);
        assert!(!app.pending_saves[&4].submitting);
        assert_eq!(app.tabs.len(), 1);
        assert!(app.tabs[0].status.dirty);
        assert!(app.needs_exit_guard());
        app.pending_saves.get_mut(&4).expect("attempt").submitting = true;
        sender
            .send(crate::worker::Event::Updated {
                id: 4,
                status: status(),
                selected_page: None,
            })
            .expect("cancel acknowledgement");
        app.poll(&context);
        assert!(app.pending_saves.is_empty());
        assert!(app.tabs[0].status.dirty);
    }
}
