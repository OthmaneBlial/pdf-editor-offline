use crate::state::Tab;
use crate::worker::{Command, Edit, Event, Job, TaskKey, Worker};
use eframe::egui;

mod areas;
mod canvas;
mod commands;
mod dialogs;
mod export;
mod flow;
mod forms;
mod grid;
mod guide;
mod home;
mod image_overlay;
mod merge;
mod metadata;
mod navigation;
mod notes;
mod numbering;
mod ocr;
mod organizer;
mod pages;
mod palette;
mod password;
mod protect;
mod recovery;
mod redaction;
#[cfg(test)]
mod robot;
mod sanitize;
mod shortcuts;
mod shrink;
mod sidebar;
mod split;
mod text_overlay;
mod text_selection;
mod text_tool;
mod vector;

const START_MESSAGE: &str = "Everything stays on this computer.";
/// Page textures kept for scrolling back without waiting.
const PAGE_CACHE_BYTES: usize = 256 * 1024 * 1024;
const PAGE_CACHE_ENTRIES: usize = 64;
const _: () = assert!(pdf_render::MAX_PIXELS * 4 <= PAGE_CACHE_BYTES as u64);
/// A zoom gesture is over once no step arrived for this long.
const ZOOM_SETTLE_SECONDS: f64 = 0.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseTarget {
    Tab(u64),
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Open,
    Images,
    Save,
    Rotate(i64),
    Move(bool),
    Reverse,
    InsertBlank,
    Crop,
    Metadata,
    Notes,
    Forms,
    TextOverlay,
    NumberPages,
    Watermark,
    /// Form fields, or else marks, become page content.
    Flatten(bool),
    VectorOverlay,
    ImageOverlay,
    ContentText,
    Mark(pdf_core::NoteKind),
    VisualSignature,
    TypedSignature,
    ImageSignature,
    ReplaceImage,
    Undo,
    Redo,
    Previous,
    Next,
    Page(usize),
    LastPage,
    Zoom(f32),
    ZoomBy(f32),
    NextTab,
    Fullscreen,
    Shortcuts,
    Fit(crate::state::Fit),
    View(flow::ViewMode),
    Scroll(f32),
    Close,
    Search,
    PageText,
    Bookmarks,
    Comments,
    Palette,
    ToggleSidebar,
    ToggleInspector,
    Theme,
    Quit,
    Recovery,
    Arrange,
    ExtractPages,
    DeletePages,
    DuplicatePages,
    Sanitize,
    Shrink,
    Export,
    Protect,
    Unprotect,
    Redact,
    ReadScans,
    RedactText,
    RedactImages,
    Split,
    Merge,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum SidebarMode {
    Bookmarks,
    Comments,
    #[default]
    Pages,
    Search,
    Text,
}

pub struct EditorApp {
    worker: Worker,
    tabs: Vec<Tab>,
    active: Option<u64>,
    next_id: u64,
    busy: bool,
    message: String,
    close_target: Option<CloseTarget>,
    close_after_save: Option<u64>,
    allow_exit: bool,
    show_sidebar: bool,
    show_inspector: bool,
    show_page_text: bool,
    sidebar_mode: SidebarMode,
    guide: guide::State,
    palette_open: bool,
    palette_choice: usize,
    palette_query: String,
    palette_focus: bool,
    search_focus: bool,
    thumbnails: crate::thumbnails::Cache<crate::thumbnails::ThumbnailKey>,
    visible_thumbnails: Vec<crate::thumbnails::ThumbnailKey>,
    pages: crate::thumbnails::Cache<crate::state::RenderKey>,
    visible_pages: Vec<usize>,
    listed_page: Option<(u64, usize)>,
    view_mode: flow::ViewMode,
    view_frames: std::collections::HashMap<u64, canvas::Frame>,
    zoom_settles: Option<f64>,
    settings: crate::settings::Settings,
    settings_file: Option<std::path::PathBuf>,
    open_queue: std::collections::VecDeque<std::path::PathBuf>,
    /// Tool to open once the document chosen for it is ready, with further files.
    task: Option<(u64, Action, Vec<std::path::PathBuf>)>,
    shortcuts_open: bool,
    notice: Option<home::Notice>,
    last_message: String,
    initial_window_show: bool,
    organizer_dialog: Option<organizer::Dialog>,
    metadata_dialog: Option<metadata::Dialog>,
    metadata_generation: u64,
    notes_generation: u64,
    notes_dialog: Option<notes::Dialog>,
    forms_dialog: Option<forms::Dialog>,
    overlay_dialog: Option<text_overlay::Dialog>,
    numbering_dialog: Option<numbering::Dialog>,
    vector_dialog: Option<vector::Dialog>,
    image_dialog: Option<image_overlay::Dialog>,
    text_tool: Option<text_tool::Tool>,
    words: text_selection::State,
    forms_generation: u64,
    pages_dialog: Option<pages::Dialog>,
    grid: Option<grid::Grid>,
    sanitize_dialog: Option<sanitize::Dialog>,
    shrink_dialog: Option<shrink::Dialog>,
    /// Settings to offer again once the last reduction is undone.
    shrink_again: Option<pdf_convert::Shrink>,
    export_dialog: Option<export::Dialog>,
    protect_dialog: Option<protect::Dialog>,
    redaction_dialog: Option<redaction::Dialog>,
    areas_dialog: Option<areas::Dialog>,
    ocr_dialog: Option<ocr::Dialog>,
    split_dialog: Option<split::Dialog>,
    merge_dialog: Option<merge::Dialog>,
    pending_open: Option<password::Opening>,
    password_dialog: Option<password::Dialog>,
    recovery: recovery::State,
    discard_quit: bool,
    pending_saves: std::collections::BTreeMap<u64, recovery::PendingSave>,
}

impl EditorApp {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        crate::fonts::configure(&context.egui_ctx);
        let settings_file = crate::settings::default_file();
        let settings = settings_file
            .as_deref()
            .map(crate::settings::Settings::load)
            .unwrap_or_default();
        crate::style::configure(&context.egui_ctx, settings.dark);
        // Command/Ctrl with plus or minus zooms the document, not the interface.
        context
            .egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        Self {
            worker: Worker::new(context.egui_ctx.clone()),
            tabs: vec![],
            active: None,
            next_id: 1,
            busy: false,
            message: START_MESSAGE.into(),
            close_target: None,
            close_after_save: None,
            allow_exit: false,
            show_sidebar: settings.sidebar,
            show_inspector: settings.inspector,
            show_page_text: false,
            sidebar_mode: SidebarMode::Pages,
            guide: Default::default(),
            palette_open: false,
            palette_choice: 0,
            palette_query: String::new(),
            palette_focus: false,
            search_focus: false,
            thumbnails: Default::default(),
            visible_thumbnails: vec![],
            pages: crate::thumbnails::Cache::new(PAGE_CACHE_BYTES, PAGE_CACHE_ENTRIES),
            visible_pages: vec![],
            listed_page: None,
            view_mode: flow::ViewMode::named(&settings.view),
            view_frames: Default::default(),
            zoom_settles: None,
            settings,
            settings_file,
            open_queue: Default::default(),
            task: None,
            shortcuts_open: false,
            notice: None,
            last_message: START_MESSAGE.into(),
            initial_window_show: true,
            organizer_dialog: None,
            metadata_dialog: None,
            metadata_generation: 0,
            notes_generation: 0,
            notes_dialog: None,
            forms_dialog: None,
            overlay_dialog: None,
            numbering_dialog: None,
            vector_dialog: None,
            image_dialog: None,
            text_tool: None,
            words: Default::default(),
            forms_generation: 0,
            pages_dialog: None,
            grid: None,
            sanitize_dialog: None,
            shrink_dialog: None,
            shrink_again: None,
            export_dialog: None,
            protect_dialog: None,
            redaction_dialog: None,
            areas_dialog: None,
            ocr_dialog: None,
            split_dialog: None,
            merge_dialog: None,
            pending_open: None,
            password_dialog: None,
            recovery: Default::default(),
            discard_quit: false,
            pending_saves: Default::default(),
        }
    }

    /// Open files named on the command line or by the desktop environment.
    pub fn with_files(mut self, paths: Vec<std::path::PathBuf>) -> Self {
        self.open_files(paths);
        self
    }

    fn selected(&self) -> Option<&Tab> {
        self.tabs.iter().find(|tab| Some(tab.id) == self.active)
    }

    fn show_initial_window(&mut self, context: &egui::Context) {
        if std::mem::take(&mut self.initial_window_show) {
            // Eframe 0.36.2 starts hidden, but its invisible-window path runs only logic;
            // post_rendering's automatic show requires a UI frame that this path skips.
            context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        }
    }
    fn selected_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| Some(tab.id) == self.active)
    }

    fn send(&mut self, command: Command, message: &str) -> bool {
        if self.busy {
            return false;
        }
        match self.worker.send(command) {
            Ok(()) => {
                self.busy = true;
                self.message = message.into();
                true
            }
            Err(error) => {
                self.message = error;
                false
            }
        }
    }

    fn poll(&mut self, context: &egui::Context) {
        self.sync_display_ratio(context.pixels_per_point());
        while let Ok(event) = self.worker.events.try_recv() {
            // Background viewing never ends or blocks a document operation.
            let event = if let Event::Viewed { job, event } = event {
                self.worker.viewed(&job);
                *event
            } else {
                if !matches!(
                    &event,
                    Event::RecoveryListed { .. } | Event::Error { id: 0, .. }
                ) || self.recovery.pending.is_some()
                {
                    self.busy = false;
                }
                event
            };
            match event {
                Event::Viewed { .. } => {}
                Event::Blocks { key, text } => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                    {
                        tab.set_blocks(key.page, Ok(text));
                    }
                }
                Event::PicturesShrunk {
                    id,
                    status,
                    outcome,
                } => {
                    self.pictures_shrunk(id, status.revision, outcome);
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        tab.update(status);
                        tab.error = None;
                    }
                }
                Event::TextReplaced { id, status, report } => {
                    self.text_replaced(id, &report);
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        tab.update(status);
                        tab.error = None;
                    }
                }
                Event::ImageInstances {
                    key,
                    page,
                    instances,
                } => self.accept_image_instances(key, page, instances),
                Event::Notes {
                    key,
                    entries,
                    next_offset,
                } => self.accept_notes(key, entries, next_offset),
                Event::PasswordRequired {
                    id,
                    path,
                    fingerprint,
                    incorrect,
                } => self.accept_password_required(id, path, fingerprint, incorrect),
                Event::Unlocked { id, path, status } => {
                    self.accept_unlocked(id, path, status, context)
                }
                Event::Split {
                    source,
                    revision,
                    documents,
                } => self.accept_split(source, revision, documents, context),
                Event::Merged { id, path, status } => self.accept_merged(id, path, status, context),
                Event::Sanitized {
                    id,
                    path,
                    status,
                    report,
                } => self.accept_sanitized(id, path, status, report, context),
                Event::Redacted {
                    id,
                    path,
                    status,
                    report,
                } => self.accept_redacted(id, path, status, report, context),
                Event::PageRead { id, page, words } => self.accept_read(id, page, words),
                Event::AreasFound { id, areas } => self.accept_found(id, areas, context),
                Event::AreasRedacted {
                    id,
                    path,
                    status,
                    report,
                } => self.accept_areas(id, path, status, report, context),
                Event::ImagesRedacted {
                    key,
                    id,
                    path,
                    status,
                    report,
                } => self.accept_images_redacted(key, id, path, status, report, context),
                Event::RecoveryListed { sessions } => self.accept_recovery_list(sessions),
                Event::RecoveryRestored { documents } => self.accept_recovered(documents, context),
                Event::SavePending { id, path, message } => {
                    if self.tabs.iter().any(|tab| tab.id == id) {
                        self.pending_saves
                            .insert(id, recovery::PendingSave::new(path, message.clone()));
                        self.message = message;
                        self.close_after_save = None;
                        self.close_target = None;
                    }
                }
                Event::Exported {
                    id,
                    files,
                    left_out,
                    seen,
                } => self.accept_exported(id, &files, left_out, seen),
                Event::Protected { id, path } => self.accept_protected(id, &path),
                Event::Unprotected { id, path, status } => {
                    if id != 0 && !self.tabs.iter().any(|tab| tab.id == id) {
                        let mut tab = Tab::new(id, path, status);
                        tab.set_device_ratio(context.pixels_per_point());
                        self.tabs.push(tab);
                        self.active = Some(id);
                        self.message =
                            "This copy has no password and can be edited. Save it to keep it."
                                .into();
                    }
                }
                Event::Extracted { id, path, status } => {
                    let from_grid = self
                        .grid
                        .as_mut()
                        .is_some_and(|grid| grid.expected.take_if(|new| *new == id).is_some());
                    if (from_grid
                        || self.pages_dialog.as_ref().is_some_and(|dialog| {
                            dialog.submitting && dialog.expected_id == Some(id)
                        }))
                        && id != 0
                        && id != u64::MAX
                        && !self.tabs.iter().any(|tab| tab.id == id)
                        && self.tabs.len() < crate::worker::MAX_TABS
                    {
                        let mut tab = Tab::new(id, path, status);
                        tab.set_device_ratio(context.pixels_per_point());
                        self.next_id = self.next_id.max(id + 1);
                        self.tabs.push(tab);
                        self.active = Some(id);
                        self.pages_dialog = None;
                        self.message = "The pages are in a new tab. Save it to keep it.".into();
                    } else {
                        self.message =
                            "The pages could not be extracted. Your documents are unchanged."
                                .into();
                    }
                }
                Event::Loaded { id, path, status } => {
                    if self
                        .pending_open
                        .as_ref()
                        .is_some_and(|opening| opening.id == id)
                    {
                        self.pending_open = None;
                    }
                    let mut tab = Tab::new(id, path, status);
                    tab.set_device_ratio(context.pixels_per_point());
                    tab.fit = crate::state::Fit::Width;
                    if !tab.status.dirty {
                        self.settings.remember(&tab.path);
                        self.save_settings();
                    }
                    self.tabs.push(tab);
                    self.active = Some(id);
                    self.message = if self
                        .tabs
                        .last()
                        .is_some_and(|tab| tab.status.info.repaired)
                    {
                        "This file was damaged and could be repaired. Check its pages, then save a copy."
                    } else if self.tabs.last().is_some_and(|tab| tab.status.dirty) {
                        "The images are pages of a new PDF now. Save it to keep it."
                    } else {
                        "PDF opened locally."
                    }
                    .into();
                }
                Event::Updated {
                    id,
                    status,
                    selected_page,
                } => {
                    if let Some(dialog) = self
                        .notes_dialog
                        .as_mut()
                        .filter(|dialog| dialog.key.tab == id)
                    {
                        if dialog.submitting {
                            self.notes_dialog = None;
                        } else {
                            dialog.stale = true;
                        }
                    }
                    if self
                        .forms_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.key.tab == id)
                    {
                        if self
                            .forms_dialog
                            .as_ref()
                            .is_some_and(|dialog| dialog.submitting)
                        {
                            self.forms_dialog = None;
                        } else if let Some(dialog) = self.forms_dialog.as_mut() {
                            dialog.stale = true;
                        }
                    }
                    if let Some(dialog) = self
                        .image_dialog
                        .as_mut()
                        .filter(|dialog| dialog.key.tab == id)
                    {
                        if dialog.submitting {
                            self.image_dialog = None;
                        } else {
                            dialog.stale = true;
                        }
                    }
                    self.text_updated(id, status.revision);
                    self.ocr_updated(id, status.revision);
                    if let Some(d) = self.numbering_dialog.as_mut().filter(|d| d.key.tab == id) {
                        if d.submitting {
                            self.numbering_dialog = None;
                        } else {
                            d.stale = true;
                        }
                    }
                    if self
                        .overlay_dialog
                        .as_ref()
                        .is_some_and(|d| d.key.tab == id)
                    {
                        if self.overlay_dialog.as_ref().is_some_and(|d| d.submitting) {
                            self.overlay_dialog = None;
                        } else if let Some(d) = self.overlay_dialog.as_mut() {
                            d.stale = true;
                        }
                    }
                    if self.vector_dialog.as_ref().is_some_and(|d| d.key.tab == id) {
                        if self.vector_dialog.as_ref().is_some_and(|d| d.submitting) {
                            self.vector_dialog = None;
                        } else if let Some(d) = self.vector_dialog.as_mut() {
                            d.stale = true;
                        }
                    }
                    if self.pages_dialog.as_ref().is_some_and(|dialog| {
                        matches!(dialog.mode, pages::Mode::Delete | pages::Mode::Duplicate)
                            && dialog.tab == id
                            && dialog.submitting
                    }) {
                        self.pages_dialog = None;
                    }
                    let save_cancelled = self
                        .pending_saves
                        .get(&id)
                        .is_some_and(|pending| pending.submitting);
                    if save_cancelled {
                        self.pending_saves.remove(&id);
                    }
                    if self
                        .metadata_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.key.tab == id)
                    {
                        if self
                            .metadata_dialog
                            .as_ref()
                            .is_some_and(|dialog| dialog.submitting)
                        {
                            self.metadata_dialog = None;
                        } else if let Some(dialog) = self.metadata_dialog.as_mut() {
                            dialog.stale = true;
                        }
                    }
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        let before = (tab.status.revision, tab.status.info.page_count);
                        tab.update(status);
                        if let Some(page) = selected_page {
                            tab.set_page(page);
                        }
                        tab.error = None;
                        self.grid_updated(id, before.0, before.1);
                    }
                    self.message = if save_cancelled {
                        "Save given up. The document keeps its unsaved changes."
                    } else {
                        "Change applied."
                    }
                    .into();
                }
                Event::Saved { id, path, status } => {
                    self.pending_saves.remove(&id);
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        tab.update(status);
                        tab.path = path.clone();
                        tab.error = None;
                    }
                    self.settings.remember(&path);
                    self.save_settings();
                    self.message = "Saved, and read back without errors.".into();
                    if self.close_after_save.take() == Some(id) {
                        self.close_target = None;
                        self.send(Command::Close(id), "Closing saved PDF…");
                    }
                }
                Event::Rendered {
                    key,
                    image,
                    backdrop,
                } => {
                    if self
                        .tabs
                        .iter()
                        .any(|tab| tab.id == key.tab && tab.accepts(key))
                    {
                        let texture = context.load_texture(
                            format!("pdf-{}-{}", key.tab, key.page),
                            egui::ColorImage::from_rgba_unmultiplied(
                                [image.width as usize, image.height as usize],
                                &image.rgba,
                            ),
                            egui::TextureOptions::LINEAR,
                        );
                        self.pages.insert(key, Some(texture), None);
                        self.pages.set_backdrop(key, backdrop);
                    }
                }
                Event::Guide { key, guide } => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                    {
                        tab.set_guide(key.revision, Ok(guide));
                    }
                }
                Event::Layout { key, layout } => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                    {
                        tab.set_layout(key.page, Ok(layout.into()));
                    }
                }
                Event::Thumbnail { key, image } => {
                    if self.thumbnail_is_current(key) && self.visible_thumbnails.contains(&key) {
                        let texture = context.load_texture(
                            format!("thumbnail-{}-{}-{}", key.tab, key.revision, key.page),
                            egui::ColorImage::from_rgba_unmultiplied(
                                [image.width as usize, image.height as usize],
                                &image.rgba,
                            ),
                            egui::TextureOptions::LINEAR,
                        );
                        self.thumbnails.insert(key, Some(texture), None);
                    }
                }
                Event::Text(text) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.text_key() == text.key) {
                        tab.text = Some(text);
                        tab.text_error = None;
                    }
                }
                Event::Metadata { key, values } => {
                    self.accept_metadata(key, values);
                }
                Event::Forms {
                    key,
                    fields,
                    choices,
                } => self.accept_forms(key, fields, choices),
                Event::Searched {
                    key,
                    page,
                    hit,
                    text_truncated,
                } => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                        && tab.search.accept(
                            key,
                            page,
                            hit,
                            text_truncated,
                            tab.status.info.page_count,
                        )
                    {
                        self.message = tab.search.completion_message();
                    }
                }
                Event::Closed(id) => {
                    if self
                        .numbering_dialog
                        .as_ref()
                        .is_some_and(|d| d.key.tab == id)
                    {
                        self.numbering_dialog = None;
                    }
                    if self
                        .redaction_dialog
                        .as_ref()
                        .is_some_and(|d| d.source == id)
                    {
                        self.redaction_dialog = None;
                    }
                    if self.areas_dialog.as_ref().is_some_and(|d| d.tab == id) {
                        self.areas_dialog = None;
                    }
                    if self.ocr_dialog.as_ref().is_some_and(|d| d.tab == id) {
                        self.ocr_dialog = None;
                    }
                    if self
                        .vector_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.key.tab == id)
                    {
                        self.vector_dialog = None;
                    }
                    if self
                        .notes_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.key.tab == id)
                    {
                        self.notes_dialog = None;
                    }
                    if self
                        .password_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.related_to(id))
                    {
                        self.cancel_password();
                    }
                    if self
                        .image_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.key.tab == id)
                    {
                        self.image_dialog = None;
                    }
                    self.pending_saves.remove(&id);
                    self.text_closed(id);
                    self.tabs.retain(|tab| tab.id != id);
                    if self.active == Some(id) {
                        self.active = self.tabs.last().map(|tab| tab.id);
                    }
                    self.message = "".into();
                }
                Event::Error { id, task, message } => {
                    if task.is_none()
                        && self
                            .split_dialog
                            .as_ref()
                            .is_some_and(|dialog| dialog.source == id && dialog.expected.is_some())
                    {
                        if let Some(dialog) = self.split_dialog.as_mut() {
                            dialog.expected = None;
                            dialog.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }

                    if self.notes_dialog.as_ref().is_some_and(|dialog| {
                        dialog.key.tab == id
                            && (dialog.submitting
                                || matches!(task,Some(TaskKey::Notes(key)) if key==dialog.key))
                    }) {
                        if let Some(dialog) = self.notes_dialog.as_mut() {
                            dialog.submitting = false;
                            dialog.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }

                    if task.is_none() && self.password_error(id, &message) {
                        continue;
                    }
                    if task.is_none()
                        && self
                            .pending_open
                            .as_ref()
                            .is_some_and(|opening| opening.id == id)
                    {
                        self.pending_open = None;
                    }
                    if task.is_none()
                        && self.merge_dialog.as_ref().is_some_and(|dialog| {
                            dialog.expected_id.is_some()
                                && (dialog.source == id || dialog.expected_id == Some(id))
                        })
                    {
                        if let Some(dialog) = self.merge_dialog.as_mut() {
                            dialog.expected_id = None;
                            dialog.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }
                    if task.is_none()
                        && self.redaction_dialog.as_ref().is_some_and(|d| {
                            d.expected_id.is_some() && (d.source == id || d.expected_id == Some(id))
                        })
                    {
                        if let Some(d) = self.redaction_dialog.as_mut() {
                            d.expected_id = None;
                            d.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }
                    if task.is_none()
                        && let Some(dialog) = self
                            .shrink_dialog
                            .as_mut()
                            .filter(|dialog| dialog.waiting && dialog.tab == id)
                    {
                        dialog.waiting = false;
                        dialog.error = Some(message.clone());
                        self.message = message;
                        continue;
                    }
                    if task.is_none()
                        && self.sanitize_dialog.as_ref().is_some_and(|dialog| {
                            dialog.expected_id.is_some()
                                && (dialog.source == id || dialog.expected_id == Some(id))
                        })
                    {
                        if let Some(dialog) = self.sanitize_dialog.as_mut() {
                            dialog.expected_id = None;
                            dialog.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }
                    if task.is_none()
                        && self.pages_dialog.as_ref().is_some_and(|dialog| {
                            dialog.submitting
                                && (dialog.tab == id || dialog.expected_id == Some(id))
                        })
                    {
                        if let Some(dialog) = self.pages_dialog.as_mut() {
                            dialog.submitting = false;
                            dialog.error = Some(message.clone());
                        }
                        self.message = message;
                        continue;
                    }
                    if task.is_none()
                        && (self.export_refused(id, &message)
                            || self.protection_refused(id, &message)
                            || self.areas_refused(id, &message)
                            || self.ocr_refused(id, &message))
                    {
                        continue;
                    }
                    if task.is_none() && self.grid_refused(id, &message) {
                        continue;
                    }
                    if let Some(pending) = self.pending_saves.get_mut(&id) {
                        pending.submitting = false;
                        pending.message = message.clone();
                    }
                    if id == 0 {
                        self.recovery.pending = None;
                        self.recovery.error = Some(message.clone());
                        self.discard_quit = false;
                        self.message = message;
                        continue;
                    }
                    if task.is_none() {
                        self.discard_quit = false;
                    }
                    if let Some(TaskKey::PageText(id)) = task {
                        self.text_refused(id, &message);
                        continue;
                    }
                    if let Some(TaskKey::Blocks(key)) = task {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                        {
                            tab.set_blocks(key.page, Err(message));
                        }
                        continue;
                    }
                    if let Some(TaskKey::Overlay(key)) = task {
                        if let Some(d) = self.vector_dialog.as_mut().filter(|d| d.key == key) {
                            d.error = Some(message.clone());
                            d.submitting = false;
                        }
                        if let Some(dialog) = self
                            .image_dialog
                            .as_mut()
                            .filter(|dialog| dialog.key == key)
                        {
                            self.message = message.clone();
                            dialog.error = Some(message.clone());
                            dialog.submitting = false;
                        }
                        if let Some(d) = self.numbering_dialog.as_mut().filter(|d| d.key == key) {
                            d.error = Some(message.clone());
                            d.submitting = false;
                        }
                        if let Some(d) = self.overlay_dialog.as_mut().filter(|d| d.key == key) {
                            d.error = Some(message);
                            d.submitting = false;
                        }
                        continue;
                    }
                    if let Some(TaskKey::Forms(key)) = task {
                        if let Some(dialog) = self
                            .forms_dialog
                            .as_mut()
                            .filter(|dialog| dialog.key == key)
                        {
                            dialog.error = Some(message);
                            dialog.submitting = false;
                        }
                        continue;
                    }
                    if let Some(TaskKey::Metadata(key)) = task {
                        if let Some(dialog) = self
                            .metadata_dialog
                            .as_mut()
                            .filter(|dialog| dialog.key == key)
                        {
                            dialog.error = Some(message);
                            dialog.submitting = false;
                        }
                        continue;
                    }
                    if let Some(TaskKey::Thumbnail(key)) = task {
                        if self.thumbnail_is_current(key) {
                            self.thumbnails.insert(key, None, Some(message));
                        }
                        continue;
                    }
                    if let Some(TaskKey::Render(key)) = task {
                        if self
                            .tabs
                            .iter()
                            .any(|tab| tab.id == key.tab && tab.accepts(key))
                        {
                            self.pages.insert(key, None, Some(message));
                        }
                        continue;
                    }
                    if let Some(TaskKey::Guide(key)) = task {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                        {
                            tab.set_guide(key.revision, Err(message));
                        }
                        continue;
                    }
                    if let Some(TaskKey::Layout(key)) = task {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.id == key.tab && tab.status.revision == key.revision)
                        {
                            tab.set_layout(key.page, Err(message));
                        }
                        continue;
                    }
                    self.close_after_save = None;
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        match task {
                            Some(TaskKey::Text(key)) if tab.text_key() == key => {
                                tab.text_error = Some(message);
                            }
                            Some(TaskKey::Search(key)) if tab.search.key == Some(key) => {
                                tab.search.running = false;
                                tab.search.error = Some(message);
                            }
                            None => {
                                tab.error = Some(message.clone());
                                self.message = message;
                            }
                            _ => {}
                        }
                    } else {
                        self.message = message;
                    }
                }
            }
        }
        let tabs = &self.tabs;
        self.thumbnails.retain(|key| {
            tabs.iter().any(|tab| {
                tab.id == key.tab
                    && tab.status.revision == key.revision
                    && tab.device_ratio.to_bits() == key.device_ratio_bits
            })
        });
        // An edited page keeps its old preview until the new one is ready.
        self.pages
            .retain(|key| tabs.iter().any(|tab| tab.id == key.tab));
        self.view_frames
            .retain(|id, _| tabs.iter().any(|tab| tab.id == *id));
        self.continue_discard_quit(context);
        self.schedule(context);
    }

    fn thumbnail_is_current(&self, key: crate::thumbnails::ThumbnailKey) -> bool {
        self.tabs.iter().any(|tab| {
            tab.id == key.tab
                && tab.status.revision == key.revision
                && tab.device_ratio.to_bits() == key.device_ratio_bits
                && key.page < tab.status.info.page_count
        })
    }

    /// Tell the viewer everything the current frame would like to show.
    fn schedule(&mut self, context: &egui::Context) {
        let now = context.input(|input| input.time);
        if let Some(tab) = self.selected_mut()
            && std::mem::take(&mut tab.zoomed)
        {
            self.zoom_settles = Some(now + ZOOM_SETTLE_SECONDS);
        }
        let zooming = self.zoom_settles.is_some_and(|end| end > now);
        if let Some(end) = self.zoom_settles.filter(|_| zooming) {
            context.request_repaint_after_secs((end - now) as f32);
        } else {
            self.zoom_settles = None;
        }
        let jobs = self.wanted_views(zooming);
        self.worker.view(jobs);
    }

    fn wanted_views(&self, zooming: bool) -> Vec<Job> {
        let Some(tab) = self.selected() else {
            return vec![];
        };
        let mut jobs = Vec::new();
        let count = tab.status.info.page_count;
        if self.grid_tab().is_some() {
            jobs.extend(
                self.visible_thumbnails
                    .iter()
                    .copied()
                    .filter(|key| {
                        self.thumbnail_is_current(*key) && !self.thumbnails.contains(*key)
                    })
                    .map(Job::Thumbnail),
            );
            return jobs;
        }
        let mut visible = vec![tab.page];
        visible.extend(
            self.visible_pages
                .iter()
                .copied()
                .filter(|page| *page != tab.page && *page < count),
        );
        let render = |jobs: &mut Vec<Job>, page: usize| {
            if let Ok(key) = tab.page_key(page)
                && !self.pages.contains(key)
                && !(zooming && self.stand_in(tab, page).is_some())
            {
                jobs.push(Job::Render(key));
            }
        };
        for page in &visible {
            render(&mut jobs, *page);
        }
        if (self.show_page_text || (self.show_sidebar && self.sidebar_mode == SidebarMode::Text))
            && tab.text.is_none()
            && tab.text_error.is_none()
        {
            jobs.push(Job::Text(tab.text_key()));
        }
        for page in &visible {
            if tab.layout(*page).is_none() {
                jobs.push(Job::Layout(crate::state::TextKey {
                    page: *page,
                    ..tab.text_key()
                }));
            }
        }
        if self.text_tool.is_some() {
            for page in &visible {
                if tab.blocks(*page).is_none() {
                    jobs.push(Job::Blocks(crate::state::TextKey {
                        page: *page,
                        ..tab.text_key()
                    }));
                }
            }
        }
        if tab.current_guide().is_none() {
            jobs.push(Job::Guide(crate::state::TextKey {
                page: 0,
                ..tab.text_key()
            }));
        }
        if tab.search.running
            && let Some(key) = tab.search.key
        {
            jobs.push(Job::Search {
                key,
                page: tab.search.next_page,
                query: tab.search.query.clone(),
                match_case: tab.search.query_case,
            });
        }
        if self.show_sidebar && self.sidebar_mode == SidebarMode::Pages {
            jobs.extend(
                self.visible_thumbnails
                    .iter()
                    .copied()
                    .filter(|key| {
                        Some(key.tab) == self.active
                            && self.thumbnail_is_current(*key)
                            && !self.thumbnails.contains(*key)
                    })
                    .map(Job::Thumbnail),
            );
        }
        // Prepare the neighbours last, so scrolling onto them is immediate.
        if !zooming {
            let first = visible.iter().min().copied().unwrap_or(tab.page);
            let last = visible.iter().max().copied().unwrap_or(tab.page);
            for page in [Some(last + 1), first.checked_sub(1)].into_iter().flatten() {
                if page < count {
                    render(&mut jobs, page);
                }
            }
        }
        jobs
    }

    fn open(&mut self) {
        if self.busy || self.tabs.len() >= 16 || self.password_dialog.is_some() {
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .pick_file()
        {
            self.begin_open(path);
        }
    }

    fn sync_display_ratio(&mut self, ratio: f32) {
        for tab in &mut self.tabs {
            tab.set_device_ratio(ratio);
        }
    }

    fn import_images(&mut self) {
        if self.busy || self.tabs.len() >= crate::worker::MAX_TABS {
            return;
        }
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("PNG / JPEG images", &["png", "jpg", "jpeg"])
            .pick_files()
        {
            self.start_image_conversion(paths);
        }
    }

    fn start_image_conversion(&mut self, paths: Vec<std::path::PathBuf>) -> bool {
        if self.busy || self.tabs.len() >= crate::worker::MAX_TABS || paths.is_empty() {
            return false;
        }
        if paths.len() > pdf_core::MAX_PAGES {
            self.message = "Choose at most 20,000 images.".into();
            return false;
        }
        let id = self.next_id;
        let Some(next) = id.checked_add(1) else {
            self.message = "Save your work and restart the app to open more documents.".into();
            return false;
        };
        if self.send(
            Command::Images { id, paths },
            "Making a PDF from the images…",
        ) {
            self.next_id = next;
            true
        } else {
            false
        }
    }

    fn save_as(&mut self, id: u64, close_after: bool) {
        if self.busy {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id && tab.editable()) else {
            return;
        };
        let stem = tab.path.file_stem().map_or_else(
            || "document".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mut dialog = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name(format!("{stem}-edited.pdf"));
        if let Some(parent) = tab.path.parent() {
            dialog = dialog.set_directory(parent);
        }
        if let Some(path) = dialog.save_file()
            && self.send(Command::Save { id, path }, "Saving and checking the file…")
            && close_after
        {
            self.close_after_save = Some(id);
        }
    }

    fn has_page_content_dialog(&self) -> bool {
        self.numbering_dialog.is_some()
            || self.overlay_dialog.is_some()
            || self.vector_dialog.is_some()
            || self.image_dialog.is_some()
            || self.text_tool.is_some()
    }
    /// Escape leaves a tool that holds no draft and is not at work.
    fn can_leave_tool(&self, context: &egui::Context) -> bool {
        self.tool_open()
            && !self.busy
            && !self.active.is_some_and(|id| self.has_tab_draft(id))
            && !self.text_selected()
            && !self.palette_open
            && !egui::Popup::is_any_open(context)
            && context.input(|input| input.key_pressed(egui::Key::Escape))
    }

    fn leave_tool(&mut self) {
        self.organizer_dialog = None;
        self.metadata_dialog = None;
        self.notes_dialog = None;
        self.numbering_dialog = None;
        self.text_tool = None;
        self.forms_dialog = None;
        self.pages_dialog = None;
        self.sanitize_dialog = None;
        self.shrink_dialog = None;
        self.shrink_again = None;
        self.export_dialog = None;
        self.protect_dialog = None;
        self.redaction_dialog = None;
        self.areas_dialog = None;
        self.ocr_dialog = None;
        self.merge_dialog = None;
        self.split_dialog = None;
        self.overlay_dialog = None;
        self.vector_dialog = None;
        self.image_dialog = None;
    }

    fn has_tab_draft(&self, id: u64) -> bool {
        self.numbering_dialog
            .as_ref()
            .is_some_and(|d| d.key.tab == id && d.has_changes())
            || self
                .redaction_dialog
                .as_ref()
                .is_some_and(|d| d.source == id && d.has_changes())
            || self
                .areas_dialog
                .as_ref()
                .is_some_and(|d| d.tab == id && d.has_changes())
            || self
                .vector_dialog
                .as_ref()
                .is_some_and(|d| d.key.tab == id && d.has_changes())
            || self
                .text_tool
                .as_ref()
                .is_some_and(|tool| tool.has_changes(id))
            || self
                .image_dialog
                .as_ref()
                .is_some_and(|d| d.key.tab == id && d.has_changes())
            || self
                .metadata_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.tab == id && dialog.has_changes())
            || self
                .metadata_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.tab == id && dialog.has_changes())
            || self
                .forms_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.tab == id && dialog.has_changes())
            || self
                .overlay_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.tab == id && dialog.has_changes())
            || self
                .notes_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.key.tab == id && dialog.has_changes())
    }

    fn request_close(&mut self, id: u64) {
        if self.busy {
            return;
        }
        if self.tabs.iter().any(|tab| tab.id == id && tab.status.dirty) || self.has_tab_draft(id) {
            self.close_target = Some(CloseTarget::Tab(id));
        } else {
            self.send(Command::Close(id), "Closing PDF…");
        }
    }

    fn needs_exit_guard(&self) -> bool {
        !self.allow_exit
            && (self.busy
                || self
                    .redaction_dialog
                    .as_ref()
                    .is_some_and(redaction::Dialog::has_changes)
                || self
                    .areas_dialog
                    .as_ref()
                    .is_some_and(areas::Dialog::has_changes)
                || self
                    .vector_dialog
                    .as_ref()
                    .is_some_and(vector::Dialog::has_changes)
                || self
                    .text_tool
                    .as_ref()
                    .is_some_and(text_tool::Tool::has_any_changes)
                || self
                    .numbering_dialog
                    .as_ref()
                    .is_some_and(numbering::Dialog::has_changes)
                || !self.pending_saves.is_empty()
                || self.tabs.iter().any(|tab| tab.status.dirty)
                || self
                    .notes_dialog
                    .as_ref()
                    .is_some_and(notes::Dialog::has_changes)
                || self
                    .metadata_dialog
                    .as_ref()
                    .is_some_and(metadata::Dialog::has_changes)
                || self
                    .forms_dialog
                    .as_ref()
                    .is_some_and(forms::Dialog::has_changes)
                || self
                    .image_dialog
                    .as_ref()
                    .is_some_and(image_overlay::Dialog::has_changes)
                || self
                    .overlay_dialog
                    .as_ref()
                    .is_some_and(text_overlay::Dialog::has_changes))
    }

    fn request_exit(&mut self, context: &egui::Context) {
        if !self.busy {
            self.cancel_password();
        }
        if self.needs_exit_guard() {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_target = Some(CloseTarget::Exit);
            self.palette_open = false;
        } else {
            self.allow_exit = true;
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn perform(&mut self, action: Action, context: &egui::Context) {
        if !self.text_allows(action) || self.grid_action(action) {
            return;
        }
        match action {
            Action::Open => self.open(),
            Action::Images => self.import_images(),
            Action::Save => {
                if let Some(id) = self.active {
                    self.save_as(id, false);
                }
            }
            Action::Close => {
                if let Some(id) = self.active {
                    self.request_close(id);
                }
            }
            Action::Previous => {
                let step = self.page_step();
                if let Some(tab) = self.selected_mut() {
                    tab.set_page(tab.page.saturating_sub(step));
                }
            }
            Action::Next => {
                let step = self.page_step();
                if let Some(tab) = self.selected_mut() {
                    let last = tab.status.info.page_count.saturating_sub(1);
                    tab.set_page((tab.page + step).min(last));
                }
            }
            Action::Page(page) => {
                if let Some(tab) = self.selected_mut() {
                    tab.set_page(page);
                }
            }
            Action::Zoom(scale) => {
                if let Some(tab) = self.selected_mut() {
                    tab.set_scale(scale);
                }
            }
            Action::LastPage => {
                if let Some(tab) = self.selected_mut() {
                    tab.set_page(tab.status.info.page_count.saturating_sub(1));
                }
            }
            Action::ZoomBy(factor) => {
                if let Some(tab) = self.selected_mut() {
                    tab.set_scale(tab.scale * factor);
                }
            }
            Action::NextTab => {
                let position = self.tabs.iter().position(|tab| Some(tab.id) == self.active);
                if let Some(position) = position {
                    self.active = Some(self.tabs[(position + 1) % self.tabs.len()].id);
                }
            }
            Action::Fullscreen => {
                let full = context.input(|input| input.viewport().fullscreen.unwrap_or(false));
                context.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
            }
            Action::Shortcuts => self.shortcuts_open = !self.shortcuts_open,
            Action::Fit(_) | Action::View(_) | Action::Scroll(_) => self.change_view(action),
            Action::Rotate(degrees) => {
                if let Some(tab) = self.selected().filter(|tab| tab.editable()) {
                    self.send(
                        Command::Edit {
                            id: tab.id,
                            edit: Edit::Rotate(tab.page as u32 + 1, degrees),
                        },
                        "Rotating the page…",
                    );
                }
            }
            Action::Move(earlier) => {
                if let Some(tab) = self.selected().filter(|tab| tab.editable()) {
                    self.send(
                        Command::Edit {
                            id: tab.id,
                            edit: Edit::Move {
                                page: tab.page as u32 + 1,
                                earlier,
                            },
                        },
                        "Moving page…",
                    );
                }
            }
            Action::Reverse => {
                if let Some(tab) = self.selected().filter(|tab| tab.editable()) {
                    self.send(
                        Command::Edit {
                            id: tab.id,
                            edit: Edit::Reverse {
                                page: tab.page as u32 + 1,
                            },
                        },
                        "Reversing page order…",
                    );
                }
            }
            Action::InsertBlank => self.open_organizer_dialog(false),
            Action::Crop => self.open_organizer_dialog(true),
            Action::Metadata => self.open_metadata(),
            Action::Notes => self.open_notes(),
            Action::Mark(kind) => self.mark(kind),
            Action::Forms => self.open_forms(),
            Action::NumberPages => self.open_numbering(),
            Action::Watermark => self.open_watermark(),
            Action::Flatten(forms) => {
                if let Some(tab) = self.selected().filter(|tab| tab.editable()) {
                    let edit = Edit::Flatten {
                        revision: tab.status.revision,
                        what: pdf_core::Flatten {
                            forms,
                            marks: !forms,
                        },
                    };
                    self.send(Command::Edit { id: tab.id, edit }, "Flattening…");
                }
            }
            Action::TextOverlay => self.open_text_overlay(),
            Action::VectorOverlay => self.open_vector(),
            Action::ImageOverlay => self.open_image_overlay(),
            Action::ContentText => self.open_text_tool(),
            Action::VisualSignature => self.open_visual_signature(),
            Action::TypedSignature => self.open_typed_signature(),
            Action::ImageSignature => self.open_image_signature(),
            Action::ReplaceImage => self.open_image_replacement(),
            Action::Undo => {
                if let Some(tab) = self.selected().filter(|tab| tab.status.can_undo) {
                    self.send(
                        Command::Edit {
                            id: tab.id,
                            edit: Edit::Undo,
                        },
                        "Undoing…",
                    );
                }
            }
            Action::Redo => {
                if let Some(tab) = self.selected().filter(|tab| tab.status.can_redo) {
                    self.send(
                        Command::Edit {
                            id: tab.id,
                            edit: Edit::Redo,
                        },
                        "Redoing…",
                    );
                }
            }
            Action::Search => {
                self.show_sidebar = true;
                self.sidebar_mode = SidebarMode::Search;
                self.search_focus = true;
            }
            Action::Bookmarks | Action::Comments => {
                self.show_sidebar = true;
                self.sidebar_mode = if matches!(action, Action::Bookmarks) {
                    SidebarMode::Bookmarks
                } else {
                    SidebarMode::Comments
                };
            }
            Action::PageText => {
                self.show_sidebar = true;
                self.sidebar_mode = SidebarMode::Text;
                self.show_page_text = true;
            }
            Action::Palette => {
                self.palette_open = !self.palette_open;
                self.palette_query.clear();
                self.palette_focus = self.palette_open;
            }
            Action::ToggleSidebar => {
                self.show_sidebar = !self.show_sidebar;
                self.settings.sidebar = self.show_sidebar;
                self.save_settings();
            }
            Action::ToggleInspector => {
                self.show_inspector = !self.show_inspector;
                self.settings.inspector = self.show_inspector;
                self.save_settings();
            }
            Action::Theme => {
                self.settings.dark = !context.global_style().visuals.dark_mode;
                crate::style::configure(context, self.settings.dark);
                self.save_settings();
            }
            Action::Quit => self.request_exit(context),
            Action::Recovery => self.open_recovery(),
            Action::Arrange => self.toggle_grid(),
            Action::ExtractPages => self.open_page_ranges(pages::Mode::Extract),
            Action::DeletePages => self.open_page_ranges(pages::Mode::Delete),
            Action::DuplicatePages => self.open_page_ranges(pages::Mode::Duplicate),
            Action::Sanitize => self.open_sanitization(),
            Action::Shrink => self.open_shrinking(),
            Action::Export => self.open_export(),
            Action::Protect => self.open_protection(),
            Action::Unprotect => self.remove_password(),
            Action::Redact => self.open_areas(),
            Action::ReadScans => self.open_ocr(),
            Action::RedactText => self.open_redaction(),
            Action::RedactImages => self.open_image_redaction(),
            Action::Split => self.open_split(),
            Action::Merge => self.open_merge(),
        }
    }
}

impl eframe::App for EditorApp {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.show_initial_window(context);
        self.poll(context);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        self.sync_display_ratio(context.pixels_per_point());
        if context.input(|input| input.viewport().close_requested()) && !self.allow_exit {
            self.request_exit(&context);
        }
        // Only questions that must be answered first block the document.
        let blocked = self.close_target.is_some()
            || self.recovery.open
            || self.password_dialog.is_some()
            || !self.pending_saves.is_empty();
        if !blocked && !self.locked() {
            self.grid_keys(&context);
            self.shortcuts(&context);
            self.selection_keys(&context);
        } else if context
            .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Q))
        {
            self.request_exit(&context);
        }
        let leave_tool = !blocked && self.can_leave_tool(&context);
        ui.scope(|ui| {
            if blocked || self.palette_open || self.shortcuts_open {
                // The dimmed backdrop already sets the page back; fading it too would hide it.
                ui.visuals_mut().disabled_alpha = 1.0;
                ui.disable();
            }
            self.workstation(ui);
        });
        self.command_palette(&context);
        self.shortcuts_window(&context);
        self.dropped_files(&context);
        self.open_queued();
        self.continue_task(&context);
        self.notices(&context);
        self.close_dialog(&context);
        self.organizer_dialog_ui(&context);
        self.metadata_dialog_ui(&context);
        self.forms_dialog_ui(&context);
        self.numbering_dialog_ui(&context);
        self.text_overlay_dialog(&context);
        self.vector_dialog_ui(&context);
        self.image_overlay_dialog(&context);
        self.text_tool_ui(&context);
        self.recovery_dialog(&context);
        self.pending_save_dialog(&context);
        self.page_ranges_dialog(&context);
        self.sanitization_dialog(&context);
        self.shrink_dialog_ui(&context);
        self.export_dialog_ui(&context);
        self.protection_dialog_ui(&context);
        self.areas_dialog_ui(&context);
        self.ocr_dialog_ui(&context);
        self.redaction_dialog_ui(&context);
        self.split_dialog_ui(&context);
        self.notes_dialog_ui(&context);
        self.merge_dialog(&context);
        self.password_dialog_ui(&context);
        if leave_tool {
            self.leave_tool();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DocumentStatus;
    use pdf_core::DocumentInfo;
    fn app() -> EditorApp {
        EditorApp::new(&eframe::CreationContext::_new_kittest(
            egui::Context::default(),
        ))
    }
    #[test]
    fn dirty_tab_close_and_exit_require_a_decision() {
        let mut app = app();
        app.tabs.push(Tab::new(
            1,
            "original.pdf".into(),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 1,
                    object_count: 5,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: vec![],
                },
                revision: 1,
                dirty: true,
                can_undo: true,
                can_redo: false,
            },
        ));
        app.request_close(1);
        assert_eq!(app.close_target, Some(CloseTarget::Tab(1)));
        assert_eq!(app.tabs.len(), 1);
        assert!(app.needs_exit_guard());
        app.tabs[0].status.dirty = false;
        assert!(!app.needs_exit_guard());
    }
    #[test]
    fn in_flight_operation_prevents_exit_until_completed() {
        let mut app = app();
        app.busy = true;
        assert!(app.needs_exit_guard());
        app.busy = false;
        assert!(!app.needs_exit_guard());
        app.busy = true;
        app.allow_exit = true;
        assert!(!app.needs_exit_guard());
    }

    #[test]
    fn image_conversion_ui_adds_real_unsaved_preview_without_replacing_existing_work() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        let previous = Tab::new(
            9,
            "previous.pdf".into(),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 1,
                    object_count: 5,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: vec![],
                },
                revision: 3,
                dirty: true,
                can_undo: true,
                can_redo: false,
            },
        );
        app.tabs.push(previous);
        app.active = Some(9);
        let directory = tempfile::tempdir().expect("directory");
        let image = directory.path().join("red.png");
        std::fs::write(&image, crate::worker::TEST_RED_PNG).expect("fixture");
        assert!(app.start_image_conversion(vec![image]));
        // Actual bounded child work may contend with the parallel suite. Wait for
        // its production deadline plus event-delivery grace, not host speed.
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs(pdf_worker::CPU_SECONDS + 5);
        while (app.busy || app.tabs.len() < 2 || app.page_preview(&app.tabs[1]).is_none())
            && std::time::Instant::now() < deadline
        {
            app.poll(&context.egui_ctx);
            std::thread::yield_now();
        }
        assert!(!app.busy);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.tabs[0].status.revision, 3);
        assert!(app.tabs[0].status.dirty);
        let generated = app.tabs.last().expect("new tab");
        assert!(generated.status.dirty);
        assert_eq!(generated.status.info.page_count, 1);
        assert_eq!(
            app.page_preview(generated).expect("real preview").size(),
            [3, 3],
            "pages are never smaller than PDF readers accept"
        );
        assert_eq!(app.active, Some(generated.id));
        assert_eq!(
            std::fs::read_dir(directory.path()).expect("files").count(),
            1
        );
        let id = generated.id;
        app.request_close(id);
        assert_eq!(app.close_target, Some(CloseTarget::Tab(id)));
    }

    #[test]
    fn failed_image_conversion_and_ui_capacity_guards_leave_tabs_and_selection_intact() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        let directory = tempfile::tempdir().expect("directory");
        let invalid = directory.path().join("invalid.png");
        std::fs::write(&invalid, b"not an image").expect("invalid fixture");
        let status = || DocumentStatus {
            info: DocumentInfo {
                version: "1.7".into(),
                page_count: 1,
                object_count: 5,
                encrypted: false,
                signature_fields: 0,
                repaired: false,
                pages: vec![],
            },
            revision: 2,
            dirty: true,
            can_undo: true,
            can_redo: false,
        };
        let previous = Tab::new(9, "previous.pdf".into(), status());
        app.tabs.push(previous);
        app.active = Some(9);
        assert!(!app.start_image_conversion(vec![]));
        assert!(app.start_image_conversion(vec![invalid.clone()]));
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs(pdf_worker::CPU_SECONDS + 5);
        while app.busy && std::time::Instant::now() < deadline {
            app.poll(&context.egui_ctx);
            std::thread::yield_now();
        }
        assert!(!app.busy);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active, Some(9));
        assert!(app.tabs[0].status.dirty);
        assert!(app.message.contains("PNG and JPEG"));
        for id in 10..25 {
            app.tabs.push(Tab::new(id, "other.pdf".into(), status()));
        }
        assert_eq!(app.tabs.len(), crate::worker::MAX_TABS);
        let next_id = app.next_id;
        assert!(!app.start_image_conversion(vec![invalid]));
        assert_eq!(app.next_id, next_id);
        assert_eq!(app.active, Some(9));
        assert!(!app.busy);
    }

    #[test]
    fn initial_logic_shows_hidden_window_once_without_reopening_it_later() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        let first = context
            .egui_ctx
            .run_logic(&Default::default(), |ctx| app.show_initial_window(ctx));
        let commands = &first.viewport_commands[&egui::ViewportId::ROOT];
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Visible(true)))
        );
        let later = context
            .egui_ctx
            .run_logic(&Default::default(), |ctx| app.show_initial_window(ctx));
        assert!(
            !later
                .viewport_commands
                .values()
                .flatten()
                .any(|command| matches!(command, egui::ViewportCommand::Visible(true)))
        );
    }

    #[test]
    fn thousand_page_sidebar_requests_only_visible_pages_and_foreground_work_wins() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        app.tabs.push(Tab::new(
            1,
            "many.pdf".into(),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 1000,
                    object_count: 1002,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: (1..=1000)
                        .map(|number| pdf_core::PageInfo {
                            number,
                            media_box: [0.0, 0.0, 100.0, 80.0],
                            crop_box: [0.0, 0.0, 100.0, 80.0],
                            rotation: 0,
                        })
                        .collect(),
                },
                revision: 0,
                dirty: false,
                can_undo: false,
                can_redo: false,
            },
        ));
        app.active = Some(1);
        let mut output = context.egui_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(240.0, 480.0),
                )),
                ..Default::default()
            },
            |ui| app.sidebar(ui),
        );
        output.textures_delta.clear();
        assert!(!app.visible_thumbnails.is_empty());
        assert!(app.visible_thumbnails.len() <= crate::thumbnails::MAX_VISIBLE);
        assert!(app.visible_thumbnails.iter().all(|key| key.page < 10));
        let first = app.visible_thumbnails[0];
        app.tabs[0].search.draft = "PDF".into();
        app.tabs[0].search.start(1, 0);
        app.show_page_text = true;
        let jobs = app.wanted_views(false);
        let position = |matching: fn(&Job) -> bool| {
            jobs.iter()
                .position(matching)
                .expect("every visible need is requested")
        };
        let order = [
            position(|job| matches!(job, Job::Render(_))),
            position(|job| matches!(job, Job::Text(_))),
            position(|job| matches!(job, Job::Search { .. })),
            position(|job| matches!(job, Job::Thumbnail(_))),
        ];
        assert!(order.is_sorted(), "reading comes before decoration");
        assert!(matches!(jobs[order[3]], Job::Thumbnail(key) if key == first));
        assert!(
            jobs.len() < 32,
            "a long document asks for visible pages only"
        );
        app.tabs[0].set_device_ratio(2.0);
        assert!(!app.thumbnail_is_current(first));
        app.tabs[0].set_device_ratio(1.0);
        app.tabs[0].status.revision = 1;
        assert!(!app.thumbnail_is_current(first));
        app.tabs.clear();
        assert!(!app.thumbnail_is_current(first));
    }

    /// Drawing for ever drains batteries: with nothing happening, every tool must rest.
    #[test]
    fn the_window_rests_when_nothing_happens() {
        for action in [
            None,
            Some(Action::TextOverlay),
            Some(Action::VectorOverlay),
            Some(Action::ImageOverlay),
            Some(Action::Notes),
            Some(Action::NumberPages),
            Some(Action::Merge),
            Some(Action::Split),
            Some(Action::InsertBlank),
            Some(Action::Crop),
            Some(Action::DuplicatePages),
            Some(Action::Arrange),
            Some(Action::Sanitize),
            Some(Action::Shrink),
        ] {
            let creation = eframe::CreationContext::_new_kittest(egui::Context::default());
            crate::fonts::configure(&creation.egui_ctx);
            let mut app = EditorApp::new(&creation);
            app.tabs.push(Tab::new(
                1,
                "resting.pdf".into(),
                DocumentStatus {
                    info: DocumentInfo {
                        version: "1.7".into(),
                        page_count: 3,
                        object_count: 5,
                        encrypted: false,
                        signature_fields: 0,
                        repaired: false,
                        pages: (1..=3)
                            .map(|number| pdf_core::PageInfo {
                                number,
                                media_box: [0.0, 0.0, 612.0, 792.0],
                                crop_box: [0.0, 0.0, 612.0, 792.0],
                                rotation: 0,
                            })
                            .collect(),
                    },
                    revision: 0,
                    dirty: false,
                    can_undo: false,
                    can_redo: false,
                },
            ));
            app.active = Some(1);
            if let Some(action) = action {
                app.perform(action, &creation.egui_ctx);
            }
            // Requests sent to the worker are not answered here.
            app.busy = false;
            let mut frame = eframe::Frame::_new_kittest();
            let mut rests = false;
            // A blinking text cursor may wake the window twice a second.
            for step in 0..240 {
                let mut output = creation.egui_ctx.run_ui(
                    egui::RawInput {
                        time: Some(f64::from(step) / 20.0),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1400.0, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(&mut app, ui, &mut frame),
                );
                output.textures_delta.clear();
                rests = (step >= 216 && rests)
                    || output.viewport_output.values().all(|viewport| {
                        viewport.repaint_delay > std::time::Duration::from_millis(400)
                    });
            }
            assert!(
                rests,
                "{action:?} keeps drawing: {:?}",
                creation.egui_ctx.repaint_causes()
            );
        }
    }

    #[test]
    fn search_action_focuses_the_real_query_and_keeps_it_for_typing() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        app.tabs.push(Tab::new(
            1,
            "original.pdf".into(),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 1,
                    object_count: 5,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: vec![],
                },
                revision: 0,
                dirty: false,
                can_undo: false,
                can_redo: false,
            },
        ));
        app.active = Some(1);
        app.perform(Action::Search, &context.egui_ctx);
        assert!(app.show_sidebar);
        assert!(matches!(app.sidebar_mode, SidebarMode::Search));
        let mut output = context
            .egui_ctx
            .run_ui(Default::default(), |ui| app.sidebar(ui));
        output.textures_delta.clear();
        let focused = context.egui_ctx.memory(|memory| memory.focused());
        assert!(focused.is_some());
        assert!(!app.search_focus);
        let input = egui::RawInput {
            events: vec![egui::Event::Text("Café".into())],
            ..Default::default()
        };
        let mut output = context.egui_ctx.run_ui(input, |ui| app.sidebar(ui));
        output.textures_delta.clear();
        assert_eq!(app.tabs[0].search.draft, "Café");
        assert_eq!(context.egui_ctx.memory(|memory| memory.focused()), focused);
    }

    #[test]
    fn theme_command_toggles_the_actual_visuals_in_both_directions() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EditorApp::new(&context);
        assert!(!context.egui_ctx.global_style().visuals.dark_mode);
        app.perform(Action::Theme, &context.egui_ctx);
        assert!(context.egui_ctx.global_style().visuals.dark_mode);
        app.perform(Action::Theme, &context.egui_ctx);
        assert!(!context.egui_ctx.global_style().visuals.dark_mode);
    }

    #[test]
    fn quit_action_closes_clean_apps_and_guards_dirty_or_busy_apps() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut clean = EditorApp::new(&context);
        clean.perform(Action::Quit, &context.egui_ctx);
        assert!(clean.allow_exit);
        assert_eq!(clean.close_target, None);

        let mut busy = EditorApp::new(&context);
        busy.busy = true;
        busy.perform(Action::Quit, &context.egui_ctx);
        assert!(!busy.allow_exit);
        assert_eq!(busy.close_target, Some(CloseTarget::Exit));

        let mut dirty = EditorApp::new(&context);
        dirty.tabs.push(Tab::new(
            1,
            "original.pdf".into(),
            DocumentStatus {
                info: DocumentInfo {
                    version: "1.7".into(),
                    page_count: 1,
                    object_count: 5,
                    encrypted: false,
                    signature_fields: 0,
                    repaired: false,
                    pages: vec![],
                },
                revision: 1,
                dirty: true,
                can_undo: true,
                can_redo: false,
            },
        ));
        dirty.perform(Action::Quit, &context.egui_ctx);
        assert!(!dirty.allow_exit);
        assert_eq!(dirty.close_target, Some(CloseTarget::Exit));
        assert!(dirty.tabs[0].status.dirty);
    }
}
