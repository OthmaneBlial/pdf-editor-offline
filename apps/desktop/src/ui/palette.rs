use super::{Action, EditorApp};
use eframe::egui;

impl EditorApp {
    pub(super) fn command_palette(&mut self, context: &egui::Context) {
        if !self.palette_open || self.close_target.is_some() {
            return;
        }
        let mut execute: Option<Action> = None;
        let mut open = true;
        let (up, down, enter, escape) = context.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            (
                input.consume_key(none, egui::Key::ArrowUp),
                input.consume_key(none, egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Escape),
            )
        });
        egui::Window::new("Commands")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .default_width(460.0)
            .show(context, |ui| {
                let query = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text("Find a command…")
                        .desired_width(f32::INFINITY)
                        .char_limit(128),
                );
                if self.palette_focus {
                    query.request_focus();
                    self.palette_focus = false;
                    self.palette_choice = 0;
                }
                if query.changed() {
                    self.palette_choice = 0;
                }
                let needle = self.palette_query.to_lowercase();
                // Words may come in any order: "page delete" finds "Delete pages…".
                let found = super::commands::COMMANDS
                    .iter()
                    .filter(|entry| {
                        let label = entry.label.to_lowercase();
                        needle.split_whitespace().all(|word| label.contains(word))
                    })
                    .map(|entry| (entry, self.available(entry.action)))
                    .collect::<Vec<_>>();
                let ready = found.iter().filter(|(_, enabled)| *enabled).count();
                if down && ready > 0 {
                    self.palette_choice = (self.palette_choice + 1) % ready;
                }
                if up && ready > 0 {
                    self.palette_choice = (self.palette_choice + ready - 1) % ready;
                }
                self.palette_choice = self.palette_choice.min(ready.saturating_sub(1));
                if found.is_empty() {
                    ui.weak("No command matches these words.");
                }
                let mut position = 0;
                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (entry, enabled) in found {
                            let current = enabled && position == self.palette_choice;
                            position += usize::from(enabled);
                            let mut button = egui::Button::new(entry.label)
                                .selected(current)
                                .stroke(egui::Stroke::NONE)
                                .min_size(egui::vec2(ui.available_width(), 28.0));
                            if let Some(hint) = super::shortcuts::hint(context, entry.action) {
                                button = button.shortcut_text(hint);
                            }
                            let response = ui.add_enabled(enabled, button);
                            if current && (up || down) {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() || (current && enter) {
                                execute = Some(entry.action);
                            }
                        }
                    });
            });
        if escape {
            open = false;
        }
        self.palette_open = open;
        if let Some(action) = execute {
            self.palette_open = false;
            self.perform(action, context);
        }
    }
}
