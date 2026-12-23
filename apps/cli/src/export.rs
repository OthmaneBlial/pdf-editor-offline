//! Protected copies, and files for use outside a PDF.

use pdf_convert::PictureFormat;
use pdf_core::{
    Error, PdfDocument, Protection, Result, TextFormat, read_pdf_bytes, write_new_bytes,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(clap::Args)]
pub(crate) struct ProtectArgs {
    input: PathBuf,
    /// Ask readers not to print. Needs an owner password.
    #[arg(long)]
    no_printing: bool,
    /// Ask readers not to copy text and pictures. Needs an owner password.
    #[arg(long)]
    no_copying: bool,
    /// Ask readers not to allow changes. Needs an owner password.
    #[arg(long)]
    no_changes: bool,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
pub(crate) struct OcrArgs {
    input: PathBuf,
    /// Languages as Tesseract names them, such as eng+fra.
    #[arg(long, default_value = "eng")]
    languages: String,
    /// Pages to read; all of them when omitted.
    #[arg(long)]
    pages: Option<String>,
    /// Also read pages that have text already.
    #[arg(long)]
    all: bool,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

/// One step of `ocr`: the picture of a page without text.
#[derive(clap::Args)]
pub(crate) struct ScanPageArgs {
    input: PathBuf,
    #[arg(long)]
    pages: Option<String>,
    #[arg(long)]
    page: Option<u32>,
    #[arg(long)]
    all: bool,
    #[arg(short, long)]
    output: PathBuf,
}

pub(crate) fn scan_page(args: &ScanPageArgs) -> Result<Value> {
    let (bytes, document) = readable(&args.input, None)?;
    document.ensure_editable()?;
    let Some(page) = args.page else {
        let pages = crate::selection::parse(args.pages.as_deref(), document.page_count())?;
        return Ok(json!({ "pages": pages }));
    };
    let frame = document.page_frame(page)?;
    let index = page as usize - 1;
    let failed = |_| Error::Invalid("a page could not be drawn");
    let layout = pdf_render::page_layout(&bytes, index).map_err(failed)?;
    if !args.all && pdf_convert::has_text(&layout) {
        return Ok(json!({ "has_text": true }));
    }
    let dpi = pdf_convert::reading_dpi(&frame);
    let image = pdf_render::render_page(&bytes, index, f32::from(dpi) / 72.0).map_err(failed)?;
    let png = pdf_convert::encode_picture(
        &image.rgba,
        image.width,
        image.height,
        PictureFormat::Png,
        Some(dpi),
    )
    .map_err(|_| Error::Invalid("a page picture could not be written"))?;
    write_new_bytes(&args.output, &png)?;
    Ok(json!({ "has_text": false, "dpi": dpi, "frame": frame }))
}

/// The last step of `ocr`: words from a file over the pages.
#[derive(clap::Args)]
pub(crate) struct AddWordsArgs {
    input: PathBuf,
    #[arg(long)]
    from: PathBuf,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

pub(crate) fn add_words(args: &AddWordsArgs) -> Result<Value> {
    let bytes = pdf_core::read_input_bytes(&args.from, pdf_core::MAX_INPUT_BYTES)?;
    let layers: Vec<pdf_core::WordLayer> =
        serde_json::from_slice(&bytes).map_err(|_| Error::Invalid("the word file is not valid"))?;
    let (_, mut document) = readable(&args.input, None)?;
    let words = document.add_words(&layers)?;
    if !args.dry_run {
        document.save_new(&args.output)?;
    }
    Ok(json!({ "words": words, "pages": layers.len() }))
}

/// Pages are drawn and words are added in bounded children; Tesseract runs beside them, one
/// page at a time, with a time limit of its own.
pub(crate) fn ocr(args: &OcrArgs, json_requested: bool) -> Result<ExitCode> {
    let reader = pdf_convert::Reader::find().ok_or(Error::Refused(
        "Tesseract is not installed; this command needs it",
    ))?;
    let languages = args
        .languages
        .split('+')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if languages
        .iter()
        .any(|language| !reader.languages.contains(language))
    {
        return Err(Error::Refused(
            "a language is not installed; see tesseract --list-langs",
        ));
    }
    if !args.dry_run && args.output.exists() {
        return Err(Error::OutputExists(args.output.clone()));
    }
    let place = tempfile::tempdir()?;
    let step = |name: &str, extra: Vec<OsString>| {
        let mut arguments = ["pdf-editor-offline", "--json", name]
            .map(OsString::from)
            .to_vec();
        arguments.extend(extra);
        // Behind this, a file name cannot be taken for an option.
        arguments.extend([OsString::from("--"), args.input.clone().into()]);
        crate::isolation::step(arguments, json_requested)
    };
    let option = |name: &str, value: &dyn AsRef<std::ffi::OsStr>| {
        let mut option = OsString::from(name);
        option.push("=");
        option.push(value);
        option
    };
    let picture = |page: u32| place.path().join(format!("{page}.png"));
    let mut extra = vec![option("--output", &picture(0))];
    if let Some(pages) = &args.pages {
        extra.push(option("--pages", pages));
    }
    let found = match step("ocr-page", extra) {
        Ok(found) => found,
        Err(code) => return Ok(code),
    };
    let wrong = || Error::Invalid("unexpected reply of a step");
    let pages: Vec<u32> = serde_json::from_value(found["pages"].clone()).map_err(|_| wrong())?;
    let (mut layers, mut skipped) = (Vec::new(), 0usize);
    for page in pages {
        let path = picture(page);
        let mut extra = vec![
            option("--output", &path),
            option("--page", &page.to_string()),
        ];
        if args.all {
            extra.push("--all".into());
        }
        let drawn = match step("ocr-page", extra) {
            Ok(drawn) => drawn,
            Err(code) => return Ok(code),
        };
        if drawn["has_text"] == true {
            skipped += 1;
            continue;
        }
        let frame = serde_json::from_value(drawn["frame"].clone()).map_err(|_| wrong())?;
        let dpi = serde_json::from_value(drawn["dpi"].clone()).map_err(|_| wrong())?;
        let png = std::fs::read(&path)?;
        std::fs::remove_file(&path)?;
        let words = reader.read(png, dpi, &languages, &frame)?;
        if !words.is_empty() {
            layers.push(pdf_core::WordLayer { page, words });
        }
    }
    if layers.is_empty() {
        return Err(Error::Refused(if skipped > 0 {
            "no words were added; pages with text are left alone unless --all is given"
        } else {
            "no words were recognized"
        }));
    }
    let from = place.path().join("words.json");
    let list =
        serde_json::to_vec(&layers).map_err(|_| Error::Invalid("the words cannot be written"))?;
    std::fs::write(&from, list)?;
    let mut extra = vec![option("--from", &from), option("--output", &args.output)];
    if args.dry_run {
        extra.push("--dry-run".into());
    }
    let added = match step("ocr-words", extra) {
        Ok(added) => added,
        Err(code) => return Ok(code),
    };
    let data = json!({
        "operation": "ocr", "words": added["words"], "pages": added["pages"],
        "pages_with_text_skipped": skipped, "output": args.output.to_string_lossy(),
        "dry_run": args.dry_run,
    });
    Ok(if json_requested {
        crate::output_json(&json!({"ok": true, "data": data}), false, 0)
    } else {
        crate::output_json(&data, true, 0)
    })
}

#[derive(clap::Args)]
pub(crate) struct RedactArgs {
    input: PathBuf,
    /// A box as PAGE:LEFT,BOTTOM,RIGHT,TOP in points from the lower left corner. Repeatable.
    #[arg(long = "area", value_parser = area)]
    areas: Vec<pdf_convert::Area>,
    /// Words to cover wherever they are written. Repeatable.
    #[arg(long = "find")]
    phrases: Vec<String>,
    #[arg(long)]
    match_case: bool,
    /// Cover all email addresses.
    #[arg(long)]
    emails: bool,
    /// Cover all numbers with 8 digits or more.
    #[arg(long)]
    numbers: bool,
    /// Pages to search; all of them when omitted.
    #[arg(long)]
    pages: Option<String>,
    /// Dots per inch of the new page pictures, from 72 to 300.
    #[arg(long, default_value_t = 200)]
    dpi: u16,
    /// Do not keep the other words of these pages searchable.
    #[arg(long)]
    pictures_only: bool,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long)]
    dry_run: bool,
}

fn area(text: &str) -> std::result::Result<pdf_convert::Area, String> {
    let wrong = || "write PAGE:LEFT,BOTTOM,RIGHT,TOP, such as 2:50,700,300,720".to_owned();
    let (page, numbers) = text.split_once(':').ok_or_else(wrong)?;
    let numbers = numbers
        .split(',')
        .map(|number| number.trim().parse::<f64>().map_err(|_| wrong()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(pdf_convert::Area {
        page: page.trim().parse().map_err(|_| wrong())?,
        rectangle: numbers.try_into().map_err(|_| wrong())?,
    })
}

pub(crate) fn redact(args: &RedactArgs) -> Result<Value> {
    let (bytes, document) = readable(&args.input, None)?;
    let search = pdf_convert::AreaSearch {
        phrases: args.phrases.clone(),
        match_case: args.match_case,
        emails: args.emails,
        numbers: args.numbers,
    };
    let mut areas = args.areas.clone();
    let drawn = areas.len();
    if !search.phrases.is_empty() || search.emails || search.numbers {
        for page in crate::selection::parse(args.pages.as_deref(), document.page_count())? {
            areas.extend(pdf_convert::find_areas(&bytes, page, &search)?);
        }
        if areas.len() == drawn {
            return Err(Error::Refused("nothing was found, so no file was made"));
        }
    }
    let request = pdf_convert::AreaRedaction {
        areas,
        dpi: args.dpi,
        searchable: !args.pictures_only,
    };
    let (copy, report) = pdf_convert::redact_areas(&document, &request)?;
    if !args.dry_run {
        copy.save_new(&args.output)?;
    }
    Ok(json!({
        "operation": "redact_areas", "found": request.areas.len() - drawn, "report": report,
        "output": args.output.to_string_lossy(), "dry_run": args.dry_run,
    }))
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum Picture {
    Png,
    Jpeg,
}

#[derive(clap::Args)]
pub(crate) struct PagesArgs {
    input: PathBuf,
    /// Pages to export; all of them when omitted.
    #[arg(long)]
    pages: Option<String>,
    #[arg(long, value_enum, default_value = "png")]
    format: Picture,
    /// Dots per inch.
    #[arg(long, default_value_t = 150)]
    dpi: u16,
    /// JPEG quality from 1 to 100.
    #[arg(long, default_value_t = 85)]
    quality: u8,
    /// New folder for the files.
    #[arg(long)]
    output_dir: PathBuf,
}

#[derive(clap::Args)]
pub(crate) struct PicturesArgs {
    input: PathBuf,
    /// Pages to search; all of them when omitted.
    #[arg(long)]
    pages: Option<String>,
    /// New folder for the files.
    #[arg(long)]
    output_dir: PathBuf,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum Text {
    Plain,
    Markdown,
}

#[derive(clap::Args)]
pub(crate) struct TextArgs {
    input: PathBuf,
    /// Pages to export; all of them when omitted.
    #[arg(long)]
    pages: Option<String>,
    #[arg(long, value_enum, default_value = "markdown")]
    format: Text,
    #[arg(short, long)]
    output: PathBuf,
}

pub(crate) fn protect(args: &ProtectArgs, password: Option<&str>) -> Result<Value> {
    let text = password.ok_or(Error::Refused(
        "give the new password with --password-stdin; a second line is the owner password",
    ))?;
    let mut lines = text.lines();
    let protection = Protection {
        open_password: lines.next().unwrap_or_default().to_owned(),
        owner_password: lines.next().unwrap_or_default().to_owned(),
        allow_printing: !args.no_printing,
        allow_copying: !args.no_copying,
        allow_changes: !args.no_changes,
    };
    let bytes = PdfDocument::open(&args.input, None)?.protected_bytes(&protection)?;
    if !args.dry_run {
        write_new_bytes(&args.output, &bytes)?;
    }
    Ok(json!({
        "operation": "protect", "encryption": "AES-256",
        "opens_without_password": protection.open_password.is_empty(),
        "printing": protection.allow_printing, "copying": protection.allow_copying,
        "changes": protection.allow_changes,
        "output": args.output.to_string_lossy(), "dry_run": args.dry_run,
    }))
}

pub(crate) fn unprotect(
    input: &Path,
    output: &Path,
    dry_run: bool,
    password: Option<&str>,
) -> Result<Value> {
    let password = password.unwrap_or_default();
    let copy = PdfDocument::open(input, Some(password))?.unprotected(password)?;
    if !dry_run {
        copy.save_new(output)?;
    }
    Ok(json!({
        "operation": "unprotect", "page_count": copy.page_count(),
        "output": output.to_string_lossy(), "dry_run": dry_run,
    }))
}

/// The bytes of a file and the document in them.
pub(crate) fn source(input: &Path, password: Option<&str>) -> Result<(Vec<u8>, PdfDocument)> {
    let bytes = read_pdf_bytes(input)?;
    let document = PdfDocument::from_bytes(&bytes, password)?;
    Ok((bytes, document))
}

fn readable(input: &Path, password: Option<&str>) -> Result<(Vec<u8>, PdfDocument)> {
    let bytes = read_pdf_bytes(input)?;
    let document = PdfDocument::from_bytes(&bytes, password)?;
    let info = document.info()?;
    if info.encrypted {
        return Err(Error::Refused(
            "make a copy without a password first, with the unprotect command",
        ));
    }
    let bytes = if info.repaired {
        document.verified_bytes()?
    } else {
        bytes
    };
    Ok((bytes, document))
}

fn new_folder(path: &Path) -> Result<()> {
    std::fs::create_dir(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::OutputExists(path.to_owned())
        } else {
            Error::Io(error)
        }
    })
}

pub(crate) fn picture_error(error: pdf_convert::Error) -> Error {
    crate::image_error(error)
}

pub(crate) fn pages(args: &PagesArgs, password: Option<&str>) -> Result<Value> {
    use pdf_worker::document::{MAX_EXPORT_DPI, MIN_EXPORT_DPI};
    if !(MIN_EXPORT_DPI..=MAX_EXPORT_DPI).contains(&args.dpi) {
        return Err(Error::Invalid("--dpi goes from 36 to 600"));
    }
    if !(1..=100).contains(&args.quality) {
        return Err(Error::Invalid("--quality goes from 1 to 100"));
    }
    let format = match args.format {
        Picture::Png => PictureFormat::Png,
        Picture::Jpeg => PictureFormat::Jpeg(args.quality),
    };
    let (bytes, document) = readable(&args.input, password)?;
    let pages = crate::selection::parse(args.pages.as_deref(), document.page_count())?;
    new_folder(&args.output_dir)?;
    let mut files = Vec::new();
    for page in pages {
        let image = pdf_render::render_page(&bytes, page as usize - 1, f32::from(args.dpi) / 72.0)
            .map_err(|error| match error {
                pdf_render::RenderError::OutputTooLarge => {
                    Error::Limit("a page is too large for this resolution; use a lower --dpi")
                }
                _ => Error::Refused("a page could not be drawn"),
            })?;
        let file = pdf_convert::encode_picture(
            &image.rgba,
            image.width,
            image.height,
            format,
            Some(args.dpi),
        )
        .map_err(picture_error)?;
        let name = format!("page-{page:04}.{}", format.extension());
        write_new_bytes(&args.output_dir.join(&name), &file)?;
        files.push(
            json!({"page": page, "file": name, "width": image.width, "height": image.height}),
        );
    }
    Ok(json!({
        "operation": "export-pages", "dpi": args.dpi, "files": files,
        "output_dir": args.output_dir.to_string_lossy(),
    }))
}

pub(crate) fn pictures(args: &PicturesArgs, password: Option<&str>) -> Result<Value> {
    let (bytes, document) = readable(&args.input, password)?;
    let pages = crate::selection::parse(args.pages.as_deref(), document.page_count())?;
    new_folder(&args.output_dir)?;
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut left_out = 0;
    for page in pages {
        let found = pdf_render::page_pictures(&bytes, page as usize - 1)
            .map_err(|_| Error::Refused("the pictures of a page could not be read"))?;
        left_out += found.left_out;
        let mut number = 0;
        for picture in found.items {
            let file = pdf_convert::encode_picture(
                &picture.rgba,
                picture.width,
                picture.height,
                PictureFormat::Png,
                None,
            )
            .map_err(picture_error)?;
            // A logo on every page is one picture.
            if !seen.insert(pdf_worker::payload_fingerprint(&file)) {
                continue;
            }
            number += 1;
            let name = format!("page-{page:04}-{number:02}.png");
            write_new_bytes(&args.output_dir.join(&name), &file)?;
            files.push(
                json!({"page": page, "file": name, "width": picture.width, "height": picture.height}),
            );
        }
    }
    Ok(json!({
        "operation": "extract-images", "files": files, "left_out": left_out,
        "output_dir": args.output_dir.to_string_lossy(),
    }))
}

pub(crate) fn text(args: &TextArgs, password: Option<&str>) -> Result<Value> {
    let document = PdfDocument::open(&args.input, password)?;
    let pages = crate::selection::parse(args.pages.as_deref(), document.page_count())?;
    let (format, name) = match args.format {
        Text::Plain => (TextFormat::Plain, "plain"),
        Text::Markdown => (TextFormat::Markdown, "markdown"),
    };
    let text = document.export_text(&pages, format)?;
    write_new_bytes(&args.output, text.as_bytes())?;
    Ok(json!({
        "operation": "export-text", "format": name, "pages": pages, "bytes": text.len(),
        "output": args.output.to_string_lossy(),
    }))
}
