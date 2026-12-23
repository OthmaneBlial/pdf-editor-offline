//! Offline PDF processing. Page numbers in this public API are one-based.
//! Saving creates a verified new copy and never replaces an existing file.

mod assemble;
mod content_edit;
pub(crate) mod content_spans;
mod error;
mod export_text;
mod forms;
mod input;
mod inspect;
mod markup;
mod merge;
mod metadata;
mod note_updates;
mod notes;
mod page_text;
mod pages;
mod protect;
mod redaction;
mod repair;
mod sanitize;
mod save;
pub mod selection;
mod split;
mod stored_pictures;
mod strings;
mod structure;
mod text;
mod viewing;
mod words;

pub use assemble::{
    Bookmark, Guide, MAX_BOOKMARK_TITLE_BYTES, MAX_BOOKMARKS, PageFrame, PageLink, PagePicture,
    PagePixels, PicturedReport, Remark,
};
pub use content_edit::*;
pub use error::{Error, Result};
pub use export_text::TextFormat;
pub use forms::*;
pub use forms::{Flatten, FlattenReport};
pub use input::{read_input_bytes, read_pdf_bytes};
pub use inspect::*;
use lopdf::{Document, LoadOptions, Object, ObjectId};
pub use markup::*;
pub use metadata::*;
pub use notes::*;
pub use page_text::*;
pub use protect::{MAX_PROTECTION_PASSWORD_BYTES, Protection};
pub use redaction::*;
pub use sanitize::*;
use serde::{Deserialize, Serialize};
pub use split::*;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
pub use stored_pictures::StoredPicture;
pub use words::{MAX_PAGE_WORDS, MAX_WORD_BYTES, PageWord, WordLayer};

pub const MAX_INPUT_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_STREAM_BYTES: usize = 32 * 1024 * 1024;
/// Longest side of an image added to a document.
pub const MAX_IMAGE_DIMENSION: u32 = 16_384;
/// Pixels of an image added to a document.
pub const MAX_IMAGE_PIXELS: usize = 64 * 1024 * 1024;
pub const MAX_PAGES: usize = 20_000;
pub const MAX_OBJECTS: usize = 1_000_000;

// ActualText replacement requires PDF 1.4; retain newer headers and catalog versions.
pub(crate) fn require_pdf_1_4(document: &mut Document) {
    if matches!(document.version.as_str(), "1.0" | "1.1" | "1.2" | "1.3") {
        document.version = "1.4".into();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PageInfo {
    pub number: u32,
    pub media_box: [f32; 4],
    pub crop_box: [f32; 4],
    pub rotation: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub version: String,
    pub page_count: usize,
    pub object_count: usize,
    pub encrypted: bool,
    pub signature_fields: usize,
    pub pages: Vec<PageInfo>,
    /// The file was damaged and its objects had to be found one by one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repaired: bool,
}

#[derive(Clone)]
pub struct PdfDocument {
    document: Document,
    pages: Vec<ObjectId>,
    encrypted_input: bool,
    repaired: bool,
}

impl PdfDocument {
    pub fn open(path: impl AsRef<Path>, password: Option<&str>) -> Result<Self> {
        let bytes = read_pdf_bytes(path)?;
        Self::from_bytes(&bytes, password)
    }

    pub fn from_bytes(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(Error::Limit("input exceeds 128 MiB"));
        }
        if !bytes.starts_with(b"%PDF-") {
            return Err(Error::Invalid("missing PDF header"));
        }
        let first = Self::load(bytes, password);
        let damaged = match &first {
            Err(Error::Pdf(error)) => !matches!(
                error,
                // A limit is a decision, not damage.
                lopdf::Error::InvalidPassword
                    | lopdf::Error::Decryption(_)
                    | lopdf::Error::Decompress(_)
                    | lopdf::Error::ReferenceLimit
                    | lopdf::Error::RecursionLimit
            ),
            Err(Error::Invalid(_)) => true,
            _ => false,
        };
        if !damaged {
            return first;
        }
        // Keep the first reason when the second try does not help either.
        Self::repair(bytes, password).or(first)
    }

    /// Read an intact file. Checks of saved bytes use this, so that they never accept
    /// output that would need a repair.
    fn load(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        let document = Self::parse(bytes, password, true)?;
        let encrypted_input =
            document.trailer.has(b"Encrypt") || document.encryption_state.is_some();
        Self::from_document(document, encrypted_input)
    }

    fn parse(bytes: &[u8], password: Option<&str>, strict: bool) -> Result<Document> {
        Ok(Document::load_mem_with_options(
            bytes,
            LoadOptions {
                password: password.map(str::to_owned),
                strict,
                max_decompressed_size: Some(MAX_STREAM_BYTES),
                ..Default::default()
            },
        )?)
    }

    fn repair(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        let mut document = match Self::parse(bytes, password, true) {
            Ok(document) => document,
            Err(error) => match repair::with_new_table(bytes)? {
                // Objects that cannot be read are left out, as other readers do.
                Some(repaired) => Self::parse(&repaired, password, false)?,
                None => return Err(error),
            },
        };
        if document.trailer.has(b"Encrypt") || document.encryption_state.is_some() {
            return Err(Error::Invalid("a protected file cannot be repaired"));
        }
        repair::drop_missing(&mut document);
        let mut result = Self::from_document(document, false)?;
        result.repaired = true;
        Ok(result)
    }

    fn from_document(document: Document, encrypted_input: bool) -> Result<Self> {
        validate_object_budget(&document)?;
        let pages = structure::validate_pages(&document)?;
        let result = Self {
            document,
            pages,
            encrypted_input,
            repaired: false,
        };
        result.info()?;
        Ok(result)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn info(&self) -> Result<DocumentInfo> {
        let pages = self
            .pages
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let media_box = structure::page_box(&self.document, *id, b"MediaBox")?;
                let crop_box = structure::crop_box(&self.document, *id)?;
                let rotation = structure::inherited(&self.document, *id, b"Rotate")?
                    .map(Object::as_i64)
                    .transpose()?
                    .unwrap_or(0);
                if rotation % 90 != 0 {
                    return Err(Error::Invalid("page rotation is not a multiple of 90"));
                }
                Ok(PageInfo {
                    number: index as u32 + 1,
                    media_box,
                    crop_box,
                    rotation: rotation.rem_euclid(360),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(DocumentInfo {
            version: self.document.version.clone(),
            page_count: self.pages.len(),
            object_count: self.document.objects.len(),
            encrypted: self.encrypted_input,
            signature_fields: structure::signature_fields(&self.document)?,
            pages,
            repaired: self.repaired,
        })
    }

    pub fn extract_text(&self, pages: &[u32]) -> Result<String> {
        self.validate_selection(pages)?;
        let mut text = String::new();
        for page in pages {
            let extracted = text::extract_page(&self.document, self.pages[*page as usize - 1])?;
            if text.len().saturating_add(extracted.len()) > MAX_INPUT_BYTES {
                return Err(Error::Limit("extracted text exceeds 128 MiB"));
            }
            text.push_str(&extracted);
        }
        Ok(text)
    }

    pub fn all_pages(&self) -> Vec<u32> {
        (1..=self.pages.len() as u32).collect()
    }

    pub fn validate_selection(&self, pages: &[u32]) -> Result<()> {
        if pages.is_empty() {
            return Err(Error::Pages("select at least one page"));
        }
        if pages
            .iter()
            .any(|page| *page == 0 || *page as usize > self.pages.len())
        {
            return Err(Error::Pages("page number outside document"));
        }
        Ok(())
    }

    pub fn ensure_editable(&self) -> Result<()> {
        validate_object_budget(&self.document)?;
        if self.encrypted_input {
            return Err(Error::Refused(
                "encrypted inputs are read-only until encrypted export is implemented",
            ));
        }
        if self.info()?.signature_fields > 0 {
            return Err(Error::Refused(
                "rewriting could invalidate digital signatures; signed inputs are read-only",
            ));
        }
        Ok(())
    }

    /// Add a quarter-turn rotation to the selected pages, preserving inherited rotation.
    pub fn rotate(&mut self, pages: &[u32], degrees: i64) -> Result<()> {
        self.ensure_editable()?;
        self.validate_selection(pages)?;
        if degrees % 90 != 0 {
            return Err(Error::Pages("rotation must be a multiple of 90 degrees"));
        }
        let info = self.info()?;
        let unique: std::collections::BTreeSet<_> = pages.iter().copied().collect();
        for page in unique {
            let index = page as usize - 1;
            self.document
                .get_object_mut(self.pages[index])?
                .as_dict_mut()?
                .set(
                    "Rotate",
                    (info.pages[index].rotation + degrees.rem_euclid(360)).rem_euclid(360),
                );
        }
        Ok(())
    }

    /// Lossless stream compression; output may be larger for already optimized PDFs.
    pub fn compress(&mut self) -> Result<()> {
        self.ensure_editable()?;
        self.document.compress();
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.verified_bytes()
    }

    /// Serialize within the 128 MiB output cap and verify the reopened page/object graph.
    /// Signed and encrypted inputs remain read-only; this does not sanitize private data.
    pub fn verified_bytes(&self) -> Result<Vec<u8>> {
        self.ensure_editable()?;
        let bytes = save::serialize_bounded(&self.document, MAX_INPUT_BYTES)?;
        let reopened = Self::load(&bytes, None)?;
        if reopened.info()?.pages != self.info()?.pages || reopened.pages != self.pages {
            return Err(Error::Verification(
                "page structure changed during serialization",
            ));
        }
        save::verify_objects(&self.document, &reopened.document)?;
        Ok(bytes)
    }

    /// Serialize, fsync and reopen a same-directory temporary file before publishing.
    /// Existing paths (including symlinks) are never overwritten.
    pub fn save_new(&self, output: impl AsRef<Path>) -> Result<()> {
        self.ensure_editable()?;
        let output = output.as_ref();
        if output.symlink_metadata().is_ok() {
            return Err(Error::OutputExists(output.to_owned()));
        }
        let bytes = self.verified_bytes()?;
        write_new_bytes(output, &bytes)
    }
}

/// Write a new file: complete, read back and flushed before it gets its name. An
/// existing file is never touched.
pub fn write_new_bytes(output: &Path, bytes: &[u8]) -> Result<()> {
    if output.symlink_metadata().is_ok() {
        return Err(Error::OutputExists(output.to_owned()));
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.as_file_mut().write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.as_file_mut().seek(SeekFrom::Start(0))?;
    let mut buffer = [0u8; 64 * 1024];
    for expected in bytes.chunks(buffer.len()) {
        temporary
            .as_file_mut()
            .read_exact(&mut buffer[..expected.len()])?;
        if &buffer[..expected.len()] != expected {
            return Err(Error::Verification(
                "written output differs from verified bytes",
            ));
        }
    }
    if temporary.as_file_mut().read(&mut buffer[..1])? != 0 {
        return Err(Error::Verification("written output exceeds verified bytes"));
    }
    temporary.persist_noclobber(output).map_err(|error| {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::OutputExists(output.to_owned())
        } else {
            Error::Io(error.error)
        }
    })?;
    Ok(())
}

fn validate_object_budget(document: &Document) -> Result<()> {
    if document.objects.len() > MAX_OBJECTS {
        return Err(Error::Limit("too many PDF objects"));
    }
    // The xref-table writer visits every number through max_id, including gaps.
    if document.max_id as usize > MAX_OBJECTS
        || document
            .objects
            .last_key_value()
            .is_some_and(|(id, _)| id.0 as usize > MAX_OBJECTS)
    {
        return Err(Error::Limit("PDF object identifier exceeds 1000000"));
    }
    Ok(())
}
