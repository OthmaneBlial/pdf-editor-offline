//! Background page viewing, separate from document edits.
//!
//! The document actor publishes each committed snapshot here. Previews, page text
//! and search then run on their own threads, so looking at a document never makes
//! the editing controls wait. The interface sends its complete wish list every
//! frame; anything no longer visible simply drops off the list.

use super::document::{SharedBytes, read_snapshot};
use super::{Event, TaskKey};
use crate::search::{
    MAX_QUERY_CHARS, PageText, SearchHit, SearchKey, limit_page_text, literal_excerpt,
};
use crate::state::{RenderKey, TextKey};
use crate::thumbnails::ThumbnailKey;
use eframe::egui;
use pdf_core::DocumentInfo;
use pdf_render::RenderedPage;
use pdf_worker::PayloadKind;
use pdf_worker::document::{DocumentResult, ReadOperation};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

const THREADS: usize = 2;

/// One read of a committed snapshot.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Render(RenderKey),
    Thumbnail(ThumbnailKey),
    Text(TextKey),
    Layout(TextKey),
    Blocks(TextKey),
    Guide(TextKey),
    Search {
        key: SearchKey,
        page: usize,
        query: String,
        match_case: bool,
    },
}

impl Job {
    pub fn tab(&self) -> u64 {
        match self {
            Self::Render(key) => key.tab,
            Self::Thumbnail(key) => key.tab,
            Self::Text(key) | Self::Layout(key) | Self::Blocks(key) | Self::Guide(key) => key.tab,
            Self::Search { key, .. } => key.tab,
        }
    }
    fn task(&self) -> TaskKey {
        match self {
            Self::Render(key) => TaskKey::Render(*key),
            Self::Thumbnail(key) => TaskKey::Thumbnail(*key),
            Self::Text(key) => TaskKey::Text(*key),
            Self::Layout(key) => TaskKey::Layout(*key),
            Self::Blocks(key) => TaskKey::Blocks(*key),
            Self::Guide(key) => TaskKey::Guide(*key),
            Self::Search { key, .. } => TaskKey::Search(*key),
        }
    }
}

/// The immutable parts of a committed document that viewing needs.
#[derive(Clone)]
pub(super) struct Source {
    pub revision: u64,
    pub bytes: SharedBytes,
    pub info: Arc<DocumentInfo>,
    // Session-only credential, held only while its tab is open.
    pub password: Option<String>,
}

#[derive(Default)]
struct State {
    sources: HashMap<u64, Source>,
    wanted: VecDeque<Job>,
    active: Vec<Job>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Jobs run outside the lock, so a poisoned state is still consistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Default)]
pub(super) struct Publisher(Arc<Shared>);

impl Publisher {
    /// Replace the snapshots that differ and forget closed documents.
    pub fn publish(&self, documents: &HashMap<u64, super::WorkingDocument>) {
        let mut state = self.0.lock();
        state.sources.retain(|id, _| documents.contains_key(id));
        for (id, document) in documents {
            if state
                .sources
                .get(id)
                .is_none_or(|source| source.revision != document.current.revision)
            {
                state.sources.insert(*id, document.source());
            }
        }
    }
}

pub(super) struct Viewer {
    shared: Arc<Shared>,
}

impl Viewer {
    pub fn new(responses: &Sender<Event>, context: &egui::Context) -> Self {
        let shared = Arc::new(Shared::default());
        for _ in 0..THREADS {
            let (shared, responses, context) = (shared.clone(), responses.clone(), context.clone());
            std::thread::spawn(move || serve(&shared, &responses, &context));
        }
        Self { shared }
    }

    pub fn publisher(&self) -> Publisher {
        Publisher(self.shared.clone())
    }

    /// Replace every job that has not started, most important first.
    pub fn want(&self, jobs: Vec<Job>) {
        let mut state = self.shared.lock();
        let active = std::mem::take(&mut state.active);
        state.wanted = jobs
            .into_iter()
            .filter(|job| !active.contains(job))
            .collect();
        state.active = active;
        let waiting = !state.wanted.is_empty();
        drop(state);
        if waiting {
            self.shared.ready.notify_all();
        }
    }

    /// Acknowledge a delivered job. Until then the same request is not repeated.
    pub fn finished(&self, job: &Job) {
        self.shared.lock().active.retain(|active| active != job);
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.closed = true;
        state.wanted.clear();
        drop(state);
        self.shared.ready.notify_all();
    }
}

fn serve(shared: &Shared, responses: &Sender<Event>, context: &egui::Context) {
    loop {
        let (job, source) = {
            let mut state = shared.lock();
            loop {
                if state.closed {
                    return;
                }
                if let Some(job) = state.wanted.pop_front() {
                    state.active.push(job.clone());
                    let source = state.sources.get(&job.tab()).cloned();
                    break (job, source);
                }
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            view(source.as_ref().ok_or("Document is unavailable")?, &job)
        }))
        .unwrap_or_else(|_| Err("The page could not be read.".into()));
        let event = result.unwrap_or_else(|message| Event::Error {
            id: job.tab(),
            task: Some(job.task()),
            message,
        });
        if responses
            .send(Event::Viewed {
                job,
                event: Box::new(event),
            })
            .is_err()
        {
            return;
        }
        context.request_repaint();
    }
}

/// Run one read against exactly the revision it names.
pub(super) fn view(source: &Source, job: &Job) -> Result<Event, String> {
    let stale = |revision: u64| {
        if revision == source.revision {
            Ok(())
        } else {
            Err(String::from("View request is stale"))
        }
    };
    match job {
        Job::Render(key) => {
            stale(key.revision)?;
            let image = render(source, *key, f32::from_bits(key.zoom_bits))?;
            Ok(Event::Rendered {
                backdrop: crate::backdrop::Backdrop::new(&image),
                key: *key,
                image,
            })
        }
        Job::Thumbnail(key) => {
            stale(key.revision)?;
            if key
                .pixel_size
                .iter()
                .any(|side| *side == 0 || *side > crate::thumbnails::MAX_SIDE)
            {
                return Err("Thumbnail exceeds its pixel limit.".into());
            }
            // Recompute from inspected geometry before rasterization; no oversized scale can slip through a forged key.
            let page = source
                .info
                .pages
                .get(key.page)
                .ok_or("Thumbnail page is unavailable")?;
            if *key
                != ThumbnailKey::new(
                    key.tab,
                    key.revision,
                    key.page,
                    page,
                    f32::from_bits(key.device_ratio_bits),
                )?
            {
                return Err("Thumbnail geometry is stale".into());
            }
            let image = render(source, key.render_key(), 1.0)?;
            Ok(Event::Thumbnail { key: *key, image })
        }
        Job::Text(key) => {
            stale(key.revision)?;
            let (text, truncated) = page_text(source, key.page)?;
            Ok(Event::Text(PageText {
                key: *key,
                text,
                truncated,
            }))
        }
        Job::Layout(key) => {
            stale(key.revision)?;
            page_index(source, key.page)?;
            let (result, reply) = read(source, ReadOperation::Layout { page: key.page })?;
            let DocumentResult::Layout { layout } = result else {
                return Err("Unexpected page layout response".into());
            };
            if reply.kind != PayloadKind::None || !reply.payload.is_empty() {
                return Err("Invalid page layout payload".into());
            }
            layout.validate()?;
            Ok(Event::Layout { key: *key, layout })
        }
        Job::Guide(key) => {
            stale(key.revision)?;
            let (result, reply) = read(source, ReadOperation::Guide)?;
            let DocumentResult::Guide { guide } = result else {
                return Err("Unexpected bookmarks response".into());
            };
            if reply.kind != PayloadKind::None || !reply.payload.is_empty() {
                return Err("Invalid bookmarks payload".into());
            }
            let count = source.info.page_count as u32;
            let inside = |page: u32| page > 0 && page <= count;
            let sound = guide
                .bookmarks
                .iter()
                .all(|item| item.page.is_none_or(inside) && item.level < 128)
                && guide.remarks.iter().all(|remark| inside(remark.page))
                && guide.links.iter().all(|link| {
                    inside(link.page)
                        && link.target.is_none_or(inside)
                        && link.rectangle.iter().all(|value| value.is_finite())
                });
            if !sound {
                return Err("Invalid bookmarks".into());
            }
            Ok(Event::Guide { key: *key, guide })
        }
        Job::Blocks(key) => {
            stale(key.revision)?;
            page_index(source, key.page)?;
            let page = key.page as u32 + 1;
            let (result, reply) = read(source, ReadOperation::PageText { page })?;
            let DocumentResult::PageText { text } = result else {
                return Err("Unexpected page text response".into());
            };
            if reply.kind != PayloadKind::None || !reply.payload.is_empty() {
                return Err("Invalid page text payload".into());
            }
            let sound = text.blocks.iter().all(|block| {
                let numbers = block
                    .lines
                    .iter()
                    .flat_map(|line| line.quad.iter().flatten().chain(&line.baseline).copied());
                !block.lines.is_empty()
                    && block.size.is_finite()
                    && block.size > 0.0
                    && numbers.into_iter().all(f64::is_finite)
            });
            if !sound {
                return Err("Invalid page text positions".into());
            }
            Ok(Event::Blocks { key: *key, text })
        }
        Job::Search {
            key,
            page,
            query,
            match_case,
        } => {
            stale(key.revision)?;
            if query.is_empty() || query.chars().count() > MAX_QUERY_CHARS {
                return Err("Search accepts 1–256 literal characters".into());
            }
            let (text, text_truncated) = page_text(source, *page)?;
            let hit = literal_excerpt(&text, query, *match_case).map(|excerpt| SearchHit {
                page: *page,
                excerpt,
            });
            Ok(Event::Searched {
                key: *key,
                page: *page,
                hit,
                text_truncated,
            })
        }
    }
}

fn read(
    source: &Source,
    read: ReadOperation,
) -> Result<(DocumentResult, pdf_worker::Reply), String> {
    read_snapshot(&source.bytes, source.password.as_deref(), read)
}

fn page_index(source: &Source, page: usize) -> Result<(), String> {
    if page >= source.info.page_count {
        return Err("Page is outside document".into());
    }
    Ok(())
}

pub(super) fn render(
    source: &Source,
    key: RenderKey,
    view_zoom: f32,
) -> Result<RenderedPage, String> {
    let (result, reply) = read(
        source,
        ReadOperation::Render {
            page: key.page,
            scale: f32::from_bits(key.scale_bits),
            logical_zoom: view_zoom,
        },
    )?;
    let DocumentResult::Render { raster } = result else {
        return Err("Unexpected raster response".into());
    };
    let length = u64::from(raster.width)
        .checked_mul(u64::from(raster.height))
        .and_then(|pixels| pixels.checked_mul(4));
    if reply.kind != PayloadKind::Rgba
        || raster.page != key.page
        || raster.scale.to_bits() != key.scale_bits
        || raster.logical_zoom.to_bits() != view_zoom.to_bits()
        || raster.width == 0
        || raster.height == 0
        || raster.width > pdf_render::MAX_DIMENSION
        || raster.height > pdf_render::MAX_DIMENSION
        || length != Some(reply.payload.len() as u64)
        || reply.payload.len() > pdf_worker::MAX_RGBA_BYTES
        || [raster.width, raster.height] != key.pixel_size
    {
        return Err(
            "This PDF page's preview dimensions differ from its inspected visible area.".into(),
        );
    }
    Ok(RenderedPage {
        width: raster.width,
        height: raster.height,
        rgba: reply.payload,
    })
}

pub(super) fn page_text(source: &Source, page: usize) -> Result<(String, bool), String> {
    page_index(source, page)?;
    let (result, reply) = read(
        source,
        ReadOperation::Text {
            page: page as u32 + 1,
        },
    )?;
    let DocumentResult::Text { text, truncated } = result else {
        return Err("Unexpected page text response".into());
    };
    if reply.kind != PayloadKind::None
        || !reply.payload.is_empty()
        || text.len() > pdf_worker::document::MAX_TEXT_BYTES
    {
        return Err("Invalid page text payload".into());
    }
    let (text, parent_truncated) = limit_page_text(text);
    Ok((text, truncated || parent_truncated))
}
