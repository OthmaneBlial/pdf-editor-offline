//! A copy that needs a password, and a copy without one.

use super::EditorApp;
use crate::worker::Command;
use eframe::egui;
use pdf_core::Protection;
use std::path::PathBuf;

pub(super) struct Dialog {
    pub tab: u64,
    revision: u64,
    open: [String; 2],
    limited: bool,
    owner: String,
    printing: bool,
    copying: bool,
    changes: bool,
    show: bool,
    focus: bool,
    pub waiting: bool,
    done: Option<String>,
    pub error: Option<String>,
}

const LIMITATION: &str = "The copy uses AES-256, which every current PDF reader opens. Nobody can recover a lost password. Limits on printing, copying and changes are requests: some programs ignore them. The original file stays without a password.";

impl Dialog {
    fn protection(&self) -> Protection {
        Protection {
            open_password: self.open[0].clone(),
            owner_password: if self.limited {
                self.owner.clone()
            } else {
                String::new()
            },
            allow_printing: !self.limited || self.printing,
            allow_copying: !self.limited || self.copying,
            allow_changes: !self.limited || self.changes,
        }
    }

    /// What still has to change before the copy can be made.
    fn problem(&self) -> Option<&'static str> {
        if self.open[0].is_empty() && self.owner.is_empty() {
            return Some("");
        }
        if !self.show && self.open[0] != self.open[1] {
            return Some(if self.open[1].is_empty() {
                ""
            } else {
                "The two passwords are different."
            });
        }
        if self.limited && self.owner.is_empty() {
            return Some("");
        }
        if self.limited && self.owner == self.open[0] {
            return Some("The password for changes must be different from the first one.");
        }
        self.protection()
            .validate()
            .is_err()
            .then_some("A password can hold 127 bytes at most.")
    }
}

fn secret(ui: &mut egui::Ui, label: &str, id: &str, value: &mut String, show: bool) {
    crate::style::field(ui, label, |ui| {
        let mut output = egui::TextEdit::singleline(value)
            .id(egui::Id::new(id))
            .password(!show)
            .desired_width(f32::INFINITY)
            .margin(crate::style::FIELD)
            .char_limit(128)
            .show(ui);
        // A password must not stay in the undo history of the field.
        output.state.clear_undoer();
        output.state.store(ui.ctx(), output.response.id);
        output.response.response
    });
}

impl EditorApp {
    pub(super) fn open_protection(&mut self) {
        if self.busy {
            return;
        }
        let Some(tab) = self.selected().filter(|tab| tab.editable()) else {
            return;
        };
        self.protect_dialog = Some(Dialog {
            tab: tab.id,
            revision: tab.status.revision,
            open: Default::default(),
            limited: false,
            owner: String::new(),
            printing: true,
            copying: true,
            changes: false,
            show: false,
            focus: true,
            waiting: false,
            done: None,
            error: None,
        });
    }

    fn start_protection(&mut self, path: PathBuf) {
        let Some(dialog) = self
            .protect_dialog
            .as_ref()
            .filter(|dialog| dialog.problem().is_none())
        else {
            return;
        };
        let command = Command::Protect {
            id: dialog.tab,
            revision: dialog.revision,
            protection: dialog.protection(),
            path,
        };
        let sent = self.send(command, "Making the protected copy…");
        if let Some(dialog) = &mut self.protect_dialog {
            dialog.waiting = sent;
            dialog.error = None;
        }
    }

    pub(super) fn accept_protected(&mut self, id: u64, path: &std::path::Path) {
        self.message = format!("Protected copy saved as {}", path.display());
        if let Some(dialog) = self
            .protect_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.waiting)
        {
            dialog.waiting = false;
            dialog.open = Default::default();
            dialog.owner.clear();
            dialog.done = Some(format!("Saved as {}", path.display()));
        }
    }

    pub(super) fn protection_refused(&mut self, id: u64, message: &str) -> bool {
        let Some(dialog) = self
            .protect_dialog
            .as_mut()
            .filter(|dialog| dialog.tab == id && dialog.waiting)
        else {
            return false;
        };
        dialog.waiting = false;
        dialog.error = Some(message.to_owned());
        self.message = "The protected copy was not made.".into();
        true
    }

    /// Open an ordinary copy of a protected document in a new tab.
    pub(super) fn remove_password(&mut self) {
        if self.busy || self.tabs.len() >= crate::worker::MAX_TABS || self.next_id == u64::MAX {
            return;
        }
        let Some(id) = self
            .selected()
            .filter(|tab| tab.status.info.encrypted)
            .map(|tab| tab.id)
        else {
            return;
        };
        let new_id = self.next_id;
        if self.send(
            Command::Unprotect { id, new_id },
            "Making a copy without the password…",
        ) {
            self.next_id += 1;
        }
    }

    pub(super) fn protection_dialog_ui(&mut self, context: &egui::Context) {
        let current = self.protect_dialog.as_ref().is_some_and(|dialog| {
            self.selected()
                .is_some_and(|tab| tab.id == dialog.tab && tab.status.revision == dialog.revision)
        });
        let busy = self.busy;
        let Some(dialog) = &mut self.protect_dialog else {
            return;
        };
        let (mut start, mut close) = (false, false);
        crate::style::tool_panel(context, "Protect with a password").show(context, |ui| {
            let danger = ui.visuals().error_fg_color;
            crate::style::body(ui, |ui| {
                if let Some(done) = &dialog.done {
                    ui.add(egui::Label::new(done).wrap());
                    ui.label("Keep the password in a safe place.");
                } else {
                    ui.label("Saves a copy that opens only with this password.");
                    ui.add_space(8.0);
                    ui.add_enabled_ui(current && !dialog.waiting, |ui| {
                        let show = dialog.show;
                        secret(ui, "Password", "protect-open", &mut dialog.open[0], show);
                        if std::mem::take(&mut dialog.focus) {
                            ui.memory_mut(|memory| {
                                memory.request_focus(egui::Id::new("protect-open"));
                            });
                        }
                        if !show {
                            secret(
                                ui,
                                "Password again",
                                "protect-again",
                                &mut dialog.open[1],
                                false,
                            );
                        }
                        ui.checkbox(&mut dialog.show, "Show the password");
                        ui.add_space(12.0);
                        ui.checkbox(&mut dialog.limited, "Limit what readers may do");
                        if dialog.limited {
                            ui.checkbox(&mut dialog.printing, "They may print");
                            ui.checkbox(&mut dialog.copying, "They may copy text");
                            ui.checkbox(&mut dialog.changes, "They may make changes");
                            ui.add_space(8.0);
                            secret(
                                ui,
                                "Password that lifts the limits",
                                "protect-owner",
                                &mut dialog.owner,
                                show,
                            );
                        }
                    });
                    if let Some(problem) = dialog.problem().filter(|problem| !problem.is_empty()) {
                        ui.colored_label(danger, problem);
                    }
                    if !current {
                        ui.colored_label(
                            danger,
                            "The document changed. Close this panel and start again.",
                        );
                    }
                    if let Some(error) = &dialog.error {
                        ui.colored_label(danger, error);
                    }
                }
                crate::style::limits(ui, LIMITATION);
            });
            ui.horizontal(|ui| {
                if dialog.done.is_none() {
                    start = ui
                        .add_enabled(
                            current && !busy && !dialog.waiting && dialog.problem().is_none(),
                            crate::style::primary("Save protected copy…", ui.visuals().dark_mode),
                        )
                        .clicked();
                }
                close = ui
                    .add_enabled(!dialog.waiting, egui::Button::new("Close"))
                    .clicked();
            });
        });
        if close {
            self.protect_dialog = None;
        }
        if start && let Some(tab) = self.selected() {
            let stem = tab.path.file_stem().map_or_else(
                || "document".into(),
                |name| name.to_string_lossy().into_owned(),
            );
            let mut picker = rfd::FileDialog::new()
                .add_filter("PDF document", &["pdf"])
                .set_file_name(format!("{stem}-protected.pdf"));
            if let Some(parent) = tab.path.parent().filter(|parent| parent.is_dir()) {
                picker = picker.set_directory(parent);
            }
            if let Some(path) = picker.save_file() {
                self.start_protection(path);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::robot::Robot;
    use super::*;
    use eframe::egui::Event;

    #[test]
    fn a_protected_copy_is_saved_opened_and_unlocked_again() {
        let place = tempfile::tempdir().unwrap();
        let path = place.path().join("locked.pdf");
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.open_protection();
        robot.step(vec![]);
        robot.step(vec![]);
        for (field, text) in [("protect-open", "secret"), ("protect-again", "secreT")] {
            robot
                .context
                .memory_mut(|memory| memory.request_focus(egui::Id::new(field)));
            robot.step(vec![]);
            robot.step(vec![Event::Text(text.into())]);
        }
        robot.step(vec![]);
        assert!(robot.shows("The two passwords are different."));
        assert!(!robot.shows("secret"), "the password is hidden");
        robot.app.start_protection(path.clone());
        assert!(!robot.app.busy, "different passwords never start the work");
        robot.click_label("Show the password");
        assert!(robot.shows("secret"));
        robot.app.start_protection(path.clone());
        robot.wait("the copy", |app| !app.busy);
        assert!(robot.shows("Keep the password in a safe place."));
        robot.click_label("Close");

        robot.app.begin_open(path);
        robot.wait("the question", |app| app.password_dialog.is_some());
        robot.step(vec![]);
        robot.step(vec![Event::Text("secret".into())]);
        robot.click_label("Open to read");
        robot.wait("the locked document", |app| app.tabs.len() == 2);
        assert!(!robot.app.selected().unwrap().editable());
        robot.app.remove_password();
        robot.wait("the ordinary copy", |app| app.tabs.len() == 3);
        let tab = robot.app.selected().unwrap();
        assert!(tab.editable() && tab.status.dirty && tab.status.info.page_count == 3);
    }

    #[test]
    fn limits_need_their_own_password() {
        let mut robot = Robot::open("../../tests/fixtures/pdfs/bookmarks.pdf");
        robot.app.open_protection();
        let dialog = robot.app.protect_dialog.as_mut().unwrap();
        assert!(dialog.problem().is_some());
        dialog.open = ["one".into(), "one".into()];
        assert!(dialog.problem().is_none());
        dialog.limited = true;
        assert!(dialog.problem().is_some());
        dialog.owner = "one".into();
        assert!(dialog.problem().is_some());
        dialog.owner = "two".into();
        assert!(dialog.problem().is_none());
        dialog.open = ["x".repeat(128), "x".repeat(128)];
        assert!(dialog.problem().is_some());
    }
}
