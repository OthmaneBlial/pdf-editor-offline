use crate::{PdfDocument, Result};

impl PdfDocument {
    /// Append all pages of another document with their links, bookmarks, form fields and
    /// layers. The properties of this document are kept. Tags and attachments of the other
    /// one are not carried over.
    pub fn append(&mut self, other: &Self) -> Result<()> {
        *self = self.joined(other)?;
        Ok(())
    }
}
