//! Every user command once: menus and the palette are drawn from this list.

use super::flow::ViewMode;
use super::{Action, EditorApp};
use crate::state::{Fit, Tab};
use eframe::egui;
use pdf_core::NoteKind;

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

impl Entry {
    /// Picture for the palette, when one says more than the words.
    pub fn icon(&self) -> Option<char> {
        use crate::icons as i;
        Some(match self.action {
            Action::Open => i::FOLDER_OPEN,
            Action::Images => i::IMAGES,
            Action::Save => i::SAVE,
            Action::Merge => i::COMBINE,
            Action::Split => i::SPLIT,
            Action::Metadata => i::INFO,
            Action::Recovery => i::HISTORY,
            Action::Undo => i::UNDO_2,
            Action::Redo => i::REDO_2,
            Action::ContentText => i::TEXT_CURSOR_INPUT,
            Action::ReplaceImage | Action::ImageOverlay => i::IMAGE,
            Action::Forms => i::PEN_LINE,
            Action::Search => i::SEARCH,
            Action::PageText => i::FILE_TEXT,
            Action::Bookmarks => i::LIST_TREE,
            Action::Comments => i::MESSAGE_SQUARE_TEXT,
            Action::TextOverlay => i::TYPE,
            Action::VectorOverlay => i::PENCIL,
            Action::Notes => i::MESSAGE_SQUARE_TEXT,
            Action::Mark(NoteKind::Underline) => i::UNDERLINE,
            Action::Mark(NoteKind::StrikeOut) => i::STRIKETHROUGH,
            Action::Mark(_) => i::HIGHLIGHTER,
            Action::NumberPages => i::HASH,
            Action::Watermark => i::TYPE,
            Action::Flatten(_) => i::LAYERS,
            Action::Rotate(-90) => i::ROTATE_CCW,
            Action::Rotate(_) => i::ROTATE_CW,
            Action::Crop => i::CROP,
            Action::Move(true) => i::ARROW_UP,
            Action::Move(false) => i::ARROW_DOWN,
            Action::InsertBlank => i::FILE,
            Action::DuplicatePages => i::COPY,
            Action::Arrange => i::GRID_2X2,
            Action::ExtractPages => i::FILE_OUTPUT,
            Action::DeletePages => i::TRASH_2,
            Action::VisualSignature | Action::TypedSignature | Action::ImageSignature => {
                i::SIGNATURE
            }
            Action::Redact | Action::RedactText | Action::RedactImages => i::ERASER,
            Action::Sanitize => i::SHIELD,
            Action::Shrink => i::FILE_IMAGE,
            Action::Export => i::DOWNLOAD,
            Action::Protect | Action::Unprotect => i::LOCK,
            Action::ReadScans => i::SCAN_TEXT,
            Action::View(ViewMode::Continuous) => i::GALLERY_VERTICAL,
            Action::View(ViewMode::Single) => i::SQUARE,
            Action::View(ViewMode::Spread) => i::BOOK_OPEN,
            Action::Fit(Fit::Width) => i::MOVE_HORIZONTAL,
            Action::Fit(_) | Action::Fullscreen => i::MAXIMIZE,
            Action::ZoomBy(factor) if factor > 1.0 => i::ZOOM_IN,
            Action::ZoomBy(_) => i::ZOOM_OUT,
            Action::ToggleSidebar => i::PANEL_LEFT,
            Action::ToggleInspector => i::PANEL_RIGHT,
            Action::Theme => i::MOON,
            Action::Shortcuts => i::KEYBOARD,
            Action::Close | Action::Quit => i::X,
            _ => return None,
        })
    }

    /// Other words people use for the same thing.
    fn words(&self) -> &'static str {
        match self.action {
            Action::Images => "convert photo picture jpg png scan import",
            Action::Save => "export download write copy",
            Action::Merge => "combine join append",
            Action::Split => "separate divide cut",
            Action::Metadata => "metadata title author keywords info",
            Action::Recovery => "restore crash session",
            Action::ContentText => "change modify correct font size color replace",
            Action::ReplaceImage => "change picture photo swap",
            Action::ImageOverlay => "add picture photo logo stamp",
            Action::Forms => "fields checkbox answer acroform",
            Action::Search => "find look for word",
            Action::Bookmarks => "outline contents chapters toc",
            Action::Comments => "notes annotations review highlights list",
            Action::PageText => "copy select read extract",
            Action::TextOverlay => "write type insert box",
            Action::VectorOverlay => "shape rectangle circle ellipse line pen freehand arrow",
            Action::Notes => "comment sticky annotation remark",
            Action::Mark(_) => "mark marker highlighter annotation line through cross",
            Action::NumberPages => "numbering bates count",
            Action::Flatten(true) => "fields lock permanent print answers",
            Action::Flatten(false) => "annotations highlights permanent print burn",
            Action::Watermark => "stamp draft confidential approved copy background",
            Action::Rotate(_) => "turn orientation",
            Action::Crop => "trim margins cut",
            Action::InsertBlank => "add empty new",
            Action::DuplicatePages => "copy repeat",
            Action::Arrange => "organize sort reorder thumbnails overview insert pdf",
            Action::ExtractPages => "separate export split keep",
            Action::DeletePages => "remove",
            Action::VisualSignature | Action::TypedSignature | Action::ImageSignature => {
                "sign autograph initials name image"
            }
            Action::Redact => "black out hide censor private anonymize names email phone",
            Action::RedactText | Action::RedactImages => "remove black out hide censor private",
            Action::Shrink => "compress optimize smaller mail size photos scans kb mb",
            Action::Sanitize => "metadata privacy clean sanitize attachments scripts",
            Action::Export => "convert picture image png jpg jpeg text txt markdown photos",
            Action::Protect => "encrypt lock secure secret",
            Action::ReadScans => "ocr recognize recognition searchable tesseract picture",
            Action::Unprotect => "decrypt unlock",
            Action::Theme => "light night mode color",
            Action::Shortcuts => "help keys",
            _ => "",
        }
    }
}

/// Commands that hold every word of the query, in any order. A match in the label
/// comes before a match in the related words.
pub(super) fn find(query: &str) -> Vec<&'static Entry> {
    let query = query.to_lowercase();
    // Small words never tell two commands apart.
    let words = query
        .split_whitespace()
        .filter(|word| !["a", "an", "the", "to", "of", "my"].contains(word))
        .collect::<Vec<_>>();
    let mut found = COMMANDS
        .iter()
        .filter_map(|entry| {
            let label = entry.label.to_lowercase();
            let direct = words.iter().all(|word| label.contains(word));
            (direct
                || words
                    .iter()
                    .all(|word| label.contains(word) || entry.words().contains(word)))
            .then_some((!direct, entry))
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|(related, _)| *related);
    found.into_iter().map(|(_, entry)| entry).collect()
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
    entry(Menu::File, "Make a PDF from images…", Action::Images)
        .help("One page for each PNG or JPEG image, in the order you choose them."),
    entry(Menu::File, "Save as…", Action::Save)
        .group()
        .help("Write a new file, then read it back to check it. The original stays as it is."),
    entry(Menu::File, "Merge with other PDF files…", Action::Merge),
    entry(Menu::File, "Split into several documents…", Action::Split),
    entry(
        Menu::File,
        "Export pages, pictures or text…",
        Action::Export,
    )
    .help("PNG or JPEG files of the pages, the pictures inside the document, or its text."),
    entry(Menu::File, "Reduce file size…", Action::Shrink)
        .help("Photos and scans with less detail, with the size before and after."),
    entry(Menu::File, "Document properties…", Action::Metadata).group(),
    entry(Menu::File, "Recover unsaved work…", Action::Recovery),
    entry(Menu::File, "Close document", Action::Close).group(),
    entry(Menu::File, "Quit", Action::Quit),
    entry(Menu::Edit, "Undo", Action::Undo),
    entry(Menu::Edit, "Redo", Action::Redo),
    entry(Menu::Edit, "Edit existing text…", Action::ContentText).group(),
    entry(Menu::Edit, "Replace an image…", Action::ReplaceImage),
    entry(Menu::Edit, "Fill in the form…", Action::Forms),
    entry(Menu::Edit, "Read text in scans…", Action::ReadScans)
        .help("Makes scanned pages searchable, on this computer."),
    entry(Menu::Edit, "Flatten the form", Action::Flatten(true))
        .help("The answers become ordinary page content, so nobody can change them as fields."),
    entry(Menu::Edit, "Search text", Action::Search).group(),
    entry(Menu::Edit, "Text of this page", Action::PageText),
    entry(Menu::Insert, "Add text…", Action::TextOverlay),
    entry(Menu::Insert, "Draw on the page…", Action::VectorOverlay),
    entry(Menu::Insert, "Insert image…", Action::ImageOverlay),
    entry(Menu::Insert, "Notes and marks on this page…", Action::Notes).group(),
    entry(
        Menu::Insert,
        "Highlight words",
        Action::Mark(NoteKind::Highlight),
    )
    .help("Marks the selected words, or the words you drag over next."),
    entry(
        Menu::Insert,
        "Underline words",
        Action::Mark(NoteKind::Underline),
    ),
    entry(
        Menu::Insert,
        "Strike out words",
        Action::Mark(NoteKind::StrikeOut),
    ),
    entry(Menu::Insert, "Flatten marks", Action::Flatten(false))
        .help("Highlights, drawings and stamps become page content. Notes and links stay."),
    entry(
        Menu::Insert,
        "Header, footer and page numbers…",
        Action::NumberPages,
    )
    .group(),
    entry(Menu::Insert, "Watermark…", Action::Watermark)
        .help("Large, translucent words such as DRAFT on the pages you choose."),
    entry(Menu::Pages, "Arrange pages", Action::Arrange)
        .help("All pages side by side: drag, turn, copy, delete, or insert another PDF."),
    entry(Menu::Pages, "Rotate page left", Action::Rotate(-90)).group(),
    entry(Menu::Pages, "Rotate page right", Action::Rotate(90)),
    entry(Menu::Pages, "Crop this page…", Action::Crop),
    entry(Menu::Pages, "Move page earlier", Action::Move(true)).group(),
    entry(Menu::Pages, "Move page later", Action::Move(false)),
    entry(Menu::Pages, "Reverse all pages", Action::Reverse),
    entry(Menu::Pages, "Insert blank page…", Action::InsertBlank).group(),
    entry(Menu::Pages, "Duplicate pages…", Action::DuplicatePages),
    entry(Menu::Pages, "Extract pages…", Action::ExtractPages),
    entry(Menu::Pages, "Delete pages…", Action::DeletePages),
    entry(Menu::Sign, "Draw a signature…", Action::VisualSignature),
    entry(Menu::Sign, "Type a signature…", Action::TypedSignature),
    entry(
        Menu::Sign,
        "Signature from a picture…",
        Action::ImageSignature,
    ),
    entry(Menu::Protect, "Protect with a password…", Action::Protect)
        .help("Saves an encrypted copy that opens only with the password."),
    entry(
        Menu::Protect,
        "Open a copy without the password",
        Action::Unprotect,
    )
    .help("For a protected document you opened: makes an ordinary copy that can be edited."),
    entry(Menu::Protect, "Redact…", Action::Redact)
        .group()
        .help("Black boxes over areas or found words. What is under them is removed for good, in a separate copy."),
    entry(Menu::Protect, "Redact simple text pages…", Action::RedactText)
        .help("Removes text from simple pages and keeps them as text, in a separate copy."),
    entry(Menu::Protect, "Redact images…", Action::RedactImages)
        .help("Removes whole images for good, in a separate copy."),
    entry(Menu::Protect, "Remove hidden data…", Action::Sanitize),
    entry(Menu::View, "Bookmarks", Action::Bookmarks)
        .help("The table of contents: go to a chapter, add, rename or move bookmarks."),
    entry(Menu::View, "List all notes and marks", Action::Comments)
        .help("Every note and mark of the document in one list."),
    entry(
        Menu::View,
        "Continuous pages",
        Action::View(ViewMode::Continuous),
    ),
    entry(Menu::View, "One page", Action::View(ViewMode::Single)),
    entry(Menu::View, "Two pages", Action::View(ViewMode::Spread)),
    entry(Menu::View, "Fit width", Action::Fit(Fit::Width)).group(),
    entry(Menu::View, "Fit page", Action::Fit(Fit::Page)),
    entry(Menu::View, "Actual size", Action::Zoom(1.0)),
    entry(Menu::View, "Zoom in", Action::ZoomBy(1.25)),
    entry(Menu::View, "Zoom out", Action::ZoomBy(0.8)),
    entry(Menu::View, "Sidebar", Action::ToggleSidebar).group(),
    entry(Menu::View, "Page details", Action::ToggleInspector)
        .help("Shown when the window is wide enough."),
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
            Action::Save | Action::Rotate(_) | Action::Crop | Action::Mark(_) => editable,
            Action::Close | Action::Metadata | Action::Forms | Action::Notes => idle && open,
            Action::ContentText
            | Action::TextOverlay
            | Action::NumberPages
            | Action::Watermark
            | Action::Flatten(_)
            | Action::VectorOverlay
            | Action::ImageOverlay
            | Action::VisualSignature
            | Action::TypedSignature
            | Action::ImageSignature
            | Action::Shrink
            | Action::ReplaceImage => settled && editable,
            Action::Sanitize
            | Action::Redact
            | Action::ReadScans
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
            Action::Export => idle && tab.is_some_and(|tab| !tab.status.info.encrypted),
            Action::Protect => settled && editable,
            Action::Unprotect => idle && room && tab.is_some_and(|tab| tab.status.info.encrypted),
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
            | Action::PageText
            | Action::Bookmarks
            | Action::Comments
            | Action::Arrange => open,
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
            Action::Mark(kind) => self.words.marker == Some(kind),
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
                    ui.small("These add a picture of your signature, not a certificate.");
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
    fn people_find_commands_by_their_own_words() {
        for (query, action) in [
            ("insert an image", Action::ImageOverlay),
            ("combine", Action::Merge),
            ("page delete", Action::DeletePages),
            ("comment", Action::Notes),
            ("black out", Action::Redact),
            ("ocr", Action::ReadScans),
            ("photo to pdf", Action::Images),
        ] {
            assert_eq!(
                find(query).first().map(|entry| entry.action),
                Some(action),
                "{query}"
            );
        }
        assert_eq!(find("").len(), COMMANDS.len());
        assert!(find("zzz").is_empty());
    }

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
