use crate::search::{PageText, SearchHit, SearchKey};
use crate::state::{DocumentStatus, FormsReadKey, MetadataReadKey, RenderKey, TextKey};
use crate::thumbnails::ThumbnailKey;
use eframe::egui;
#[cfg(test)]
use pdf_core::PdfDocument;
use pdf_render::RenderedPage;
#[cfg(test)]
use pdf_worker::document::Operation;
use pdf_worker::journal::Journal;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};

const HISTORY_LIMIT: usize = 8;
const HISTORY_BYTES: usize = 256 * 1024 * 1024;
const SNAPSHOT_BYTES: usize = 512 * 1024 * 1024;
pub const MAX_TABS: usize = 16;

// Tiny noninterlaced RGB fixtures: a solid red 2×3 image and a solid blue 3×2 image.
#[cfg(test)]
pub(crate) const TEST_RED_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 3, 8, 2, 0,
    0, 0, 54, 136, 73, 214, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 68, 12,
    40, 20, 0, 68, 208, 5, 251, 164, 207, 222, 128, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
#[cfg(test)]
const TEST_BLUE_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0,
    0, 0, 18, 22, 241, 77, 0, 0, 0, 15, 73, 68, 65, 84, 120, 156, 99, 96, 96, 248, 15, 67, 48, 22,
    0, 53, 222, 5, 251, 226, 150, 96, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotesKey {
    pub tab: u64,
    pub revision: u64,
    pub page: u32,
    pub offset: u32,
    pub generation: u64,
}
pub enum Edit {
    /// Change text the page already shows.
    PageText {
        revision: u64,
        edit: pdf_core::PageTextEdit,
    },
    /// Store photos and scans with less detail.
    ShrinkPictures {
        revision: u64,
        options: pdf_convert::Shrink,
    },
    ReplaceText {
        revision: u64,
        request: pdf_core::TextReplacement,
    },
    ReplaceImage {
        key: FormsReadKey,
        selection: pdf_core::ImageSelection,
        image_file: PathBuf,
    },
    /// Highlight, underline or strike out words of a page.
    Markup {
        revision: u64,
        markup: pdf_core::Markup,
    },
    VectorOverlay {
        key: FormsReadKey,
        overlay: pdf_core::VectorOverlay,
    },
    ImageOverlay {
        key: FormsReadKey,
        overlay: pdf_core::ImageOverlay,
        image_file: PathBuf,
    },
    PageNumbers {
        key: FormsReadKey,
        numbering: pdf_core::PageNumbering,
        page: u32,
        font_file: PathBuf,
    },
    Watermark {
        key: FormsReadKey,
        watermark: pdf_core::Watermark,
        page: u32,
        font_file: PathBuf,
    },
    TextOverlay {
        key: FormsReadKey,
        overlay: pdf_core::TextOverlay,
        font_file: PathBuf,
    },
    Note {
        key: NotesKey,
        change: pdf_worker::document::NoteChange,
    },
    FillText {
        key: FormsReadKey,
        changes: Vec<pdf_core::TextChange>,
        buttons: Vec<pdf_core::ButtonChange>,
        choices: Vec<pdf_core::ChoiceChange>,
        page: u32,
        font_file: PathBuf,
    },
    FillButtons {
        key: FormsReadKey,
        changes: Vec<pdf_core::ButtonChange>,
        page: u32,
    },
    DuplicatePages {
        revision: u64,
        pages: Vec<u32>,
        page: u32,
    },
    DeletePages {
        revision: u64,
        pages: Vec<u32>,
        page: u32,
    },
    Rotate(u32, i64),
    RotatePages {
        revision: u64,
        pages: Vec<u32>,
        degrees: i64,
    },
    /// The complete new list of bookmarks.
    Bookmarks {
        revision: u64,
        bookmarks: Vec<pdf_core::Bookmark>,
    },
    /// Words over scanned pages, found by reading them.
    Words {
        revision: u64,
        layers: Vec<pdf_core::WordLayer>,
    },
    /// Fields or marks become page content.
    Flatten {
        revision: u64,
        what: pdf_core::Flatten,
    },
    /// All pages in their new order.
    Arrange {
        revision: u64,
        order: Vec<u32>,
        page: u32,
    },
    /// Every page of another PDF before the page at this position.
    InsertPages {
        revision: u64,
        path: PathBuf,
        position: u32,
    },
    Move {
        page: u32,
        earlier: bool,
    },
    Reverse {
        page: u32,
    },
    InsertBlank {
        position: u32,
        width: f32,
        height: f32,
    },
    Crop {
        page: u32,
        rectangle: [f32; 4],
    },
    Metadata {
        key: MetadataReadKey,
        changes: Vec<(pdf_core::MetadataKey, Option<String>)>,
    },
    Undo,
    Redo,
}

pub enum Command {
    RedactImages {
        key: FormsReadKey,
        new_id: u64,
        selections: Vec<pdf_core::ImageSelection>,
    },
    ImageInstances {
        key: FormsReadKey,
        page: u32,
    },
    Split {
        id: u64,
        revision: u64,
        new_ids: Vec<u64>,
        every: u32,
    },
    Notes(NotesKey),
    Merge {
        id: u64,
        new_id: u64,
        revision: u64,
        paths: Vec<PathBuf>,
    },
    Sanitize {
        id: u64,
        new_id: u64,
        revision: u64,
    },
    /// Read the words in the picture of one page with Tesseract.
    ReadPage {
        id: u64,
        revision: u64,
        page: u32,
        reader: pdf_convert::Reader,
        languages: Vec<String>,
        /// Also when the page has text already.
        all: bool,
    },
    FindAreas {
        id: u64,
        revision: u64,
        search: pdf_convert::AreaSearch,
    },
    RedactAreas {
        id: u64,
        new_id: u64,
        revision: u64,
        request: pdf_convert::AreaRedaction,
    },
    RedactText {
        id: u64,
        new_id: u64,
        revision: u64,
        request: pdf_core::TextRedactionRequest,
    },
    ExtractPages {
        id: u64,
        new_id: u64,
        revision: u64,
        pages: Vec<u32>,
    },
    /// Write files made from the document. `seen` holds the pictures already written.
    Export {
        id: u64,
        revision: u64,
        request: pdf_worker::document::ExportRequest,
        target: ExportTarget,
        seen: Vec<[u8; 32]>,
    },
    /// Write a copy that needs a password.
    Protect {
        id: u64,
        revision: u64,
        protection: pdf_core::Protection,
        path: PathBuf,
    },
    /// Open a copy of a protected document without its password.
    Unprotect {
        id: u64,
        new_id: u64,
    },
    ResolveSave {
        id: u64,
    },
    CancelSave {
        id: u64,
    },
    RecoveryList,
    RestoreSession {
        session: String,
    },
    DiscardSession {
        session: String,
    },
    Images {
        id: u64,
        paths: Vec<PathBuf>,
    },
    Load {
        id: u64,
        path: PathBuf,
    },
    Unlock {
        id: u64,
        path: PathBuf,
        fingerprint: [u8; 32],
        password: String,
    },
    Metadata(MetadataReadKey),
    Forms(FormsReadKey),
    Edit {
        id: u64,
        edit: Edit,
    },
    Save {
        id: u64,
        path: PathBuf,
    },
    Close(u64),
}

impl Command {
    fn id(&self) -> u64 {
        match self {
            Self::RecoveryList | Self::RestoreSession { .. } | Self::DiscardSession { .. } => 0,
            Self::Load { id, .. }
            | Self::Unlock { id, .. }
            | Self::Split { id, .. }
            | Self::Sanitize { id, .. }
            | Self::RedactText { id, .. }
            | Self::FindAreas { id, .. }
            | Self::ReadPage { id, .. }
            | Self::RedactAreas { id, .. }
            | Self::Merge { id, .. }
            | Self::ExtractPages { id, .. }
            | Self::Export { id, .. }
            | Self::Protect { id, .. }
            | Self::Unprotect { id, .. }
            | Self::Images { id, .. }
            | Self::Edit { id, .. }
            | Self::Save { id, .. }
            | Self::ResolveSave { id }
            | Self::CancelSave { id }
            | Self::Close(id) => *id,
            Self::Metadata(key) => key.tab,
            Self::Notes(key) => key.tab,
            Self::Forms(key) => key.tab,
            Self::ImageInstances { key, .. } | Self::RedactImages { key, .. } => key.tab,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TaskKey {
    /// Editable text of a page.
    Blocks(TextKey),
    /// A change to page text, in this tab.
    PageText(u64),
    Overlay(FormsReadKey),
    Notes(NotesKey),
    Render(RenderKey),
    Thumbnail(ThumbnailKey),
    Text(TextKey),
    Layout(TextKey),
    /// Bookmarks, links and comments; the page of the key is not used.
    Guide(TextKey),
    Metadata(MetadataReadKey),
    Forms(FormsReadKey),
    Search(SearchKey),
}

/// Where exported files go. Names that exist are never used again.
pub enum ExportTarget {
    File(PathBuf),
    /// File names start with `stem`.
    Folder {
        folder: PathBuf,
        stem: String,
    },
}

/// The outcome of storing pictures again, with the size of the whole document.
#[derive(Debug, Clone, Copy)]
pub struct Shrunk {
    pub report: pdf_convert::ShrinkReport,
    pub before: usize,
    pub after: usize,
}
pub struct SplitDocument {
    pub id: u64,
    pub path: PathBuf,
    pub status: DocumentStatus,
}
pub enum Event {
    Blocks {
        key: TextKey,
        text: pdf_core::PageText,
    },
    PicturesShrunk {
        id: u64,
        status: DocumentStatus,
        outcome: Shrunk,
    },
    TextReplaced {
        id: u64,
        status: DocumentStatus,
        report: pdf_core::TextReplacementReport,
    },
    ImageInstances {
        key: FormsReadKey,
        page: u32,
        instances: Vec<pdf_core::ImageInstance>,
    },
    Split {
        source: u64,
        revision: u64,
        documents: Vec<SplitDocument>,
    },
    Notes {
        key: NotesKey,
        entries: Vec<pdf_worker::document::NoteEntry>,
        next_offset: Option<u32>,
    },
    PasswordRequired {
        id: u64,
        path: PathBuf,
        fingerprint: [u8; 32],
        incorrect: bool,
    },
    Unlocked {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    Merged {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    Sanitized {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: pdf_core::SanitizationReport,
    },
    Redacted {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: pdf_core::TextRedactionReport,
    },
    /// No words at all when the page has text already.
    PageRead {
        id: u64,
        page: u32,
        words: Option<Vec<pdf_core::PageWord>>,
    },
    AreasFound {
        id: u64,
        areas: Vec<pdf_convert::Area>,
    },
    AreasRedacted {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: pdf_convert::AreaRedactionReport,
    },
    ImagesRedacted {
        key: FormsReadKey,
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
        report: pdf_core::ImageRedactionReport,
    },
    Extracted {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    Exported {
        id: u64,
        files: Vec<PathBuf>,
        left_out: usize,
        seen: Vec<[u8; 32]>,
    },
    Protected {
        id: u64,
        path: PathBuf,
    },
    Unprotected {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    SavePending {
        id: u64,
        path: PathBuf,
        message: String,
    },
    RecoveryListed {
        sessions: Vec<RecoverySession>,
    },
    RecoveryRestored {
        documents: Vec<RecoveredDocument>,
    },
    Loaded {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    Updated {
        id: u64,
        status: DocumentStatus,
        selected_page: Option<usize>,
    },
    Saved {
        id: u64,
        path: PathBuf,
        status: DocumentStatus,
    },
    Rendered {
        backdrop: crate::backdrop::Backdrop,
        key: RenderKey,
        image: RenderedPage,
    },
    Thumbnail {
        key: ThumbnailKey,
        image: RenderedPage,
    },
    Text(PageText),
    Guide {
        key: TextKey,
        guide: pdf_core::Guide,
    },
    Layout {
        key: TextKey,
        layout: pdf_worker::document::LayoutReport,
    },
    /// Result of a background view job, delivered without ending an edit.
    Viewed {
        job: Job,
        event: Box<Event>,
    },
    Metadata {
        key: MetadataReadKey,
        values: pdf_core::DocumentMetadata,
    },
    Forms {
        key: FormsReadKey,
        fields: Vec<pdf_core::FormField>,
        choices: Vec<pdf_core::ChoiceField>,
    },
    Searched {
        key: SearchKey,
        page: usize,
        hit: Option<SearchHit>,
        text_truncated: bool,
    },
    Closed(u64),
    Error {
        id: u64,
        task: Option<TaskKey>,
        message: String,
    },
}

pub struct Worker {
    sender: SyncSender<Command>,
    pub events: Receiver<Event>,
    viewer: viewer::Viewer,
}

impl Worker {
    pub fn new(context: egui::Context) -> Self {
        let (sender, commands) = mpsc::sync_channel::<Command>(1);
        let (responses, events) = mpsc::channel();
        let viewer = viewer::Viewer::new(&responses, &context);
        let publisher = viewer.publisher();
        std::thread::spawn(move || {
            let mut documents = HashMap::new();
            let mut recovery = recovery::Recovery::new();
            let startup = match &recovery {
                Ok(recovery) => recovery.list(),
                Err(error) => Err(error.clone()),
            }
            .unwrap_or_else(|message| Event::Error {
                id: 0,
                task: None,
                message,
            });
            let _ = responses.send(startup);
            if let Ok(recovery) = &mut recovery
                && let Some(message) = recovery.initial_error.take()
            {
                let _ = responses.send(Event::Error {
                    id: 0,
                    task: None,
                    message,
                });
            }
            context.request_repaint();
            while let Ok(command) = commands.recv() {
                let id = command.id();
                let task = match &command {
                    Command::Metadata(key) => Some(TaskKey::Metadata(*key)),
                    Command::Notes(key) => Some(TaskKey::Notes(*key)),
                    Command::Edit {
                        id,
                        edit: Edit::PageText { .. } | Edit::ReplaceText { .. },
                    } => Some(TaskKey::PageText(*id)),
                    Command::Forms(key) => Some(TaskKey::Forms(*key)),
                    Command::ImageInstances { key, .. } | Command::RedactImages { key, .. } => {
                        Some(TaskKey::Overlay(*key))
                    }
                    Command::Edit {
                        edit:
                            Edit::TextOverlay { key, .. }
                            | Edit::PageNumbers { key, .. }
                            | Edit::Watermark { key, .. }
                            | Edit::VectorOverlay { key, .. }
                            | Edit::ImageOverlay { key, .. }
                            | Edit::ReplaceImage { key, .. },
                        ..
                    } => Some(TaskKey::Overlay(*key)),
                    Command::Edit {
                        edit: Edit::FillButtons { key, .. } | Edit::FillText { key, .. },
                        ..
                    } => Some(TaskKey::Forms(*key)),
                    Command::Edit {
                        edit: Edit::Metadata { key, .. },
                        ..
                    } => Some(TaskKey::Metadata(*key)),
                    _ => None,
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    process_durable(&mut documents, &mut recovery, command)
                }));
                let event = match result {
                    Ok(Ok(event)) => event,
                    Ok(Err(message)) => Event::Error {
                        id,
                        task,
                        message,
                    },
                    Err(_) => {
                        Event::Error {
                            id,
                            task,
                            message: "Document operation failed. The open document has been retained; save a new copy before retrying.".into(),
                        }
                    }
                };
                // Viewing must see a snapshot before the interface learns about it.
                publisher.publish(&documents);
                if responses.send(event).is_err() {
                    break;
                }
                if let Ok(recovery) = &mut recovery
                    && let Some(message) = recovery.initial_error.take()
                {
                    let _ = responses.send(Event::Error {
                        id: 0,
                        task: None,
                        message,
                    });
                }
                context.request_repaint();
            }
            if let Ok(recovery) = recovery {
                recovery.finish(&documents);
            }
        });
        Self {
            sender,
            events,
            viewer,
        }
    }

    /// Replace the background reads that have not started, most important first.
    pub fn view(&self, jobs: Vec<Job>) {
        self.viewer.want(jobs);
    }

    pub fn viewed(&self, job: &Job) {
        self.viewer.finished(job);
    }

    pub fn send(&self, command: Command) -> Result<(), String> {
        self.sender.try_send(command).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Document worker is busy".into(),
            mpsc::TrySendError::Disconnected(_) => {
                "Document worker stopped; restart the application".into()
            }
        })
    }
}

mod document;
#[cfg(test)]
mod forms_tests;
#[cfg(test)]
pub(crate) mod image_redaction_tests;
#[cfg(test)]
mod image_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod multiline_tests;
#[cfg(test)]
mod notes_tests;
#[cfg(test)]
mod numbering_tests;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod page_text_tests;
#[cfg(test)]
pub(crate) mod password_tests;
pub mod picture;
mod recovery;
#[cfg(test)]
pub(crate) mod redaction_tests;
#[cfg(test)]
mod repair_tests;
#[cfg(test)]
mod sanitize_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod subset_tests;
#[cfg(test)]
#[path = "../../../tests/support/split_fixture.rs"]
pub(crate) mod test_pdf;
#[cfg(test)]
mod vector_tests;
mod viewer;
use document::WorkingDocument;
pub use recovery::{RecoveredDocument, RecoverySession};
pub use viewer::Job;

fn process_durable(
    documents: &mut HashMap<u64, WorkingDocument>,
    recovery: &mut Result<recovery::Recovery, String>,
    command: Command,
) -> Result<Event, String> {
    if matches!(&command, Command::Load { .. }) {
        // A password challenge is read-only and may proceed without recovery.
        // Ordinary PDFs must not be inserted without a durable commit, including
        // tests that deliberately mock persist(None) for unrelated actor coverage.
        let journal = recovery
            .as_mut()
            .ok()
            .and_then(|recovery| recovery.journal().ok());
        if journal.is_none() {
            let Command::Load { id, path } = command else {
                unreachable!()
            };
            opening_available(documents, id)?;
            return match WorkingDocument::probe(&path)? {
                document::OpenResult::PasswordRequired(fingerprint) => {
                    Ok(Event::PasswordRequired {
                        id,
                        path,
                        fingerprint,
                        incorrect: false,
                    })
                }
                document::OpenResult::Open(_) => Err(
                    "A durable recovery journal is required before opening an ordinary document"
                        .into(),
                ),
            };
        }
        return process_with_journal(documents, command, journal);
    }
    // These documents are explicitly session-only; their credentials and view
    // outputs must not enter recovery, including when the journal is unavailable.
    if matches!(&command, Command::Unlock { .. })
        || documents
            .get(&command.id())
            .is_some_and(WorkingDocument::session_only)
    {
        return process_with_journal(documents, command, None);
    }
    let recovery = recovery.as_mut().map_err(|error| error.clone())?;
    match command {
        Command::RecoveryList => recovery.list(),
        Command::RestoreSession { session } => recovery.restore(&session, documents),
        Command::DiscardSession { session } => recovery.discard(&session),
        command => process_with_journal(documents, command, Some(recovery.journal()?)),
    }
}

#[cfg(test)]
fn process(
    documents: &mut HashMap<u64, WorkingDocument>,
    command: Command,
) -> Result<Event, String> {
    process_with_journal(documents, command, None)
}

fn persist(
    journal: Option<&mut Journal>,
    document: &pdf_worker::journal::DocumentStateRef<'_>,
) -> Result<(), String> {
    match journal {
        Some(journal) => journal.commit_document_ref(document).map_err(|error| {
            format!(
                "Recovery journal failed; the previous committed document was retained: {error}"
            )
        }),
        #[cfg(test)]
        None => Ok(()),
        #[cfg(not(test))]
        None => Err("A durable recovery journal is required before changing documents".into()),
    }
}

fn opening_available(documents: &HashMap<u64, WorkingDocument>, id: u64) -> Result<(), String> {
    if id == 0 || id == u64::MAX || documents.contains_key(&id) {
        return Err("Opening requires a fresh document identifier".into());
    }
    if documents.len() >= MAX_TABS {
        return Err(
            "Close a PDF before opening another document; at most 16 tabs can be open.".into(),
        );
    }
    Ok(())
}

fn process_with_journal(
    documents: &mut HashMap<u64, WorkingDocument>,
    command: Command,
    mut journal: Option<&mut Journal>,
) -> Result<Event, String> {
    if let Command::Split {
        id,
        revision,
        new_ids,
        every,
    } = command
    {
        if every == 0 {
            return Err("Split size must be positive".into());
        }
        let source = documents.get(&id).ok_or("Split source is unavailable")?;
        let count = source.current.info.page_count.div_ceil(every as usize);
        let ids = new_ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        if new_ids.len() != count
            || ids.len() != count
            || count > MAX_TABS.saturating_sub(documents.len())
            || ids
                .iter()
                .any(|id| *id == 0 || *id == u64::MAX || documents.contains_key(id))
        {
            return Err("Split requires distinct fresh IDs and enough available tabs".into());
        }
        if journal.as_deref().is_some_and(|journal| {
            journal
                .save_intents()
                .iter()
                .any(|intent| intent.document_id == id.to_string())
        }) {
            return Err("Resolve or cancel the pending save before splitting".into());
        }
        let remaining = SNAPSHOT_BYTES.saturating_sub(
            documents
                .values()
                .map(WorkingDocument::byte_len)
                .sum::<usize>(),
        );
        let candidates = source.split(revision, every, remaining)?;
        let mut replies = Vec::with_capacity(count);
        for (index, (new_id, candidate)) in new_ids.iter().zip(&candidates).enumerate() {
            let mut name = source
                .path
                .as_deref()
                .and_then(std::path::Path::file_stem)
                .unwrap_or(std::ffi::OsStr::new("Document"))
                .to_os_string();
            name.push(format!(" — part {:04}.pdf", index + 1));
            replies.push(SplitDocument {
                id: *new_id,
                path: PathBuf::from(name),
                status: candidate.status()?,
            });
        }
        documents
            .try_reserve(count)
            .map_err(|_| "Cannot allocate split document registry")?;
        let names = new_ids.iter().map(u64::to_string).collect::<Vec<_>>();
        let refs = candidates
            .iter()
            .zip(&names)
            .map(|(candidate, name)| candidate.as_ref(name))
            .collect::<Vec<_>>();
        match journal.as_deref_mut() {
            Some(journal) => journal.commit_documents_ref(&refs).map_err(|error| {
                format!("Split journal failed; original documents retained: {error}")
            })?,
            None => return Err("Split requires a durable recovery journal".into()),
        }
        for (new_id, candidate) in new_ids.into_iter().zip(candidates) {
            documents.insert(new_id, candidate);
        }
        return Ok(Event::Split {
            source: id,
            revision,
            documents: replies,
        });
    }
    if let Command::Merge {
        id,
        new_id,
        revision,
        paths,
    } = command
    {
        if documents.len() >= MAX_TABS
            || new_id == 0
            || new_id == u64::MAX
            || documents.contains_key(&new_id)
        {
            return Err(
                "A fresh identifier and an available tab are required for a merged copy".into(),
            );
        }
        if journal.as_deref().is_some_and(|journal| {
            journal
                .save_intents()
                .iter()
                .any(|intent| intent.document_id == id.to_string())
        }) {
            return Err("Resolve or cancel the pending save before merging".into());
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let merged = source.merge(revision, &paths)?;
        check_snapshot_budget(documents, &merged)?;
        let status = merged.status()?;
        persist(journal.as_deref_mut(), &merged.as_ref(&new_id.to_string()))?;
        documents.insert(new_id, merged);
        return Ok(Event::Merged {
            id: new_id,
            path: PathBuf::from("Merged — unsaved.pdf"),
            status,
        });
    }
    if let Command::RedactImages {
        key,
        new_id,
        selections,
    } = command
    {
        if documents.len() >= MAX_TABS
            || new_id == 0
            || new_id == u64::MAX
            || documents.contains_key(&new_id)
        {
            return Err("A fresh ID and available tab are required for image removal".into());
        }
        if journal.as_deref().is_some_and(|j| {
            j.save_intents()
                .iter()
                .any(|i| i.document_id == key.tab.to_string())
        }) {
            return Err("Resolve or cancel pending save before removing images".into());
        }
        let source = documents
            .get(&key.tab)
            .ok_or("Source document unavailable")?;
        let (copy, report) = source.redact_images(key.revision, &selections)?;
        check_snapshot_budget(documents, &copy)?;
        let status = copy.status()?;
        persist(journal.as_deref_mut(), &copy.as_ref(&new_id.to_string()))?;
        documents.insert(new_id, copy);
        return Ok(Event::ImagesRedacted {
            key,
            id: new_id,
            path: PathBuf::from("Image removed — unsaved copy.pdf"),
            status,
            report,
        });
    }
    if let Command::RedactAreas {
        id,
        new_id,
        revision,
        request,
    } = command
    {
        if documents.len() >= MAX_TABS || documents.contains_key(&new_id) {
            return Err("Close a PDF first; at most 16 tabs can be open.".into());
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let (copy, report) = source.redact_areas(revision, &request)?;
        check_snapshot_budget(documents, &copy)?;
        let mut label = source
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .unwrap_or(std::ffi::OsStr::new("Document"))
            .to_os_string();
        label.push(" — redacted copy.pdf");
        let status = copy.status()?;
        persist(journal.as_deref_mut(), &copy.as_ref(&new_id.to_string()))?;
        documents.insert(new_id, copy);
        return Ok(Event::AreasRedacted {
            id: new_id,
            path: PathBuf::from(label),
            status,
            report,
        });
    }
    if let Command::RedactText {
        id,
        new_id,
        revision,
        request,
    } = command
    {
        if documents.len() >= MAX_TABS
            || new_id == 0
            || new_id == u64::MAX
            || documents.contains_key(&new_id)
        {
            return Err(
                "A fresh document identifier and available tab are required for a redacted copy"
                    .into(),
            );
        }
        if journal.as_deref().is_some_and(|journal| {
            journal
                .save_intents()
                .iter()
                .any(|intent| intent.document_id == id.to_string())
        }) {
            return Err(
                "Resolve or cancel the pending save before creating a redacted copy".into(),
            );
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let (redacted, report) = source.redact(revision, &request)?;
        check_snapshot_budget(documents, &redacted)?;
        let mut label = source
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .unwrap_or(std::ffi::OsStr::new("Document"))
            .to_os_string();
        label.push(" — redacted copy.pdf");
        let path = PathBuf::from(label);
        let status = redacted.status()?;
        persist(
            journal.as_deref_mut(),
            &redacted.as_ref(&new_id.to_string()),
        )?;
        documents.insert(new_id, redacted);
        return Ok(Event::Redacted {
            id: new_id,
            path,
            status,
            report,
        });
    }
    if let Command::Sanitize {
        id,
        new_id,
        revision,
    } = command
    {
        if documents.len() >= MAX_TABS
            || new_id == 0
            || new_id == u64::MAX
            || documents.contains_key(&new_id)
        {
            return Err("A fresh document identifier and an available tab are required for a sanitized copy".into());
        }
        if journal.as_deref().is_some_and(|journal| {
            journal
                .save_intents()
                .iter()
                .any(|intent| intent.document_id == id.to_string())
        }) {
            return Err(
                "Resolve or cancel the pending save before creating a sanitized copy".into(),
            );
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let (sanitized, report) = source.sanitize(revision)?;
        check_snapshot_budget(documents, &sanitized)?;
        let mut label = source
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .unwrap_or(std::ffi::OsStr::new("Document"))
            .to_os_string();
        label.push(" — targeted copy.pdf");
        let path = PathBuf::from(label);
        let status = sanitized.status()?;
        persist(
            journal.as_deref_mut(),
            &sanitized.as_ref(&new_id.to_string()),
        )?;
        documents.insert(new_id, sanitized);
        return Ok(Event::Sanitized {
            id: new_id,
            path,
            status,
            report,
        });
    }
    if let Command::ExtractPages {
        id,
        new_id,
        revision,
        pages,
    } = command
    {
        if documents.len() >= MAX_TABS {
            return Err("Close a PDF before extracting pages; at most 16 tabs can be open.".into());
        }
        if documents.contains_key(&new_id) {
            return Err("Extracted document identifier is already open".into());
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let extracted = source.extract_pages(revision, pages)?;
        check_snapshot_budget(documents, &extracted)?;
        let mut label = source
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .unwrap_or(std::ffi::OsStr::new("Document"))
            .to_os_string();
        label.push(" — extracted.pdf");
        let path = PathBuf::from(label);
        let status = extracted.status()?;
        persist(
            journal.as_deref_mut(),
            &extracted.as_ref(&new_id.to_string()),
        )?;
        documents.insert(new_id, extracted);
        return Ok(Event::Extracted {
            id: new_id,
            path,
            status,
        });
    }
    if let Command::Unprotect { id, new_id } = command {
        if documents.len() >= MAX_TABS || documents.contains_key(&new_id) {
            return Err("Close a PDF first; at most 16 tabs can be open.".into());
        }
        let source = documents.get(&id).ok_or("Source document is unavailable")?;
        let copy = source.unprotected()?;
        check_snapshot_budget(documents, &copy)?;
        let mut label = source
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .unwrap_or(std::ffi::OsStr::new("Document"))
            .to_os_string();
        label.push(" — without password.pdf");
        let status = copy.status()?;
        persist(journal.as_deref_mut(), &copy.as_ref(&new_id.to_string()))?;
        documents.insert(new_id, copy);
        return Ok(Event::Unprotected {
            id: new_id,
            path: PathBuf::from(label),
            status,
        });
    }
    if let Command::Images { id, paths } = command {
        if documents.len() >= MAX_TABS {
            return Err(
                "Close a PDF before creating another document; at most 16 tabs can be open.".into(),
            );
        }
        if documents.contains_key(&id) {
            return Err("New document identifier is already open".into());
        }
        let document = WorkingDocument::from_images(&paths)?;
        check_snapshot_budget(documents, &document)?;
        persist(journal.as_deref_mut(), &document.as_ref(&id.to_string()))?;
        let status = document.status()?;
        documents.insert(id, document);
        return Ok(Event::Loaded {
            id,
            path: PathBuf::from("Images — unsaved.pdf"),
            status,
        });
    }
    if let Command::Load { id, path } = command {
        opening_available(documents, id)?;
        let document = match WorkingDocument::probe(&path)? {
            document::OpenResult::Open(document) => *document,
            document::OpenResult::PasswordRequired(fingerprint) => {
                return Ok(Event::PasswordRequired {
                    id,
                    path,
                    fingerprint,
                    incorrect: false,
                });
            }
        };
        check_snapshot_budget(documents, &document)?;
        persist(journal.as_deref_mut(), &document.as_ref(&id.to_string()))?;
        let status = document.status()?;
        documents.insert(id, document);
        return Ok(Event::Loaded { id, path, status });
    }
    if let Command::Unlock {
        id,
        path,
        fingerprint,
        password,
    } = command
    {
        opening_available(documents, id)?;
        let document = match WorkingDocument::unlock(&path, fingerprint, password)? {
            document::OpenResult::Open(document) => *document,
            document::OpenResult::PasswordRequired(fingerprint) => {
                return Ok(Event::PasswordRequired {
                    id,
                    path,
                    fingerprint,
                    incorrect: true,
                });
            }
        };
        check_snapshot_budget(documents, &document)?;
        let status = document.status()?;
        // Deliberately no journal commit: only ciphertext and a transient password
        // are retained in the actor. This session-only policy is disclosed in UI.
        documents.insert(id, document);
        return Ok(Event::Unlocked { id, path, status });
    }
    if let Command::Close(id) = command {
        if !documents
            .get(&id)
            .is_some_and(WorkingDocument::session_only)
            && let Some(journal) = &mut journal
        {
            if journal
                .save_intents()
                .iter()
                .any(|intent| intent.document_id == id.to_string())
            {
                return Err(
                    "An unresolved save intent must be acknowledged before closing this document."
                        .into(),
                );
            }
            journal.close_document(&id.to_string()).map_err(|error| {
                format!("Recovery journal could not close the document; it remains open: {error}")
            })?;
        }
        documents.remove(&id);
        return Ok(Event::Closed(id));
    }
    let id = command.id();
    let remaining = SNAPSHOT_BYTES.saturating_sub(
        documents
            .iter()
            .filter(|(other, _)| **other != id)
            .map(|(_, document)| document.byte_len())
            .sum::<usize>(),
    );
    let document = documents
        .get_mut(&id)
        .ok_or("Document is unavailable; close and reopen it")?;
    match command {
        Command::Metadata(key) => {
            if key.revision != document.current.revision {
                return Err("Metadata request is stale".into());
            }
            Ok(Event::Metadata {
                key,
                values: document.metadata()?,
            })
        }
        Command::Notes(key) => {
            if key.revision != document.current.revision {
                return Err("Note request is stale".into());
            }
            let (entries, next_offset) = document.notes(key.page, key.offset)?;
            Ok(Event::Notes {
                key,
                entries,
                next_offset,
            })
        }
        Command::ImageInstances { key, page } => {
            if key.revision != document.current.revision {
                return Err("Image request is stale".into());
            }
            Ok(Event::ImageInstances {
                key,
                page,
                instances: document.image_instances(page)?,
            })
        }
        Command::Forms(key) => {
            if key.revision != document.current.revision {
                return Err("Form request is stale".into());
            }
            let (fields, choices) = document.forms()?;
            Ok(Event::Forms {
                key,
                fields,
                choices,
            })
        }
        Command::Edit { edit, .. } => {
            if let Edit::Note { key, .. } = &edit
                && key.tab != id
            {
                return Err("Note draft belongs to another document".into());
            }
            if let Edit::FillButtons { key, .. }
            | Edit::FillText { key, .. }
            | Edit::TextOverlay { key, .. }
            | Edit::PageNumbers { key, .. }
            | Edit::Watermark { key, .. }
            | Edit::VectorOverlay { key, .. }
            | Edit::ImageOverlay { key, .. }
            | Edit::ReplaceImage { key, .. } = &edit
                && key.tab != id
            {
                return Err("Form draft belongs to another document".into());
            }
            if let Edit::Metadata { key, .. } = &edit
                && key.tab != id
            {
                return Err("Metadata draft belongs to another document".into());
            }
            if journal.as_ref().is_some_and(|journal| {
                journal
                    .save_intents()
                    .iter()
                    .any(|intent| intent.document_id == id.to_string())
            }) {
                return Err(
                    "An unresolved save intent must be acknowledged before editing this document."
                        .into(),
                );
            }
            let selected_page =
                document.edit_durable(edit, remaining, &id.to_string(), |candidate| {
                    persist(journal.as_deref_mut(), candidate)
                })?;
            let status = document.status()?;
            if let Some(outcome) = document.shrunk.take() {
                return Ok(Event::PicturesShrunk {
                    id,
                    status,
                    outcome,
                });
            }
            Ok(match document.replaced.take() {
                Some(report) => Event::TextReplaced { id, status, report },
                None => Event::Updated {
                    id,
                    status,
                    selected_page,
                },
            })
        }
        Command::Export {
            revision,
            request,
            target,
            mut seen,
            ..
        } => {
            let (files, left_out) = document.export(revision, &request, &target, &mut seen)?;
            Ok(Event::Exported {
                id,
                files,
                left_out,
                seen,
            })
        }
        Command::Protect {
            revision,
            protection,
            path,
            ..
        } => {
            document.save_protected(revision, &protection, &path)?;
            Ok(Event::Protected { id, path })
        }
        Command::Save { path, .. } => {
            match journal {
                Some(journal) => {
                    if let Err(message) = document.save_durable(&path, &id.to_string(), journal) {
                        if let Some(intent) = journal
                            .save_intents()
                            .iter()
                            .find(|intent| intent.document_id == id.to_string())
                        {
                            return Ok(Event::SavePending {
                                id,
                                path: intent.destination.clone(),
                                message,
                            });
                        }
                        return Err(message);
                    }
                }
                #[cfg(test)]
                None => document.save(&path)?,
                #[cfg(not(test))]
                None => return Err("A durable journal is required before saving".into()),
            }
            Ok(Event::Saved {
                id,
                path,
                status: document.status()?,
            })
        }
        Command::ResolveSave { .. } => {
            let journal = journal.ok_or("A durable journal is required to resolve a save")?;
            match document.resolve_save(&id.to_string(), journal) {
                Ok(path) => Ok(Event::Saved {
                    id,
                    path,
                    status: document.status()?,
                }),
                Err(message) => {
                    let intent = journal
                        .save_intents()
                        .iter()
                        .find(|intent| intent.document_id == id.to_string())
                        .ok_or_else(|| message.clone())?;
                    Ok(Event::SavePending {
                        id,
                        path: intent.destination.clone(),
                        message,
                    })
                }
            }
        }
        Command::CancelSave { .. } => {
            let journal = journal.ok_or("A durable journal is required to cancel a save")?;
            let token = journal
                .save_intents()
                .iter()
                .find(|intent| intent.document_id == id.to_string())
                .ok_or("No pending save intent exists")?
                .token
                .clone();
            journal.cancel_save(&token).map_err(|error| {
                format!(
                    "Save cancellation was not committed; its evidence remains retained: {error}"
                )
            })?;
            Ok(Event::Updated {
                id,
                status: document.status()?,
                selected_page: None,
            })
        }
        Command::ReadPage {
            id,
            revision,
            page,
            reader,
            languages,
            all,
        } => Ok(Event::PageRead {
            id,
            page,
            words: document.read_page(revision, page, &reader, &languages, all)?,
        }),
        Command::FindAreas {
            id,
            revision,
            search,
        } => Ok(Event::AreasFound {
            id,
            areas: document.find_areas(revision, &search)?,
        }),
        Command::Load { .. }
        | Command::Unlock { .. }
        | Command::Images { .. }
        | Command::ExtractPages { .. }
        | Command::Unprotect { .. }
        | Command::Sanitize { .. }
        | Command::RedactText { .. }
        | Command::RedactAreas { .. }
        | Command::RedactImages { .. }
        | Command::Split { .. }
        | Command::Merge { .. }
        | Command::Close(_) => {
            unreachable!("load and close handled before lookup")
        }
        Command::RecoveryList | Command::RestoreSession { .. } | Command::DiscardSession { .. } => {
            Err("Recovery commands must use the session controller".into())
        }
    }
}

#[cfg(test)]
fn view(documents: &HashMap<u64, WorkingDocument>, job: Job) -> Result<Event, String> {
    let document = documents.get(&job.tab()).ok_or("Document is unavailable")?;
    viewer::view(&document.source(), &job)
}

fn check_snapshot_budget(
    documents: &HashMap<u64, WorkingDocument>,
    candidate: &WorkingDocument,
) -> Result<(), String> {
    let total = documents
        .values()
        .map(WorkingDocument::byte_len)
        .sum::<usize>();
    if candidate.byte_len() > SNAPSHOT_BYTES.saturating_sub(total) {
        return Err(
            "Open document snapshots exceed 512 MiB; close a tab before continuing.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Document, Object, Stream, dictionary};

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        fixture_pages(1)
    }

    fn fixture_pages(count: u32) -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("source.pdf");
        let mut pdf = Document::with_version("1.7");
        let pages = pdf.new_object_id();
        let font = pdf.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let mut kids = vec![];
        for number in 1..=count {
            let content = pdf.add_object(Stream::new(dictionary! {},format!("1 0 0 rg 0 0 100 80 re f BT /F1 12 Tf 10 20 Td (Hello PDF workstation Page{number}) Tj ET").into_bytes()));
            let page = pdf.add_object(dictionary! { "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 100.into(), 80.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } }, "Contents" => content });
            kids.push(page.into());
        }
        pdf.objects.insert(
            pages,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }),
        );
        let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        pdf.trailer.set("Root", catalog);
        pdf.save(&path).expect("save fixture");
        (directory, path)
    }

    #[test]
    fn child_launch_failure_retains_edits_history_source_and_save_destination() {
        let (directory, source) = fixture();
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: source.clone(),
            },
        )
        .expect("load child");
        process(
            &mut documents,
            Command::Edit {
                id: 1,
                edit: Edit::Rotate(1, 90),
            },
        )
        .expect("edit child");
        let original = std::fs::read(&source).expect("source");
        let bytes = documents[&1].current.bytes.clone();
        let status = documents[&1].status().expect("status");
        let next_revision = documents[&1].next_revision;
        let undo = documents[&1].undo.len();
        let destination = directory.path().join("failed-save.pdf");
        let context =
            crate::state::Tab::new(1, source.clone(), documents[&1].status().expect("status"));
        document::with_test_executable(directory.path().join("missing-worker"), || {
            assert!(
                process(
                    &mut documents,
                    Command::Edit {
                        id: 1,
                        edit: Edit::Rotate(1, 90)
                    }
                )
                .is_err()
            );
            assert!(view(&documents, Job::Render(context.key().expect("key"))).is_err());
            assert!(
                view(
                    &documents,
                    Job::Text(TextKey {
                        tab: 1,
                        revision: status.revision,
                        page: 0
                    })
                )
                .is_err()
            );
            assert!(
                process(
                    &mut documents,
                    Command::Save {
                        id: 1,
                        path: destination.clone()
                    }
                )
                .is_err()
            );
            assert!(
                process(
                    &mut documents,
                    Command::Load {
                        id: 2,
                        path: source.clone()
                    }
                )
                .is_err()
            );
        });
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[&1].current.bytes, bytes);
        assert_eq!(documents[&1].current.revision, status.revision);
        assert_eq!(documents[&1].next_revision, next_revision);
        assert_eq!(documents[&1].undo.len(), undo);
        assert!(documents[&1].status().expect("status").dirty);
        assert_eq!(std::fs::read(source).expect("original"), original);
        assert!(!destination.exists());
        // Test override is thread-local and restored: a real child can retry the operation.
        process(
            &mut documents,
            Command::Save {
                id: 1,
                path: destination.clone(),
            },
        )
        .expect("retry save");
        assert!(destination.exists());
    }

    #[test]
    fn snapshot_budget_failure_after_successful_child_edit_leaves_parent_unchanged() {
        let (_directory, source) = fixture();
        let mut document = WorkingDocument::load(&source).expect("load");
        let bytes = document.current.bytes.clone();
        assert!(document.edit_with_budget(Edit::Rotate(1, 90), 1).is_err());
        assert_eq!(document.current.bytes, bytes);
        assert_eq!(document.current.revision, 0);
        assert_eq!(document.next_revision, 1);
        assert!(document.undo.is_empty() && document.redo.is_empty());
        assert!(!document.status().expect("status").dirty);
    }

    #[test]
    #[ignore = "build pdf-worker with --features test-helper before this fault-injection gate"]
    fn crashed_timed_out_and_corrupt_children_cannot_commit_or_publish() {
        let (directory, source) = fixture();
        let current = std::env::current_exe().expect("test executable");
        let helper = current
            .parent()
            .and_then(std::path::Path::parent)
            .expect("target directory")
            .join(if cfg!(windows) {
                "pdf-worker-test-helper.exe"
            } else {
                "pdf-worker-test-helper"
            });
        assert!(
            helper.is_file(),
            "build pdf-worker --features test-helper first"
        );
        let mut working = WorkingDocument::load(&source).expect("load");
        working.edit(Edit::Rotate(1, 90)).expect("first edit");
        let committed = working.current.bytes.clone();
        let revision = working.current.revision;
        let next_revision = working.next_revision;
        let original = std::fs::read(&source).expect("source");
        let limits = pdf_worker::Limits::for_test(
            pdf_worker::MEMORY_BYTES,
            30,
            std::time::Duration::from_millis(500),
        )
        .expect("reduced deadline");
        for mode in [
            "abort",
            "timeout",
            "truncated",
            "checksum",
            "oversize",
            "malformed",
        ] {
            let destination = directory.path().join(format!("{mode}.pdf"));
            document::with_test_executor(
                helper.clone(),
                vec![std::ffi::OsString::from(mode)],
                limits,
                || {
                    assert!(working.edit(Edit::Rotate(1, 90)).is_err(), "{mode}");
                    assert!(working.save(&destination).is_err(), "{mode}");
                },
            );
            assert_eq!(working.current.bytes, committed, "{mode}");
            assert_eq!(working.current.revision, revision, "{mode}");
            assert_eq!(working.next_revision, next_revision, "{mode}");
            assert_eq!(working.undo.len(), 1, "{mode}");
            assert!(working.redo.is_empty() && working.status().expect("status").dirty);
            assert_eq!(std::fs::read(&source).expect("source retained"), original);
            assert!(!destination.exists(), "{mode}");
        }
        working
            .edit(Edit::Rotate(1, 90))
            .expect("successful retry after faults");
    }

    #[test]
    #[ignore = "build the normal native executable before exercising its early worker entry"]
    fn native_executable_self_hosts_document_worker_without_gui_startup() {
        let (directory, path) = fixture();
        let current = std::env::current_exe().expect("test executable");
        let helper = current
            .parent()
            .and_then(std::path::Path::parent)
            .expect("target directory")
            .join(if cfg!(windows) {
                "pdf-editor-offline-native.exe"
            } else {
                "pdf-editor-offline-native"
            });
        assert!(helper.is_file(), "build normal native executable first");
        document::with_test_executor(
            helper,
            vec![std::ffi::OsString::from("--pdf-worker")],
            pdf_worker::Limits::default(),
            || {
                let mut working = WorkingDocument::load(&path).expect("self-hosted info");
                let text = viewer::page_text(&working.source(), 0).expect("self-hosted text");
                assert!(text.0.contains("Hello PDF workstation"));
                working.edit(Edit::Rotate(1, 90)).expect("self-hosted edit");
                let tab = crate::state::Tab::new(1, path, working.status().expect("status"));
                let image = viewer::render(&working.source(), tab.key().expect("key"), 1.0)
                    .expect("self-hosted raster");
                assert_eq!([image.width, image.height], [80, 100]);
                working
                    .save(&directory.path().join("self-hosted.pdf"))
                    .expect("self-hosted verified save");
                assert!(!working.status().expect("saved").dirty);
            },
        );
    }

    #[test]
    fn image_conversion_creates_an_unsaved_tab_with_real_pixels_history_and_verified_save() {
        let (directory, path) = fixture();
        let red = directory.path().join("red.png");
        let blue = directory.path().join("blue.png");
        std::fs::write(&red, TEST_RED_PNG).expect("red fixture");
        std::fs::write(&blue, TEST_BLUE_PNG).expect("blue fixture");
        let mut documents = HashMap::new();
        process(&mut documents, Command::Load { id: 1, path }).expect("previous PDF");
        documents
            .get_mut(&1)
            .expect("previous")
            .edit(Edit::Rotate(1, 90))
            .expect("existing edit");
        let previous = documents[&1].current.bytes.clone();
        let Event::Loaded { id, status, .. } = process(
            &mut documents,
            Command::Images {
                id: 2,
                paths: vec![blue.clone(), red.clone()],
            },
        )
        .expect("convert") else {
            panic!("new tab event");
        };
        assert_eq!(id, 2);
        assert!(status.dirty && !status.can_undo);
        assert_eq!(status.info.page_count, 2);
        assert_eq!(status.info.pages[0].media_box, [0.0, 0.0, 3.0, 3.0]);
        assert_eq!(status.info.pages[1].media_box, [0.0, 0.0, 3.0, 3.0]);
        assert_eq!(
            std::fs::read_dir(directory.path())
                .expect("directory")
                .count(),
            3
        ); // No PDF was written by conversion.
        let mut tab = crate::state::Tab::new(2, "Images — unsaved.pdf".into(), status);
        for (page, expected) in [(0, [0, 0, 255, 255]), (1, [255, 0, 0, 255])] {
            tab.set_page(page);
            let image = viewer::render(
                &documents[&2].source(),
                tab.key().expect("render key"),
                tab.scale,
            )
            .expect("real preview");
            assert!(image.rgba.chunks_exact(4).all(|pixel| pixel == expected));
        }
        assert!(
            process(
                &mut documents,
                Command::Images {
                    id: 3,
                    paths: vec![directory.path().join("missing.png")]
                }
            )
            .is_err()
        );
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[&1].current.bytes, previous);
        assert!(documents[&1].status().expect("previous").dirty);
        let working = documents.get_mut(&2).expect("converted");
        working
            .edit(Edit::Rotate(1, 90))
            .expect("edit generated PDF");
        working.edit(Edit::Undo).expect("undo");
        assert!(working.status().expect("unsaved origin").dirty);
        assert!(working.save(&red).is_err());
        assert_eq!(std::fs::read(&red).expect("image preserved"), TEST_RED_PNG);
        let output = directory.path().join("images.pdf");
        working.save(&output).expect("verified save");
        assert!(!working.status().expect("saved").dirty);
        assert!(working.save(&output).is_err());
        assert_eq!(
            PdfDocument::open(output, None)
                .expect("reopen")
                .page_count(),
            2
        );
        assert_eq!(std::fs::read(blue).expect("image preserved"), TEST_BLUE_PNG);
    }

    #[test]
    fn image_input_preflight_bounds_regular_files_and_aggregate_before_decoding() {
        let directory = tempfile::tempdir().expect("directory");
        assert!(WorkingDocument::from_images(&[directory.path().to_path_buf()]).is_err());
        let oversized = directory.path().join("oversized.png");
        std::fs::File::create(&oversized)
            .expect("sparse file")
            .set_len(pdf_core::MAX_STREAM_BYTES as u64 + 1)
            .expect("size");
        assert!(
            WorkingDocument::from_images(&[oversized])
                .err()
                .expect("limit")
                .contains("32 MiB")
        );
        let mut paths = vec![];
        for index in 0..5 {
            let path = directory.path().join(format!("aggregate-{index}.png"));
            let length = if index == 4 {
                1
            } else {
                pdf_core::MAX_STREAM_BYTES as u64
            };
            std::fs::File::create(&path)
                .expect("sparse file")
                .set_len(length)
                .expect("size");
            paths.push(path);
        }
        let error = WorkingDocument::from_images(&paths)
            .err()
            .expect("aggregate refusal");
        assert!(error.contains("aggregate-4.png") && error.contains("128 MiB")); // Decode would reject the zero-filled first file instead.
    }

    #[test]
    fn image_conversion_refuses_tab_capacity_collisions_and_invalid_formats() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: path.clone(),
            },
        )
        .expect("load");
        let original = documents[&1].current.bytes.clone();
        assert!(
            process(
                &mut documents,
                Command::Images {
                    id: 1,
                    paths: vec![path.clone()]
                }
            )
            .is_err()
        );
        let error = process(
            &mut documents,
            Command::Images {
                id: 2,
                paths: vec![path.clone()],
            },
        )
        .err()
        .expect("format refusal");
        assert!(error.contains("PNG and JPEG"));
        assert_eq!(documents[&1].current.bytes, original);
        for id in 2..=MAX_TABS as u64 {
            process(
                &mut documents,
                Command::Load {
                    id,
                    path: path.clone(),
                },
            )
            .expect("load tab");
        }
        assert!(
            process(
                &mut documents,
                Command::Images {
                    id: 17,
                    paths: vec![path]
                }
            )
            .err()
            .expect("capacity")
            .contains("16 tabs")
        );
        assert_eq!(documents.len(), MAX_TABS);
        assert_eq!(documents[&1].current.bytes, original);
    }

    #[test]
    fn metadata_worker_preserves_unicode_aliases_dates_xmp_and_history() {
        let (directory, path) = fixture();
        let mut pdf = Document::load(&path).expect("load fixture");
        let info=pdf.add_object(dictionary! { "Title"=>Object::string_literal("Original"),"Author"=>Object::string_literal("Ada"),"CreationDate"=>Object::string_literal("D:20261012090000Z"),"Custom"=>Object::string_literal("keep-custom") });
        let xmp = pdf.add_object(Stream::new(
            dictionary! { "Type"=>"Metadata","Subtype"=>"XML" },
            b"<x:xmpmeta>original packet</x:xmpmeta>".to_vec(),
        ));
        pdf.trailer.set("Info", info);
        let catalog = pdf
            .trailer
            .get(b"Root")
            .expect("root")
            .as_reference()
            .expect("root ref");
        pdf.get_dictionary_mut(catalog)
            .expect("catalog")
            .set("Metadata", xmp);
        pdf.get_dictionary_mut(catalog)
            .expect("catalog")
            .set("Info", info);
        pdf.save(&path).expect("metadata fixture");
        let original = std::fs::read(&path).expect("original");
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: path.clone(),
            },
        )
        .expect("load");
        let key = MetadataReadKey {
            tab: 1,
            revision: 0,
            generation: 1,
        };
        let Event::Metadata {
            key: returned,
            values,
        } = process(&mut documents, Command::Metadata(key)).expect("read")
        else {
            panic!("metadata event");
        };
        assert_eq!(returned, key);
        assert_eq!(values.fields[&pdf_core::MetadataKey::Title], "Original");
        assert!(
            values.xmp_present
                && values.catalog_info_present
                && !values.xmp_synchronized
                && !values.secure_erasure
        );
        process(
            &mut documents,
            Command::Edit {
                id: 1,
                edit: Edit::Metadata {
                    key,
                    changes: vec![
                        (pdf_core::MetadataKey::Title, Some("Résumé 東京 ✓".into())),
                        (pdf_core::MetadataKey::Author, None),
                    ],
                },
            },
        )
        .expect("edit");
        let working = documents.get_mut(&1).expect("working");
        assert_eq!(working.undo.len(), 1);
        let edited = working.document_for_test().metadata().expect("metadata");
        assert_eq!(
            edited.fields[&pdf_core::MetadataKey::Title],
            "Résumé 東京 ✓"
        );
        assert!(!edited.fields.contains_key(&pdf_core::MetadataKey::Author));
        working.edit(Edit::Undo).expect("undo");
        assert_eq!(working.current.bytes, original);
        working.edit(Edit::Redo).expect("redo");
        let output = directory.path().join("metadata.pdf");
        working.save(&output).expect("save");
        assert_eq!(
            PdfDocument::open(&output, None)
                .expect("reopen")
                .metadata()
                .expect("metadata")
                .fields[&pdf_core::MetadataKey::Title],
            "Résumé 東京 ✓"
        );
        let saved = Document::load(&output).expect("saved raw");
        let active = saved
            .trailer
            .get(b"Info")
            .expect("info")
            .as_reference()
            .expect("info ref");
        assert_ne!(active, info);
        let new_info = saved.get_dictionary(active).expect("new info");
        assert_eq!(
            new_info
                .get(b"CreationDate")
                .expect("date")
                .as_str()
                .expect("date bytes"),
            b"D:20261012090000Z"
        );
        assert_eq!(
            new_info
                .get(b"Custom")
                .expect("custom")
                .as_str()
                .expect("custom bytes"),
            b"keep-custom"
        );
        assert_eq!(
            saved
                .catalog()
                .expect("catalog")
                .get(b"Info")
                .expect("catalog info")
                .as_reference()
                .expect("alias"),
            info
        );
        assert_eq!(
            saved
                .get_dictionary(info)
                .expect("old alias")
                .get(b"Title")
                .expect("old title")
                .as_str()
                .expect("old title bytes"),
            b"Original"
        );
        assert_eq!(
            saved
                .get_object(xmp)
                .expect("xmp")
                .as_stream()
                .expect("stream")
                .content,
            b"<x:xmpmeta>original packet</x:xmpmeta>"
        );
        assert_eq!(std::fs::read(path).expect("original remains"), original);
    }

    #[test]
    fn metadata_worker_rejects_stale_invalid_and_read_only_changes_atomically() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: path.clone(),
            },
        )
        .expect("load");
        let key = MetadataReadKey {
            tab: 1,
            revision: 0,
            generation: 1,
        };
        let original = documents[&1].current.bytes.clone();
        for changes in [
            vec![],
            vec![(pdf_core::MetadataKey::Title, Some("NUL\0".into()))],
            vec![(
                pdf_core::MetadataKey::Title,
                Some("é".repeat(pdf_core::MAX_METADATA_VALUE_BYTES)),
            )],
            vec![
                (pdf_core::MetadataKey::Title, None),
                (pdf_core::MetadataKey::Title, None),
            ],
        ] {
            assert!(
                process(
                    &mut documents,
                    Command::Edit {
                        id: 1,
                        edit: Edit::Metadata { key, changes }
                    }
                )
                .is_err()
            );
            assert_eq!(documents[&1].current.bytes, original);
            assert!(documents[&1].undo.is_empty());
        }
        let stale = MetadataReadKey { revision: 9, ..key };
        assert!(process(&mut documents, Command::Metadata(stale)).is_err());
        assert!(
            process(
                &mut documents,
                Command::Edit {
                    id: 1,
                    edit: Edit::Metadata {
                        key: stale,
                        changes: vec![(pdf_core::MetadataKey::Title, Some("Stale".into()))]
                    }
                }
            )
            .is_err()
        );
        let wrong_tab = MetadataReadKey { tab: 2, ..key };
        assert!(
            process(
                &mut documents,
                Command::Edit {
                    id: 1,
                    edit: Edit::Metadata {
                        key: wrong_tab,
                        changes: vec![(pdf_core::MetadataKey::Title, Some("Other tab".into()))]
                    }
                }
            )
            .is_err()
        );
        let mut signed = Document::load(&path).expect("load raw");
        signed.add_object(dictionary! { "FT"=>"Sig" });
        signed.save(&path).expect("signed fixture");
        process(&mut documents, Command::Close(1)).expect("close original before signed reopen");
        process(&mut documents, Command::Load { id: 1, path }).expect("signed load");
        assert!(process(&mut documents, Command::Metadata(key)).is_ok());
        let original = documents[&1].current.bytes.clone();
        assert!(
            process(
                &mut documents,
                Command::Edit {
                    id: 1,
                    edit: Edit::Metadata {
                        key,
                        changes: vec![(pdf_core::MetadataKey::Title, Some("Blocked".into()))]
                    }
                }
            )
            .is_err()
        );
        assert_eq!(documents[&1].current.bytes, original);
        assert!(documents[&1].undo.is_empty());
    }

    #[test]
    fn organizer_edits_are_transactional_preserve_content_and_roundtrip_history() {
        let (directory, path) = fixture_pages(3);
        let original = std::fs::read(&path).expect("original");
        let mut working = WorkingDocument::load(&path).expect("load");
        assert_eq!(
            working
                .edit(Edit::Move {
                    page: 2,
                    earlier: true
                })
                .expect("move"),
            Some(0)
        );
        let text = |working: &WorkingDocument, page: u32| {
            working
                .document_for_test()
                .extract_text(&[page])
                .expect("text")
        };
        assert!(text(&working, 1).contains("Page2"));
        assert!(text(&working, 2).contains("Page1"));
        working.edit(Edit::Undo).expect("undo");
        assert!(text(&working, 1).contains("Page1"));
        working.edit(Edit::Redo).expect("redo");
        assert!(text(&working, 1).contains("Page2"));
        assert_eq!(
            working.edit(Edit::Reverse { page: 1 }).expect("reverse"),
            Some(2)
        );
        assert!(text(&working, 1).contains("Page3"));
        assert!(text(&working, 3).contains("Page2"));
        assert_eq!(
            working
                .edit(Edit::InsertBlank {
                    position: 2,
                    width: 200.0,
                    height: 300.0
                })
                .expect("blank"),
            Some(1)
        );
        assert_eq!(working.current.info.page_count, 4);
        assert!(text(&working, 2).trim().is_empty());
        assert!(text(&working, 3).contains("Page1"));
        working
            .edit(Edit::Crop {
                page: 1,
                rectangle: [10.0, 10.0, 90.0, 70.0],
            })
            .expect("crop");
        assert_eq!(
            working.status().expect("status").info.pages[0].crop_box,
            [10.0, 10.0, 90.0, 70.0]
        );
        assert!(text(&working, 1).contains("Page3"));
        let output = directory.path().join("organized.pdf");
        working.save(&output).expect("save");
        let reopened = PdfDocument::open(&output, None).expect("reopen");
        assert_eq!(
            reopened.info().expect("info").pages[0].crop_box,
            [10.0, 10.0, 90.0, 70.0]
        );
        assert!(reopened.extract_text(&[4]).expect("text").contains("Page2"));
        assert_eq!(std::fs::read(path).expect("original retained"), original);
        working.edit(Edit::Undo).expect("undo crop");
        assert_eq!(
            working.status().expect("status").info.pages[0].crop_box,
            [0.0, 0.0, 100.0, 80.0]
        );
        working.edit(Edit::Undo).expect("undo blank");
        assert_eq!(working.current.info.page_count, 3);
        assert!(text(&working, 2).contains("Page1"));
        working.edit(Edit::Undo).expect("undo reverse");
        assert!(text(&working, 1).contains("Page2"));
        working.edit(Edit::Undo).expect("undo move");
        assert_eq!(working.current.bytes, original);
        assert!(working.status().expect("status").dirty); // The saved copy contains the organized revision.
    }

    #[test]
    fn signature_markers_block_every_organizer_mutation_in_the_worker() {
        let (_directory, path) = fixture_pages(3);
        let mut pdf = Document::load(&path).expect("load fixture");
        pdf.add_object(dictionary! { "FT"=>"Sig","Type"=>"Annot","Subtype"=>"Widget" });
        pdf.save(&path).expect("signed fixture");
        let mut working = WorkingDocument::load(&path).expect("load signed input");
        assert!(working.status().expect("status").info.signature_fields > 0);
        let original = working.current.bytes.clone();
        for edit in [
            Edit::DuplicatePages {
                revision: 0,
                pages: vec![2],
                page: 2,
            },
            Edit::Move {
                page: 2,
                earlier: true,
            },
            Edit::Reverse { page: 1 },
            Edit::InsertBlank {
                position: 2,
                width: 100.0,
                height: 80.0,
            },
            Edit::Crop {
                page: 1,
                rectangle: [10.0, 10.0, 90.0, 70.0],
            },
        ] {
            assert!(working.edit(edit).is_err());
            assert_eq!(working.current.bytes, original);
            assert!(working.undo.is_empty());
        }
    }

    #[test]
    fn invalid_organizer_edits_leave_bytes_revision_and_history_unchanged() {
        let (_directory, path) = fixture_pages(3);
        let mut working = WorkingDocument::load(&path).expect("load");
        let original = working.current.bytes.clone();
        for edit in [
            Edit::Move {
                page: 1,
                earlier: true,
            },
            Edit::Move {
                page: 3,
                earlier: false,
            },
            Edit::Move {
                page: 0,
                earlier: false,
            },
            Edit::Reverse { page: 4 },
            Edit::InsertBlank {
                position: 5,
                width: 100.0,
                height: 80.0,
            },
            Edit::InsertBlank {
                position: 1,
                width: f32::NAN,
                height: 80.0,
            },
            Edit::Crop {
                page: 1,
                rectangle: [0.0, 0.0, 101.0, 80.0],
            },
        ] {
            assert!(working.edit(edit).is_err());
            assert_eq!(working.current.bytes, original);
            assert_eq!(working.current.revision, 0);
            assert!(working.undo.is_empty() && working.redo.is_empty());
        }
    }

    #[test]
    fn thumbnail_actor_renders_real_pixels_and_rejects_forged_or_stale_keys() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        process(&mut documents, Command::Load { id: 1, path }).expect("load");
        let info = documents[&1].status().expect("status").info;
        let key = ThumbnailKey::new(1, 0, 0, &info.pages[0], 2.0).expect("thumb key");
        let Event::Thumbnail {
            key: returned,
            image,
        } = view(&documents, Job::Thumbnail(key)).expect("thumbnail")
        else {
            panic!("thumbnail event");
        };
        assert_eq!(returned, key);
        assert_eq!([image.width, image.height], key.pixel_size);
        assert_eq!(
            image.rgba.len(),
            image.width as usize * image.height as usize * 4
        );
        assert!(
            image
                .rgba
                .chunks_exact(4)
                .any(|pixel| pixel == [255, 0, 0, 255])
        );
        let forged = ThumbnailKey {
            scale_bits: 1000.0_f32.to_bits(),
            ..key
        };
        assert!(view(&documents, Job::Thumbnail(forged)).is_err());
        process(
            &mut documents,
            Command::Edit {
                id: 1,
                edit: Edit::Rotate(1, 90),
            },
        )
        .expect("edit");
        assert!(view(&documents, Job::Thumbnail(key)).is_err());
        process(&mut documents, Command::Close(1)).expect("close");
        assert!(view(&documents, Job::Thumbnail(key)).is_err());
    }

    #[test]
    fn rotation_history_save_and_original_are_preserved() {
        let (directory, path) = fixture();
        let original = std::fs::read(&path).expect("original");
        let mut working = WorkingDocument::load(&path).expect("load fixture");
        working.edit(Edit::Rotate(1, 90)).expect("rotate");
        assert!(working.status().expect("status").dirty);
        assert_eq!(working.status().expect("status").info.pages[0].rotation, 90);
        working.edit(Edit::Undo).expect("undo");
        assert!(!working.status().expect("status").dirty);
        assert_eq!(working.status().expect("status").info.pages[0].rotation, 0);
        working.edit(Edit::Redo).expect("redo");
        let output = directory.path().join("rotated.pdf");
        working.save(&output).expect("save new output");
        assert!(!working.status().expect("status").dirty);
        assert!(working.save(&output).is_err());
        working.edit(Edit::Undo).expect("undo after saving");
        assert!(working.status().expect("status").dirty);
        assert_eq!(std::fs::read(&path).expect("read original"), original);
        assert_eq!(
            PdfDocument::open(&output, None)
                .expect("reopen output")
                .info()
                .expect("info")
                .pages[0]
                .rotation,
            90
        );
    }

    #[test]
    fn history_is_bounded_and_failed_edits_leave_document_unchanged() {
        let (_directory, path) = fixture();
        let mut working = WorkingDocument::load(&path).expect("load fixture");
        assert!(working.edit(Edit::Rotate(2, 90)).is_err());
        assert_eq!(working.current.revision, 0);
        assert!(working.undo.is_empty());
        for _ in 0..20 {
            working.edit(Edit::Rotate(1, 90)).expect("rotate");
        }
        assert_eq!(working.undo.len(), HISTORY_LIMIT);
        working.edit(Edit::Undo).expect("undo");
        working.edit(Edit::Rotate(1, 90)).expect("new edit");
        assert!(working.redo.is_empty());
    }

    #[test]
    fn actor_rejects_stale_revision_and_closed_document() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        assert!(process(&mut documents, Command::Load { id: 1, path }).is_ok());
        assert!(
            view(
                &documents,
                Job::Render(RenderKey {
                    tab: 1,
                    revision: 99,
                    page: 0,
                    scale_bits: 1.0_f32.to_bits(),
                    zoom_bits: 1.0_f32.to_bits(),
                    device_ratio_bits: 1.0_f32.to_bits(),
                    pixel_size: [100, 80],
                })
            )
            .is_err()
        );
        assert!(process(&mut documents, Command::Close(1)).is_ok());
        assert!(
            process(
                &mut documents,
                Command::Edit {
                    id: 1,
                    edit: Edit::Undo
                }
            )
            .is_err()
        );
    }

    #[test]
    fn actor_extracts_actual_pdf_text_and_searches_literal_case_sensitive_content() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        process(&mut documents, Command::Load { id: 1, path }).expect("load");
        let event = view(
            &documents,
            Job::Text(TextKey {
                tab: 1,
                revision: 0,
                page: 0,
            }),
        )
        .expect("extract");
        assert!(
            matches!(event, Event::Text(PageText { text, truncated: false, .. }) if text.contains("Hello PDF workstation"))
        );
        let key = SearchKey {
            tab: 1,
            revision: 0,
            generation: 1,
        };
        let event = view(
            &documents,
            Job::Search {
                key,
                page: 0,
                query: "hello pdf".into(),
                match_case: false,
            },
        )
        .expect("search");
        assert!(
            matches!(event, Event::Searched { hit: Some(SearchHit { page: 0, excerpt }), .. } if excerpt.contains("Hello PDF"))
        );
        let event = view(
            &documents,
            Job::Search {
                key,
                page: 0,
                query: "hello pdf".into(),
                match_case: true,
            },
        )
        .expect("case search");
        assert!(matches!(event, Event::Searched { hit: None, .. }));
    }

    #[test]
    fn actor_renders_retina_pixels_and_preserves_logical_canvas_dimensions() {
        let (_directory, path) = fixture();
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: path.clone(),
            },
        )
        .expect("load");
        let working = documents.get(&1).expect("working document");
        let mut tab = crate::state::Tab::new(1, path, working.status().expect("status"));
        tab.set_device_ratio(2.0);
        let key = tab.key().expect("retina render key");
        let plan = tab.raster_plan().expect("plan");
        let event = view(&documents, Job::Render(key)).expect("render real PDF");
        let Event::Rendered { image, .. } = event else {
            panic!("expected rendered PDF");
        };
        assert_eq!([image.width, image.height], [200, 160]);
        assert_eq!([image.width, image.height], plan.pixel_size);
        assert_eq!(image.rgba.len(), 200 * 160 * 4);
        assert_eq!(
            plan.display_size([image.width, image.height]),
            [100.0, 80.0]
        );
    }

    #[test]
    fn actor_passes_logical_zoom_separately_from_raster_density() {
        let (_directory, path) = fixture();
        let mut source = PdfDocument::open(&path, None).expect("source");
        source
            .add_note(1, [10.0, 20.0, 34.0, 44.0], "note", "")
            .expect("note");
        std::fs::write(&path, source.to_bytes().expect("bytes")).expect("synthetic fixture");
        let mut documents = HashMap::new();
        process(
            &mut documents,
            Command::Load {
                id: 1,
                path: path.clone(),
            },
        )
        .expect("load");
        let status = documents[&1].status().expect("status");
        let mut tab = crate::state::Tab::new(1, path, status);
        tab.set_scale(2.0);
        for ratio in [1.0, 2.0] {
            tab.set_device_ratio(ratio);
            let key = tab.key().expect("key");
            let Event::Rendered { image, .. } = view(&documents, Job::Render(key)).expect("render")
            else {
                panic!("expected image");
            };
            let anchor = [20.0 * ratio, 72.0 * ratio];
            let side = 24.0 * ratio;
            let mut yellow = 0;
            for (index, pixel) in image.rgba.chunks_exact(4).enumerate() {
                if pixel[0] > 240 && pixel[1] > 190 && pixel[2] < 120 {
                    yellow += 1;
                    let x = (index % image.width as usize) as f32;
                    let y = (index / image.width as usize) as f32;
                    assert!(x >= anchor[0] - 1.0 && x <= anchor[0] + side + 1.0);
                    assert!(y >= anchor[1] - 1.0 && y <= anchor[1] + side + 1.0);
                }
            }
            assert!(yellow > 100, "sticky icon must remain visible");
        }
        let mut invalid = tab.key().expect("key");
        invalid.zoom_bits = 0;
        assert!(view(&documents, Job::Render(invalid)).is_err());
    }
}

#[cfg(test)]
mod image_instance_tests;
#[cfg(test)]
mod signature_mode_tests;
#[cfg(test)]
mod signature_tests;
