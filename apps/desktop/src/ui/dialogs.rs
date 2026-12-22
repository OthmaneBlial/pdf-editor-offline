use super::{CloseTarget, EditorApp};
use crate::worker::Command;
use eframe::egui;

impl EditorApp {
    pub(super) fn close_dialog(&mut self, context: &egui::Context) {
        let Some(target) = self.close_target else {
            return;
        };
        let drafts = self.has_any_draft();
        let dark = context.global_style().visuals.dark_mode;
        let name = |id: u64| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .map_or_else(|| "this document".into(), |tab| tab.title())
        };
        let mut answer = None;
        let title = match target {
            CloseTarget::Tab(id) if self.has_tab_draft(id) => {
                format!("Leave the open tool in {}?", name(id))
            }
            CloseTarget::Tab(id) => format!("Save changes to {}?", name(id)),
            CloseTarget::Exit => "Quit PDF Editor Offline?".into(),
        };
        let dismissed = crate::style::modal(context, &title, 480.0, |ui| {
            if self.busy {
                ui.label("Waiting for the current operation to finish…");
                return;
            }
            let mut buttons = Vec::new();
            match target {
                CloseTarget::Tab(id) if self.has_tab_draft(id) => {
                    ui.label("What you prepared in the tool is not in the document yet.");
                    buttons.push(("Go back", Answer::Stay, true));
                    buttons.push(("Discard draft", Answer::DropDraft(id), false));
                }
                CloseTarget::Tab(id) => {
                    ui.label("Without saving, your changes to this document are lost.");
                    buttons.push(("Save as…", Answer::Save(id), true));
                    buttons.push(("Close without saving", Answer::Close(id), false));
                    buttons.push(("Keep editing", Answer::Stay, false));
                }
                CloseTarget::Exit => {
                    let dirty = self.tabs.iter().filter(|tab| tab.status.dirty).count();
                    let pending = !self.pending_saves.is_empty();
                    if pending {
                        ui.label("A save did not finish. Go back to complete it, or quit and find it again under Recover unsaved work.");
                    } else if dirty > 0 {
                        ui.label(if dirty == 1 {
                            "One document has unsaved changes.".into()
                        } else {
                            format!("{dirty} documents have unsaved changes.")
                        });
                        ui.label(
                            "Keep them for next time, and the app offers them when it starts.",
                        );
                    } else if !drafts {
                        ui.label("Everything is saved.");
                    }
                    if drafts {
                        ui.label("What you prepared in the open tool is not in the document yet and will be lost.");
                    }
                    let safe = dirty > 0 || pending;
                    if safe {
                        buttons.push(("Keep for next time and quit", Answer::Keep, true));
                    }
                    if !pending {
                        let label = if dirty > 0 {
                            "Quit without saving"
                        } else if drafts {
                            "Discard draft and quit"
                        } else {
                            "Quit"
                        };
                        buttons.push((label, Answer::Discard, !safe));
                    }
                    buttons.push(("Go back", Answer::Stay, false));
                }
            }
            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                for (label, choice, main) in buttons {
                    let button = if main {
                        crate::style::primary(label, dark)
                    } else {
                        egui::Button::new(label)
                    };
                    if ui.add(button).clicked() {
                        answer = Some(choice);
                    }
                }
            });
        });
        match answer {
            None if !dismissed || self.busy => {}
            None | Some(Answer::Stay) => self.close_target = None,
            Some(Answer::DropDraft(id)) => {
                self.leave_tool();
                self.close_target = None;
                self.request_close(id);
            }
            Some(Answer::Save(id)) => self.save_as(id, true),
            Some(Answer::Close(id)) => {
                self.close_target = None;
                self.send(Command::Close(id), "Closing the document…");
            }
            Some(Answer::Keep) => {
                self.leave_tool();
                self.allow_exit = true;
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(Answer::Discard) => self.discard_edits_and_quit(context),
        }
    }

    fn has_any_draft(&self) -> bool {
        self.tabs.iter().any(|tab| self.has_tab_draft(tab.id))
    }
}

#[derive(Clone, Copy)]
enum Answer {
    Stay,
    DropDraft(u64),
    Save(u64),
    Close(u64),
    Keep,
    Discard,
}
