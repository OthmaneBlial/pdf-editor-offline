//! Pages whose whole content is replaced by one picture, so that nothing under it is left.

use super::{annotations, catalog_mut, dictionary, entry, forms, references, resolve, tags};
use crate::words::{Letters, PageWord};
use crate::{Error, PageInfo, PdfDocument, Result, structure};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Pixels as they are written into the file.
pub struct PagePixels {
    pub width: u32,
    pub height: u32,
    pub gray: bool,
    /// A JPEG file, or plain rows of eight-bit samples.
    pub jpeg: bool,
    pub data: Vec<u8>,
}

/// A page that becomes a picture.
pub struct PagePicture {
    pub page: u32,
    pub pixels: PagePixels,
    /// Pixels for one point of the page.
    pub scale: f64,
    /// Words that stay searchable, without paint.
    pub words: Vec<PageWord>,
    /// Links touching one of these boxes are removed, others stay.
    pub closed: Vec<[f64; 4]>,
}

/// The visible part of a page and how it lies on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageFrame {
    /// The corner shown at the top left, in page points.
    pub origin: [f64; 2],
    /// Page directions shown as right and as up, one point long.
    pub right: [f64; 2],
    pub up: [f64; 2],
    /// Shown width and height in points.
    pub size: [f64; 2],
}

impl PageFrame {
    /// The page point shown at a place, in points from the top left corner.
    pub fn point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|axis| self.origin[axis] + x * self.right[axis] - y * self.up[axis])
    }

    /// The shown box around an upright box of the page: left, top, right and bottom in
    /// points from the top left corner.
    pub fn shown(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let point = |x: f64, y: f64| {
            let (x, y) = (x - self.origin[0], y - self.origin[1]);
            [
                x * self.right[0] + y * self.right[1],
                -(x * self.up[0] + y * self.up[1]),
            ]
        };
        let (a, b) = (point(x0, y0), point(x1, y1));
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ]
    }
}

impl PageInfo {
    /// How the page lies on the screen.
    pub fn frame(&self) -> Result<PageFrame> {
        let edge = |axis: usize| {
            [
                f64::from(self.media_box[axis].max(self.crop_box[axis])),
                f64::from(self.media_box[axis + 2].min(self.crop_box[axis + 2])),
            ]
        };
        let ([x0, x1], [y0, y1]) = (edge(0), edge(1));
        if x1 <= x0 || y1 <= y0 {
            return Err(Error::Refused("the page has no visible area"));
        }
        let (width, height) = (x1 - x0, y1 - y0);
        let (origin, right, up, size) = match self.rotation {
            0 => ([x0, y1], [1.0, 0.0], [0.0, 1.0], [width, height]),
            90 => ([x0, y0], [0.0, 1.0], [-1.0, 0.0], [height, width]),
            180 => ([x1, y0], [-1.0, 0.0], [0.0, -1.0], [width, height]),
            _ => ([x1, y1], [0.0, -1.0], [1.0, 0.0], [height, width]),
        };
        Ok(PageFrame {
            origin,
            right,
            up,
            size,
        })
    }
}

/// What was taken off the pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PicturedReport {
    pub fields: usize,
    pub marks: usize,
    pub links: usize,
}

impl PdfDocument {
    /// How a page lies on the screen.
    pub fn page_frame(&self, page: u32) -> Result<PageFrame> {
        self.validate_selection(&[page])?;
        self.info()?.pages[page as usize - 1].frame()
    }

    /// Replace the content of pages by pictures. Fields and marks of those pages are part
    /// of the picture and leave as objects; so do hidden page data and tags. Bookmarks and
    /// links that lead to the pages still work.
    pub fn with_pictured_pages(
        &self,
        pictures: Vec<PagePicture>,
    ) -> Result<(Self, PicturedReport)> {
        self.ensure_editable()?;
        let numbers = pictures.iter().map(|item| item.page).collect::<Vec<_>>();
        self.validate_selection(&numbers)?;
        let mut candidate = self.clone();
        crate::require_pdf_1_4(&mut candidate.document);
        let mut report = PicturedReport::default();
        let mut old = BTreeSet::new();
        let mut gone = BTreeSet::new();
        let mut pages = BTreeSet::new();
        let mut letters = Letters::default();
        let mut plans = Vec::with_capacity(pictures.len());
        for picture in pictures {
            let id = self.pages[picture.page as usize - 1];
            pages.insert(id);
            let page = self.document.get_dictionary(id)?;
            if let Ok(content) = page.get(b"Contents").and_then(Object::as_reference) {
                old.insert(content);
            }
            old.extend(references(&self.document, page, b"Contents"));
            let mut links = Vec::new();
            for value in annotations(&self.document, id) {
                let Ok(annotation) = resolve(&self.document, &value).as_dict() else {
                    continue;
                };
                let kind = annotation.get(b"Subtype").and_then(Object::as_name).ok();
                if kind == Some(b"Link") {
                    if clear(&self.document, annotation, &picture.closed) {
                        links.push(value);
                        continue;
                    }
                    report.links += 1;
                } else if kind == Some(b"Widget") {
                    report.fields += 1;
                } else {
                    report.marks += 1;
                }
                gone.extend(value.as_reference());
            }
            let frame = self.page_frame(picture.page)?;
            let content = picture_content(&frame, &picture, &mut letters)?;
            plans.push((id, picture.pixels, content, links));
        }
        let words = letters.embed(&mut candidate.document)?;
        for (id, pixels, content, links) in plans {
            let image = candidate.document.add_object(image(pixels)?);
            let content = candidate
                .document
                .add_object(Stream::new(Dictionary::new(), content));
            let mut page = dictionary! {
                "Type" => "Page",
                "Contents" => content,
                "Resources" => dictionary! {
                    "XObject" => dictionary! {"Picture" => image},
                    "Font" => dictionary! {"Words" => words},
                },
            };
            if !links.is_empty() {
                page.set("Annots", links);
            }
            let before = self.document.get_dictionary(id)?;
            for key in [b"Parent".as_slice(), b"UserUnit"] {
                if let Ok(value) = before.get(key) {
                    page.set(key, value.clone());
                }
            }
            for key in [b"MediaBox".as_slice(), b"CropBox", b"Rotate"] {
                if let Some(value) = structure::inherited(&self.document, id, key)? {
                    page.set(key, value.clone());
                }
            }
            *candidate.document.get_dictionary_mut(id)? = page;
        }
        forms::prune(&mut candidate.document, &gone)?;
        tags::prune(&mut candidate.document, &pages, &gone)?;
        catalog_mut(&mut candidate.document)?.remove(b"Threads");
        candidate.drop_unused()?;
        // A mark may still be named by another page or a script; then it is not gone.
        for id in &gone {
            if candidate.document.objects.contains_key(id) {
                return Err(Error::Refused(
                    "another part of the document still uses a field or mark of this page",
                ));
            }
        }
        let shared = old
            .iter()
            .filter(|id| candidate.document.objects.contains_key(id))
            .any(|id| !self.used_by_other_page(*id, &pages));
        if shared {
            return Err(Error::Refused(
                "another part of the document still uses the old page content",
            ));
        }
        let rebuilt = Self::from_document(candidate.document, false)?;
        if rebuilt.info()?.pages != self.info()?.pages {
            return Err(Error::Verification("page pictures changed the pages"));
        }
        Ok((rebuilt, report))
    }

    /// Write links and bookmarks that go to a page without an action, which says the same.
    /// Cleaning removes every action, also harmless ones.
    pub fn with_plain_links(&self) -> Result<Self> {
        self.ensure_editable()?;
        let mut candidate = self.clone();
        for (id, object) in &self.document.objects {
            let Ok(owner) = object.as_dict() else {
                continue;
            };
            let link = owner.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Link");
            let bookmark = owner.has(b"Title") && owner.has(b"Parent");
            if !(link || bookmark) || owner.has(b"Dest") {
                continue;
            }
            let Ok(action) = entry(&self.document, owner, b"A").as_dict() else {
                continue;
            };
            let kind = entry(&self.document, action, b"S").as_name().ok();
            if kind != Some(b"GoTo") || action.has(b"Next") {
                continue;
            }
            if let Ok(place) = action.get(b"D") {
                let place = place.clone();
                let owner = candidate.document.get_dictionary_mut(*id)?;
                owner.remove(b"A");
                owner.set("Dest", place);
            }
        }
        Ok(candidate)
    }

    /// Whether a page that keeps its content draws this stream as well.
    fn used_by_other_page(&self, stream: ObjectId, changed: &BTreeSet<ObjectId>) -> bool {
        self.pages
            .iter()
            .filter(|id| !changed.contains(id))
            .filter_map(|id| dictionary(&self.document, *id))
            .any(|page| {
                page.get(b"Contents").and_then(Object::as_reference).ok() == Some(stream)
                    || references(&self.document, page, b"Contents").contains(&stream)
            })
    }
}

/// Whether a link lies outside every closed box.
fn clear(document: &lopdf::Document, link: &Dictionary, closed: &[[f64; 4]]) -> bool {
    let Ok(values) = entry(document, link, b"Rect").as_array() else {
        return false;
    };
    let values = values
        .iter()
        .filter_map(|value| resolve(document, value).as_float().ok())
        .map(f64::from)
        .collect::<Vec<_>>();
    let [a, b, c, d] = values[..] else {
        return false;
    };
    let (left, right, bottom, top) = (a.min(c), a.max(c), b.min(d), b.max(d));
    closed
        .iter()
        .all(|[x0, y0, x1, y1]| right <= *x0 || left >= *x1 || top <= *y0 || bottom >= *y1)
}

fn picture_content(
    frame: &PageFrame,
    picture: &PagePicture,
    letters: &mut Letters,
) -> Result<Vec<u8>> {
    let pixels = [picture.pixels.width, picture.pixels.height].map(f64::from);
    if !picture.scale.is_finite() || picture.scale <= 0.0 {
        return Err(Error::Invalid("page picture scale"));
    }
    let size = pixels.map(|value| value / picture.scale);
    // Pixels are whole, so a picture may reach one pixel over the edge.
    let slack = 1.5 / picture.scale + 0.01;
    if (0..2).any(|axis| (size[axis] - frame.size[axis]).abs() > slack) {
        return Err(Error::Verification("the page picture has another shape"));
    }
    let across = frame.right.map(|value| value * size[0]);
    let up = frame.up.map(|value| value * size[1]);
    let mut content = format!(
        "q\n{:.5} {:.5} {:.5} {:.5} {:.5} {:.5} cm\n/Picture Do\nQ\n",
        across[0],
        across[1],
        up[0],
        up[1],
        frame.origin[0] - up[0],
        frame.origin[1] - up[1],
    )
    .into_bytes();
    if !picture.words.is_empty() {
        content.extend(letters.paint(&picture.words)?);
    }
    Ok(content)
}

fn image(pixels: PagePixels) -> Result<Stream> {
    let samples = (pixels.width as usize)
        .checked_mul(pixels.height as usize)
        .and_then(|count| count.checked_mul(if pixels.gray { 1 } else { 3 }))
        .filter(|count| *count > 0)
        .ok_or(Error::Invalid("page picture size"))?;
    let whole = if pixels.jpeg {
        pixels.data.starts_with(&[0xFF, 0xD8])
    } else {
        pixels.data.len() == samples
    };
    if !whole {
        return Err(Error::Invalid("page picture data"));
    }
    let mut stream = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image",
            "Width" => i64::from(pixels.width), "Height" => i64::from(pixels.height),
            "ColorSpace" => if pixels.gray { "DeviceGray" } else { "DeviceRGB" },
            "BitsPerComponent" => 8,
        },
        pixels.data,
    );
    if pixels.jpeg {
        stream.dict.set("Filter", "DCTDecode");
        stream.allows_compression = false;
    } else {
        stream.compress()?;
    }
    Ok(stream)
}
