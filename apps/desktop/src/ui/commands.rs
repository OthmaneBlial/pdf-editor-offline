//! Every user command once: menus and the palette are drawn from this list.

use super::flow::ViewMode;
use super::{Action, EditorApp};
use crate::state::{Fit, Tab};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Menu {
    File,
    Edit,
    Insert,
    Pages,
    Sign,
    Protect,
    View,
}

pub(super) struct Entry {
    pub menu: Menu,
    pub label: &'static str,
    pub action: Action,
    /// Explains limits that the label cannot carry.
    pub help: &'static str,
    /// Starts a new group in the menu.
    pub separated: bool,
}

const fn entry(menu: Menu, label: &'static str, action: Action) -> Entry {
    Entry {
        menu,
        label,
        action,
        help: "",
        separated: false,
    }
}
impl Entry {
    const fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }
    const fn group(mut self) -> Self {
        self.separated = true;
        self
    }
}

pub(super) const MENUS: [(Menu, &str); 7] = [
    (Menu::File, "File"),
    (Menu::Edit, "Edit"),
    (Menu::Insert, "Insert"),
    (Menu::Pages, "Pages"),
    (Menu::Sign, "Sign"),
    (Menu::Protect, "Protect"),
    (Menu::View, "View"),
];

pub(super) const COMMANDS: &[Entry] = &[
    entry(Menu::File, "Open PDF…", Action::Open),
    entry(Menu::File, "Images to PDF…", Action::Images)
        .help("Create an unsaved PDF from PNG/JPEG images. Unsupported orientation/color metadata is refused. One pixel becomes one PDF point."),
    entry(Menu::File, "Save As new PDF…", Action::Save)
        .group()
        .help("Save a new verified PDF. Originals are never overwritten."),
    entry(Menu::File, "Merge PDF files…", Action::Merge),
    entry(Menu::File, "Split into new tabs…", Action::Split),
    entry(Menu::File, "Document properties…", Action::Metadata).group(),
    entry(Menu::File, "Recover previous session…", Action::Recovery),
    entry(Menu::File, "Close document", Action::Close).group(),
    entry(Menu::File, "Quit", Action::Quit),
    entry(Menu::Edit, "Undo", Action::Undo),
    entry(Menu::Edit, "Redo", Action::Redo),
    entry(Menu::Edit, "Edit existing text…", Action::ContentText).group(),
    entry(Menu::Edit, "Replace existing image…", Action::ReplaceImage),
    entry(Menu::Edit, "Fill form fields…", Action::Forms),
    entry(Menu::Edit, "Search text", Action::Search).group(),
    entry(Menu::Edit, "Read page text", Action::PageText),
    entry(Menu::Insert, "Add text…", Action::TextOverlay),
    entry(Menu::Insert, "Draw shapes and freehand…", Action::VectorOverlay),
    entry(Menu::Insert, "Insert image…", Action::ImageOverlay),
    entry(Menu::Insert, "Sticky notes on this page…", Action::Notes).group(),
    entry(Menu::Insert, "Number pages…", Action::NumberPages),
    entry(Menu::Pages, "Rotate page left", Action::Rotate(-90)),
    entry(Menu::Pages, "Rotate page right", Action::Rotate(90)),
    entry(Menu::Pages, "Crop page…", Action::Crop),
    entry(Menu::Pages, "Move page earlier", Action::Move(true)).group(),
    entry(Menu::Pages, "Move page later", Action::Move(false)),
    entry(Menu::Pages, "Reverse all pages", Action::Reverse),
    entry(Menu::Pages, "Insert blank page…", Action::InsertBlank).group(),
    entry(Menu::Pages, "Duplicate pages…", Action::DuplicatePages),
    entry(Menu::Pages, "Extract pages…", Action::ExtractPages),
    entry(Menu::Pages, "Delete pages…", Action::DeletePages),
    entry(Menu::Sign, "Draw visual signature…", Action::VisualSignature)
        .help("Drawn artwork only; no cryptographic signing or verification."),
    entry(Menu::Sign, "Type a visual signature…", Action::TypedSignature)
        .help("Typed artwork only; no cryptographic signing or verification."),
    entry(Menu::Sign, "Add a visual signature image…", Action::ImageSignature)
        .help("Image artwork only; no cryptographic signing or verification."),
    entry(Menu::Protect, "Redact text into a new copy…", Action::RedactText)
        .help("Permanently removes the text from a separate copy."),
    entry(Menu::Protect, "Remove images into a new copy…", Action::RedactImages)
        .help("Permanently removes complete images from a separate copy."),
    entry(Menu::Protect, "Create targeted sanitized copy…", Action::Sanitize),
    entry(Menu::View, "Continuous pages", Action::View(ViewMode::Continuous)),
    entry(Menu::View, "One page", Action::View(ViewMode::Single)),
    entry(Menu::View, "Two pages", Action::View(ViewMode::Spread)),
    entry(Menu::View, "Fit width", Action::Fit(Fit::Width)).group(),
    entry(Menu::View, "Fit page", Action::Fit(Fit::Page)),
    entry(Menu::View, "Actual size", Action::Zoom(1.0)),
    entry(Menu::View, "Zoom in", Action::ZoomBy(1.25)),
    entry(Menu::View, "Zoom out", Action::ZoomBy(0.8)),
    entry(Menu::View, "Sidebar", Action::ToggleSidebar).group(),
    entry(Menu::View, "Page details", Action::ToggleInspector)
        .help("Hidden automatically below a 960-point window width."),
    entry(Menu::View, "Dark theme", Action::Theme),
    entry(Menu::View, "Full screen", Action::Fullscreen),
    entry(Menu::View, "Keyboard shortcuts", Action::Shortcuts).group(),
];

impl EditorApp {
    /// Whether a command can run now; the command itself checks again.
    pub(super) fn available(&self, action: Action) -> bool {
        let tab = self.selected();
        let open = tab.is_some();
        let idle = !self.busy;
        let settled = idle && self.pending_saves.is_empty();
        let editable = idle && tab.is_some_and(Tab::editable);
        let pages = tab.map_or(0, |tab| tab.status.info.page_count);
        let room = self.tabs.len() < crate::worker::MAX_TABS;
        match action {
            Action::Open | Action::Images => idle && room,
            Action::Save | Action::Rotate(_) | Action::Crop => editable,
            Action::Close | Action::Metadata | Action::Forms | Action::Notes => idle && open,
            Action::ContentText => settled && open,
            Action::TextOverlay
            | Action::NumberPages
            | Action::VectorOverlay
            | Action::ImageOverlay
            | Action::VisualSignature
            | Action::TypedSignature
            | Action::ImageSignature
            | Action::ReplaceImage => settled && editable,
            Action::Sanitize
            | Action::RedactText
            | Action::RedactImages
            | Action::Split
            | Action::Merge => settled && editable && room,
            Action::ExtractPages => editable && room,
            Action::DeletePages | Action::Reverse => editable && pages > 1,
            Action::DuplicatePages => settled && editable && pages < pdf_core::MAX_PAGES,
            Action::InsertBlank => editable && pages < pdf_core::MAX_PAGES,
            Action::Move(true) => editable && tab.is_some_and(|tab| tab.page > 0),
            Action::Move(false) => editable && tab.is_some_and(|tab| tab.page + 1 < pages),
            Action::Undo => idle && tab.is_some_and(|tab| tab.status.can_undo),
            Action::Redo => idle && tab.is_some_and(|tab| tab.status.can_redo),
            Action::Previous => tab.is_some_and(|tab| tab.page > 0),
            Action::Next => tab.is_some_and(|tab| tab.page + 1 < pages),
            Action::Page(_)
            | Action::LastPage
            | Action::Zoom(_)
            | Action::ZoomBy(_)
            | Action::Fit(_)
            | Action::Scroll(_)
            | Action::Search
            | Action::PageText => open,
            Action::NextTab => self.tabs.len() > 1,
            Action::View(_)
            | Action::Fullscreen
            | Action::Shortcuts
            | Action::Palette
            | Action::ToggleSidebar
            | Action::ToggleInspector
            | Action::Theme
            | Action::Quit
            | Action::Recovery => true,
        }
    }

    /// Whether a view option is the current one.
    fn checked(&self, action: Action, dark: bool) -> bool {
        match action {
            Action::View(mode) => mode == self.view_mode,
            Action::Fit(fit) => self.selected().is_some_and(|tab| tab.fit == fit),
            Action::ToggleSidebar => self.show_sidebar,
            Action::ToggleInspector => self.show_inspector,
            Action::Theme => dark,
            _ => false,
        }
    }

    pub(super) fn command_menus(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut chosen = None;
        let mut reopen = None;
        let dark = ui.ctx().global_style().visuals.dark_mode;
        for (menu, title) in MENUS {
            ui.menu_button(title, |ui| {
                ui.set_width(264.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for entry in COMMANDS.iter().filter(|entry| entry.menu == menu) {
                    if entry.separated {
                        ui.separator();
                    }
                    let mut button = egui::Button::new(entry.label)
                        .selected(self.checked(entry.action, dark))
                        .min_size(egui::vec2(ui.available_width(), 0.0));
                    if let Some(hint) = super::shortcuts::hint(ui.ctx(), entry.action) {
                        button = button.shortcut_text(hint);
                    }
                    let mut response = ui.add_enabled(self.available(entry.action), button);
                    if !entry.help.is_empty() {
                        response = response
                            .on_hover_text(entry.help)
                            .on_disabled_hover_text(entry.help);
                    }
                    if response.clicked() {
                        chosen = Some(entry.action);
                        ui.close();
                    }
                    if entry.action == Action::Open && !self.settings.recent.is_empty() {
                        ui.add_enabled_ui(self.available(Action::Open), |ui| {
                            ui.menu_button("Open recent", |ui| {
                                ui.set_max_width(360.0);
                                for path in &self.settings.recent {
                                    let name = path.file_name().map_or_else(
                                        || "PDF".into(),
                                        |name| name.to_string_lossy(),
                                    );
                                    if ui
                                        .add(egui::Button::new(name).truncate())
                                        .on_hover_text(path.display().to_string())
                                        .clicked()
                                    {
                                        reopen = Some(path.clone());
                                        ui.close();
                                    }
                                }
                            });
                        });
                    }
                }
                if menu == Menu::Sign {
                    ui.separator();
                    ui.small("Visual artwork only. Certificate signing is unavailable.");
                }
            });
        }
        self.open_files(reopen);
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_menu_has_entries_and_no_command_is_listed_twice() {
        for (menu, title) in MENUS {
            let first = COMMANDS.iter().find(|entry| entry.menu == menu);
            assert!(first.is_some_and(|entry| !entry.separated), "{title}");
        }
        for (index, entry) in COMMANDS.iter().enumerate() {
            assert!(
                COMMANDS[..index]
                    .iter()
                    .all(|other| other.action != entry.action && other.label != entry.label),
                "{} is repeated",
                entry.label
            );
        }
    }
}
