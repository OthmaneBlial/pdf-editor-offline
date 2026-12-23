//! Commands that read and change the text pages already show.

use pdf_core::{Error, PageTextEdit, PdfDocument, Result, TextEdit, TextReplacement, TextStyle};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(clap::Args)]
pub(super) struct Edit {
    input: PathBuf,
    #[arg(long)]
    page: u32,
    /// Part of the paragraph to change. It must appear in only one place.
    #[arg(long, allow_hyphen_values = true)]
    find: String,
    /// New text for that part. The paragraph wraps again where needed.
    #[arg(long, allow_hyphen_values = true)]
    replace: Option<String>,
    /// Remove the whole paragraph.
    #[arg(long, conflicts_with_all = ["replace", "color", "size", "bold", "italic", "family", "move_by"])]
    delete: bool,
    /// Color of the paragraph as RRGGBB.
    #[arg(long, value_parser = color)]
    color: Option<[f32; 3]>,
    /// Letter size of the paragraph in points.
    #[arg(long)]
    size: Option<f64>,
    #[arg(long)]
    bold: Option<bool>,
    #[arg(long)]
    italic: Option<bool>,
    /// Write the paragraph in a built-in font.
    #[arg(long, value_parser = family)]
    family: Option<pdf_core::Family>,
    /// Move the paragraph right and up by this many points.
    #[arg(long, num_args = 2, value_names = ["RIGHT", "UP"], allow_hyphen_values = true)]
    move_by: Option<Vec<f64>>,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
pub(super) struct Replace {
    input: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    find: String,
    #[arg(long, allow_hyphen_values = true)]
    replace: String,
    #[arg(long)]
    match_case: bool,
    /// Leave longer words that contain the text alone.
    #[arg(long)]
    whole_words: bool,
    /// Pages to change, for example 1-3,7. All pages by default.
    #[arg(long)]
    pages: Option<String>,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

fn color(value: &str) -> std::result::Result<[f32; 3], String> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("write a color as RRGGBB, for example 1A4FA0".into());
    }
    let value = u32::from_str_radix(digits, 16).map_err(|error| error.to_string())?;
    Ok([16, 8, 0].map(|shift| (value >> shift & 255) as f32 / 255.0))
}

fn family(value: &str) -> std::result::Result<pdf_core::Family, String> {
    match value {
        "sans" => Ok(pdf_core::Family::Sans),
        "serif" => Ok(pdf_core::Family::Serif),
        "mono" => Ok(pdf_core::Family::Mono),
        _ => Err("choose sans, serif or mono".into()),
    }
}

pub(super) fn list(document: &PdfDocument, page: u32) -> Result<Value> {
    let mut text = document.page_text(page)?;
    for line in text.blocks.iter_mut().flat_map(|block| &mut block.lines) {
        // Too much detail to read.
        line.places.clear();
    }
    Ok(json!({ "page": page, "blocks": text.blocks }))
}

pub(super) fn edit(request: &Edit, password: Option<&str>) -> Result<Value> {
    let mut document = PdfDocument::open(&request.input, password)?;
    let text = document.page_text(request.page)?;
    if request.find.is_empty() {
        return Err(Error::Invalid("give a part of the text to change"));
    }
    let mut found = text.blocks.iter().filter_map(|block| {
        let text = block.text();
        // Line ends of the page need not be typed.
        let at = text.replace('\n', " ").find(&request.find)?;
        Some((block, text, at))
    });
    let (block, old, at) = found
        .next()
        .ok_or(Error::Refused("the text was not found on the page"))?;
    let end = at + request.find.len();
    let again = old.replace('\n', " ")[end..].contains(&request.find);
    if again || found.next().is_some() {
        return Err(Error::Refused(
            "the text appears more than once on the page; give a longer part",
        ));
    }
    let new = match &request.replace {
        _ if request.delete => String::new(),
        Some(replacement) => format!("{}{replacement}{}", &old[..at], &old[end..]),
        None => old.clone(),
    };
    let offset = request
        .move_by
        .as_deref()
        .map_or(Ok([0.0; 2]), <[f64; 2]>::try_from)
        .map_err(|_| Error::Invalid("a movement needs two numbers"))?;
    document.edit_page_text(&PageTextEdit {
        page: request.page,
        digest: text.digest,
        edits: vec![TextEdit {
            block: block.id,
            expected: old.clone(),
            text: new.clone(),
            style: TextStyle {
                color: request.color,
                size: request.size,
                bold: request.bold,
                italic: request.italic,
                family: request.family,
            },
            offset,
        }],
    })?;
    if !request.dry_run {
        document.save_new(&request.output)?;
    }
    Ok(json!({
        "operation": "edit-text", "page": request.page, "before": old, "after": new,
        "output": super::json_path(&request.output), "dry_run": request.dry_run,
    }))
}

pub(super) fn replace(request: &Replace, password: Option<&str>) -> Result<Value> {
    let mut document = PdfDocument::open(&request.input, password)?;
    let pages = match &request.pages {
        Some(pages) => super::selection::parse(Some(pages), document.page_count())?,
        None => Vec::new(),
    };
    let report = document.replace_text(&TextReplacement {
        find: request.find.clone(),
        replace: request.replace.clone(),
        match_case: request.match_case,
        whole_words: request.whole_words,
        pages,
    })?;
    if report.replaced == 0 {
        return Err(Error::Refused(if report.skipped == 0 {
            "the text was not found"
        } else {
            "the text was found, but it cannot be edited"
        }));
    }
    if !request.dry_run {
        document.save_new(&request.output)?;
    }
    Ok(json!({
        "operation": "replace-text", "report": report,
        "output": super::json_path(&request.output), "dry_run": request.dry_run,
    }))
}
