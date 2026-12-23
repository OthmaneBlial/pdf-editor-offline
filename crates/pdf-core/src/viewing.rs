use crate::{Error, MAX_INPUT_BYTES, PdfDocument, Result, save, text};

/// Pages with more drawing instructions are read without the positions of their letters.
const MAX_LAID_OUT_BYTES: usize = 4 * 1024 * 1024;

impl PdfDocument {
    /// Rasterize an authenticated encrypted document without exposing a plaintext PDF.
    ///
    /// Call in a resource-limited child. The bounded plaintext serialization and
    /// verification copies exist only in memory; saving and editing remain refused.
    /// Ordinary and signed unencrypted inputs must use the renderer's original-byte
    /// API so this transient adapter never rewrites their rendering input.
    pub fn render_decrypted_page(
        &self,
        page: usize,
        scale: f32,
        logical_zoom: f32,
    ) -> Result<pdf_render::RenderedPage> {
        if !self.encrypted_input {
            return Err(Error::Refused(
                "decrypted viewing requires an encrypted input",
            ));
        }
        if page >= self.pages.len() {
            return Err(Error::Pages("render page is outside the document"));
        }
        if !scale.is_finite() || scale <= 0.0 || !logical_zoom.is_finite() || logical_zoom <= 0.0 {
            return Err(Error::Invalid(
                "encrypted raster scale and zoom must be finite and positive",
            ));
        }
        let bytes = self.decrypted_view_bytes()?;
        pdf_render::render_view_page(&bytes, page, scale, logical_zoom)
            .map_err(|_| Error::Refused("decrypted page rasterization failed"))
    }

    /// Positioned text of an authenticated encrypted page, under the same rules as
    /// [`Self::render_decrypted_page`].
    pub fn decrypted_page_layout(&self, page: usize) -> Result<pdf_render::PageLayout> {
        if !self.encrypted_input {
            return Err(Error::Refused(
                "decrypted viewing requires an encrypted input",
            ));
        }
        if page >= self.pages.len() {
            return Err(Error::Pages("layout page is outside the document"));
        }
        pdf_render::page_layout(&self.decrypted_view_bytes()?, page)
            .map_err(|_| Error::Refused("decrypted page text could not be positioned"))
    }

    /// Text of pages as a reader sees it, with the spaces and lines of the page. `original`
    /// holds the bytes this document was opened from.
    pub fn read_text(&self, original: &[u8], pages: &[u32]) -> Result<Vec<String>> {
        self.validate_selection(pages)?;
        let rewritten = if self.encrypted_input {
            Some(self.decrypted_view_bytes()?)
        } else if self.repaired {
            Some(self.verified_bytes()?)
        } else {
            None
        };
        // The renderer keeps about 100 bytes for each letter of a page.
        let small =
            |page: &&u32| match text::page_content(&self.document, self.pages[**page as usize - 1])
            {
                Ok(content) => content.len() <= MAX_LAID_OUT_BYTES,
                Err(error) => !matches!(error, Error::Limit(_)),
            };
        let laid_out = pages.iter().filter(small).copied().collect::<Vec<_>>();
        let indexes = laid_out
            .iter()
            .map(|page| *page as usize - 1)
            .collect::<Vec<_>>();
        let read = pdf_render::page_texts(rewritten.as_deref().unwrap_or(original), &indexes).ok();
        let read = read.unwrap_or_default().into_iter();
        let mut read = laid_out.into_iter().zip(read).peekable();
        let (mut texts, mut total) = (Vec::with_capacity(pages.len()), 0usize);
        for page in pages {
            let text = match read.next_if(|(laid_out, _)| laid_out == page) {
                Some((_, Ok(text))) => text,
                // Text can often be read where the page cannot be drawn.
                _ => self.extract_text(&[*page])?,
            };
            total = total.saturating_add(text.len());
            if total > MAX_INPUT_BYTES {
                return Err(Error::Limit("extracted text exceeds 128 MiB"));
            }
            texts.push(text);
        }
        Ok(texts)
    }

    fn decrypted_view_bytes(&self) -> Result<Vec<u8>> {
        let bytes = save::serialize_bounded(&self.document, MAX_INPUT_BYTES)?;
        let reopened = Self::load(&bytes, None)?;
        if reopened.encrypted_input
            || reopened.info()?.pages != self.info()?.pages
            || reopened.pages != self.pages
        {
            return Err(Error::Verification(
                "decrypted view changed the page structure",
            ));
        }
        save::verify_objects(&self.document, &reopened.document)?;
        Ok(bytes)
    }
}
