//! Keyboard shortcuts: one table drives both the keys and the help window.

use super::flow::ViewMode;
use super::{Action, EditorApp};
use crate::state::Fit;
use eframe::egui::{self, Key, Modifiers};

struct Shortcut {
    group: &'static str,
    label: &'static str,
    modifiers: Modifiers,
    key: Key,
    action: Action,
    /// Plain keys belong to a focused text field first.
    typing: bool,
}

const fn command(
    group: &'static str,
    label: &'static str,
    modifiers: Modifiers,
    key: Key,
    action: Action,
) -> Shortcut {
    Shortcut {
        group,
        label,
        modifiers,
        key,
        action,
        typing: false,
    }
}
const fn plain(
    group: &'static str,
    label: &'static str,
    modifiers: Modifiers,
    key: Key,
    action: Action,
) -> Shortcut {
    Shortcut {
        group,
        label,
        modifiers,
        key,
        action,
        typing: true,
    }
}

const FILE: &str = "File";
const EDIT: &str = "Edit";
const READ: &str = "Read";
const VIEW: &str = "View";
const CMD: Modifiers = Modifiers::COMMAND;
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

// More specific combinations come first: matching ignores an extra Shift.
const SHORTCUTS: &[Shortcut] = &[
    command(FILE, "Open", CMD, Key::O, Action::Open),
    command(FILE, "Save as a new PDF", CMD, Key::S, Action::Save),
    command(FILE, "Close document", CMD, Key::W, Action::Close),
    command(FILE, "Quit", CMD, Key::Q, Action::Quit),
    command(EDIT, "Redo", CMD_SHIFT, Key::Z, Action::Redo),
    command(EDIT, "Undo", CMD, Key::Z, Action::Undo),
    command(EDIT, "Redo", CMD, Key::Y, Action::Redo),
    command(EDIT, "Search", CMD, Key::F, Action::Search),
    command(EDIT, "Find a command", CMD, Key::K, Action::Palette),
    command(
        EDIT,
        "Rotate page left",
        CMD_SHIFT,
        Key::R,
        Action::Rotate(-90),
    ),
    command(EDIT, "Rotate page right", CMD, Key::R, Action::Rotate(90)),
    plain(READ, "Next page", NONE, Key::ArrowRight, Action::Next),
    plain(
        READ,
        "Previous page",
        NONE,
        Key::ArrowLeft,
        Action::Previous,
    ),
    plain(
        READ,
        "Scroll down",
        NONE,
        Key::ArrowDown,
        Action::Scroll(0.1),
    ),
    plain(READ, "Scroll up", NONE, Key::ArrowUp, Action::Scroll(-0.1)),
    plain(
        READ,
        "One screen down",
        NONE,
        Key::PageDown,
        Action::Scroll(0.9),
    ),
    plain(
        READ,
        "One screen up",
        NONE,
        Key::PageUp,
        Action::Scroll(-0.9),
    ),
    plain(
        READ,
        "One screen up",
        SHIFT,
        Key::Space,
        Action::Scroll(-0.9),
    ),
    plain(
        READ,
        "One screen down",
        NONE,
        Key::Space,
        Action::Scroll(0.9),
    ),
    plain(READ, "First page", NONE, Key::Home, Action::Page(0)),
    plain(READ, "Last page", NONE, Key::End, Action::LastPage),
    command(VIEW, "Zoom in", CMD, Key::Plus, Action::ZoomBy(1.25)),
    command(VIEW, "Zoom in", CMD, Key::Equals, Action::ZoomBy(1.25)),
    command(VIEW, "Zoom out", CMD, Key::Minus, Action::ZoomBy(0.8)),
    command(VIEW, "Actual size", CMD, Key::Num0, Action::Zoom(1.0)),
    command(VIEW, "Fit width", CMD, Key::Num1, Action::Fit(Fit::Width)),
    command(VIEW, "Fit page", CMD, Key::Num2, Action::Fit(Fit::Page)),
    command(
        VIEW,
        "Continuous pages",
        CMD,
        Key::Num3,
        Action::View(ViewMode::Continuous),
    ),
    command(
        VIEW,
        "One page",
        CMD,
        Key::Num4,
        Action::View(ViewMode::Single),
    ),
    command(
        VIEW,
        "Two pages",
        CMD,
        Key::Num5,
        Action::View(ViewMode::Spread),
    ),
    command(VIEW, "Sidebar", CMD, Key::B, Action::ToggleSidebar),
    command(
        VIEW,
        "Next document",
        Modifiers::CTRL,
        Key::Tab,
        Action::NextTab,
    ),
    command(VIEW, "Full screen", NONE, Key::F11, Action::Fullscreen),
    command(VIEW, "Keyboard shortcuts", NONE, Key::F1, Action::Shortcuts),
];

/// Key text for menus, such as `Ctrl+O` or `⌘O`.
pub(super) fn hint(context: &egui::Context, wanted: Action) -> Option<String> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.action == wanted)
        .map(|shortcut| {
            context.format_shortcut(&egui::KeyboardShortcut::new(
                shortcut.modifiers,
                shortcut.key,
            ))
        })
}

impl EditorApp {
    pub(super) fn shortcuts(&mut self, context: &egui::Context) {
        if self.close_target.is_some() {
            return;
        }
        let typing = context.egui_wants_keyboard_input();
        let palette = self.palette_open;
        // Undo, arrows and letters belong to the text being changed.
        let editing = self.text_selected();
        let action = context.input_mut(|input| {
            SHORTCUTS
                .iter()
                .filter(|shortcut| !(typing && shortcut.typing))
                .filter(|shortcut| {
                    !palette || matches!(shortcut.action, Action::Palette | Action::Quit)
                })
                .filter(|shortcut| {
                    !editing
                        || matches!(
                            shortcut.action,
                            Action::Save
                                | Action::Quit
                                | Action::Close
                                | Action::Palette
                                | Action::Zoom(_)
                                | Action::ZoomBy(_)
                                | Action::Fit(_)
                                | Action::Fullscreen
                                | Action::Shortcuts
                        )
                })
                .find(|shortcut| input.consume_key(shortcut.modifiers, shortcut.key))
                .map(|shortcut| shortcut.action)
        });
        if let Some(action) = action {
            self.perform(action, context);
        }
    }

    pub(super) fn shortcuts_window(&mut self, context: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let mut close = false;
        let dismissed = crate::style::modal(context, "Keyboard shortcuts", 620.0, |ui| {
            ui.columns(2, |columns| {
                for (index, group) in [FILE, READ, EDIT, VIEW].into_iter().enumerate() {
                    let ui = &mut columns[index % 2];
                    ui.label(egui::RichText::new(group).font(crate::style::medium(14.0)));
                    egui::Grid::new(("shortcuts", group))
                        .num_columns(2)
                        .min_col_width(130.0)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            let mut listed = Vec::new();
                            for shortcut in SHORTCUTS.iter().filter(|entry| entry.group == group) {
                                if listed.contains(&shortcut.label) {
                                    continue;
                                }
                                listed.push(shortcut.label);
                                let keys = SHORTCUTS
                                    .iter()
                                    .filter(|entry| entry.label == shortcut.label)
                                    .map(|entry| {
                                        context.format_shortcut(&egui::KeyboardShortcut::new(
                                            entry.modifiers,
                                            entry.key,
                                        ))
                                    })
                                    .collect::<Vec<_>>();
                                ui.label(shortcut.label);
                                ui.label(egui::RichText::new(keys.join(" or ")).weak());
                                ui.end_row();
                            }
                        });
                    ui.add_space(12.0);
                }
            });
            ui.weak("Hold Command/Ctrl and turn the mouse wheel to zoom. Drag with the middle button to move the page.");
            ui.add_space(10.0);
            close = ui.button("Close").clicked();
        });
        self.shortcuts_open = !close && !dismissed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_shortcut_hides_another() {
        for (index, shortcut) in SHORTCUTS.iter().enumerate() {
            for earlier in &SHORTCUTS[..index] {
                assert!(
                    earlier.key != shortcut.key
                        || !shortcut.modifiers.matches_logically(earlier.modifiers),
                    "{} is unreachable behind {}",
                    shortcut.label,
                    earlier.label
                );
            }
        }
    }
}
