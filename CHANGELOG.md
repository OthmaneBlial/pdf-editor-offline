# Changelog

## 4.0.0-preview.5 — 23 December 2026

Most of this version is the work of [ChaimaaAouloul](https://github.com/ChaimaaAouloul), in
[pull request 56](https://github.com/OthmaneBlial/pdf-editor-offline/pull/56). Thank you.
The npm package holds the command line program; the desktop app is built from this source.

- Edit the text of existing PDFs in place: click a paragraph, title or table cell on
  the page and type. Lines wrap, justify and align as before, and the preview shows
  the lines the page will have. Font, size, color, bold, italic and position can
  change. Fonts without the needed letters fall back to bundled Liberation fonts.
  Replace a word in the whole document. Same features in the CLI: `list-text`,
  `edit-text` and `replace-text`. Right-to-left, vertical and scanned text is refused.
- Redesign the desktop app: tools beside the page, continuous pages, light theme by
  default with a dark one, command search, a simple color picker.
- Add text, drawings, images and page numbers to tagged PDFs (most Word exports) and
  to pages that leave graphics states open. Both were refused before.
- Open damaged PDFs: files cut short, with a wrong or missing cross-reference table, or
  with references to missing objects. The app says so, and the original stays unchanged.
- Add text in the bundled Sans, Serif and Mono fonts, upright on turned pages, in a
  frame that grows with the text. A click on the page moves the frame there.
- Select words on the page with the mouse, by word, by line or all of them, then copy,
  highlight, underline or strike them out. The marks are ordinary PDF annotations. A
  marker mode highlights each text you drag over. New CLI command: `mark-text`.
- Make files smaller: store photos and scans with a chosen quality and resolution, and see
  the size before and after. Text, drawings and masks stay exact, and pictures that would
  not get clearly smaller stay as they are. In the CLI: `compress --image-quality 75
  --image-dpi 150`.
- Keep drawn signatures for other documents, if you ask for it: click one, then drag it to
  its place. They stay in a private file on your computer.
- Draw arrows.
- Read check marks and other symbols of the Zapf Dingbats font as text, for search, copying
  and export.
- Show every search result on the page and scroll to it. Place notes with a click, and
  choose notes and marks on the page or in the list.
- Arrange pages in an overview: select several, drag them, rotate, duplicate, extract or
  delete them, and insert another PDF. New CLI command: `insert-pages`.
- Merge, split, extract, delete, duplicate and reorder real documents. Bookmarks, links,
  named places, form fields, layers, tags and page labels follow their pages; before,
  such files were refused. Extracted files no longer carry objects of other pages.
- Protect a copy with a password (AES-256), with optional limits on printing, copying and
  changes. Open a copy of a protected document without its password, to edit it. New CLI
  commands: `protect` and `unprotect`.
- Export pages as PNG or JPEG, the pictures inside a document as PNG, and its text as
  Markdown or plain text, for all or some pages. New CLI commands: `export-pages`,
  `extract-images` and `export-text`.
- Redact any page: draw black boxes, or cover every place where some words, all email
  addresses or all long numbers are written, also with spaced letters and words broken at
  the end of a line. The page becomes a picture, nothing stays under the boxes, and the other
  words can still be searched. The finished copy is opened and checked before you get it. New
  CLI command: `redact-areas`.
- Read the text in scanned pages, so that you can search, select and copy it. This uses an
  installed Tesseract on your own computer, in the languages it has. New CLI command: `ocr`.
- Search finds phrases with the spaces you see on the page, also across lines. Before, many
  documents gave words run together, and some could not be searched at all. `extract-text`
  and `search` in the CLI use the same text.
- Write headers and footers with your own words, page numbers and the page count, and put
  a watermark such as DRAFT over or behind the pages. New CLI command: `watermark`, and
  `number-pages --text`.
- Read, add, rename, move and delete bookmarks, list every note and mark of the document,
  and follow links by clicking them. Web addresses are copied, never opened. New CLI
  commands: `list-bookmarks` and `set-bookmarks`.
- Fill in forms on the page: click a field, type, and press Tab for the next one. Fields that
  other programs left without a usable picture now work, as do fields with one box per
  letter, lists that accept an answer of their own, formatted text, and forms with scripts
  or an XFA copy. Scripts do not run. Long answers are written smaller, or refused when
  they would be hard to read. Before, most real forms were refused.
- Flatten a form, so the answers become ordinary page content, or flatten marks. New CLI
  command: `flatten`.
- Desktop packages: `.deb` and AppImage for Linux, `.msi` and `.zip` for Windows, `.dmg`
  for macOS, with an application icon. On Linux and Windows the program is offered under
  "Open with" for PDF files. The packages have no developer signature.
- Delete, extract and reorder pages of documents with more than about 120 bookmarks in a
  row. This was refused by mistake.
- Show highlights of other programs without hiding the marked words.
- Show file names and ages when unsaved work can be recovered.
- Read the text of a page with millions of letters in a small part of the memory. On a Mac
  the program could stop with such a page.
- Offer only real languages for reading scans. Tesseract from Homebrew also lists `snum`,
  which reads serial numbers.

- Add native typed and image visual signature modes through the existing overlay
  workflows, retaining active font/redaction drafts and guarded durable history.
  These add artwork, without certificate signing or personal asset storage.

- Remove complete selected plain/Flate RGB/Gray8 image assets and supported masks
  into source-bound verified new copies through core, isolated CLI/worker and
  native controls. All shared uses must be selected; unsupported carriers refuse.
  Use one aggregate inherited-resource traversal budget across all pages.
- Change supported original text to standard faces or complete static TrueType
  fonts, with explicit width acknowledgement and repeat Unicode editing after
  save/reopen. Correct CID-keyed OpenType CFF rendering; chosen CFF export remains
  unfinished.
- Add supported permanent ASCII text redaction with actual-byte verification,
  and harden Unicode expansion and CMap range/origin handling.

## 4.0.0-preview.4 — 13 October 2026

Published native CLI and npm package, with verified builds and HTTPS global
installs on all five platforms. The tag also contains native desktop source;
desktop installers are not included. [Publication evidence](docs/NATIVE_RELEASE_PREVIEW4.md).

- Keep image-replacement Apply/Discard controls visible in small windows with long filenames; wait for the real worker-read lifecycle in the interaction test.
- Separate child deadline testing from fixture-setup time while retaining production subprocess limits.

- Add atomic upright page-numbering batches through the core, bounded CLI/worker and durable native history, with one covering font and verified new-copy saving.
- Replace one source-bound direct image draw while preserving shared occurrences, original transforms and untouched content bytes. Old image objects remain; this is ordinary editing, not secure deletion.
- Extend guarded original-text editing to twelve standard Latin faces with explicit width-change policy; add original text size, position and DeviceRGB properties. Raw operand splicing fixes rounding of untouched high-precision content operands.

- Consume pending `W`/`W*` clipping paths inside the original graphics-state wrapper before inserting an image. The old suffix hid inserted pixels in the native renderer; failed-before/passed-after tests preserve original objects and verify pinned Poppler equivalence. CI runs the independent image-core gate explicitly.

- Draw visual signatures as separate bounded pen strokes and round dots through the shared core/worker/CLI artwork format and native Sign menu. Pen lifts never create connecting lines; all strokes apply as one durable edit with Undo/Redo and verified new-copy saving. Overflow blocks Apply without truncation. This is visual artwork, not certificate signing, identity verification or tamper protection.

- Edit supported existing Courier text operands through core, isolated worker, CLI and native selection/replacement controls. Exact source/stream identities, proven character mappings and unchanged text advances guard the first ASCII tier; stale requests and competing canvas tools retain drafts. Durable Undo/Redo and verified new copies are covered. This changes active content rather than adding an overlay, but retains original streams and is not secure erasure.

- Insert supported PNG/JPEG images on existing pages through core, converter, CLI, worker and native canvas. Placement/move/resize, quarter-turn rotation, retained drafts, durable history and verified new copies are implemented. Tiny dimensions that collapse in PDF number encoding are refused atomically. Image, text and drawing dialogs cannot compete for the canvas; existing-image replacement remains open.

- Add bounded rectangles, ellipses, lines and freehand paths through core, CLI, isolated worker and native canvas controls. Drawing drafts survive tool changes until explicit discard, enter durable Undo/Redo history on Apply, and save to verified new copies. Collapsed serialized bounds and opacity underflow are refused atomically. Shapes add content; filled rectangles are not secure redaction.

- Consume pending clipping paths inside the original-content graphics wrapper before adding text. Native and independent-reader regressions confirm that old clipping state cannot hide the new overlay.

- Place new text-overlay drafts on the actual page canvas with drag creation, move/eight resize handles, optional snapping and keyboard nudges. Numeric controls and draft protection remain available.
- Open supported password-protected PDFs through an explicit masked, read-only session. Ciphertext is retained; credentials and decrypted document snapshots are excluded from recovery. Four standard encryption tiers have independent-reader checks.
- Split guarded PDF page ranges through core, CLI and native batch tabs. The desktop journals the whole new tab batch before success; CLI publication reports exact partial failures. Splitting preserves source/history and is not privacy cleanup.

- Added native sticky-note discovery and guarded add/edit/remove through the document worker, with bounded replies, core-supplied eligibility, durable history, confirmation and retained drafts. Existing appearance/geometry and original files are preserved; ordinary removal is not secure erasure.

- Protect unapplied metadata, form, note and text-overlay drafts when closing clean tabs. Save As records applied document changes; explicit draft discard and quitting keep that boundary clear.

- Added bounded Unicode page-text overlays through the core, isolated CLI and worker, with explicit covering fonts, color, size and alignment. Original artwork/resources are retained, overflow is refused, and the command reports that it neither edits existing text nor securely erases it. Real before/after PDF exports and reproducible commands are documented.

- Render seven standard Text annotation icons when AP is absent, with original vector artwork, intrinsic upright/fixed-screen-size behavior and explicit-appearance precedence. Native footprint preservation and pinned Poppler semantics are tested; popup interaction and identical artwork across readers are not claimed.

- Added ordered native PDF merging through the isolated worker. The guarded simple-catalog tier creates a separate journaled unsaved tab, preserves source files and history, and verifies saved output against independent text, geometry and pixel checks. Native picker interaction remains a manual review gate.

- Render standard FileAttachment icons when an explicit appearance is absent, using original vector artwork with guarded geometry, color, opacity and annotation flags. Native preservation checks and pinned Poppler comparisons cover their visible removal during targeted cleanup.

- Raise legacy PDF headers to 1.4 when generating ActualText appearances, preserving newer headers and catalog version declarations. Failed font/value edits leave the source version unchanged.

- Added Unicode multiline form layout and native multiline input, preserving logical breaks and wrapping without splitting grapheme clusters. Paragraph-aware bidi shaping, fit limits and atomic overflow refusals share the existing font/publisher path. Real isolated native history/save output passes pinned structure/text/pixel checks.

- Added targeted full-rewrite sanitization to the core, isolated CLI/worker and native editor. Supported metadata, file associations and actions are removed into a separate verified copy; native copies are journaled before acknowledgement. Retained private aliases and unsupported structures are refused. Reports explicitly do not certify privacy or secure redaction.

- Added indexed dropdown, single-select and multi-select list filling to the core, isolated CLI/worker and native form dialog. Display labels and export values remain distinct; mixed button/text/choice edits commit together with durable undo/redo. Unsupported free-entry combos and layouts are refused.

- Bound the complete generated text appearance before publication, including retained drawing operators, so a successful fill cannot exceed the editor's own appearance-work limit. Oversized candidates leave the source unchanged.

- Added guarded single-line text form filling with explicit covering TrueType or static CID-keyed CFF1 fonts, shaped embedded appearances, logical Unicode values/mappings, fit checks and atomic refusals. The isolated CLI and desktop support text changes and mixed button/text history transactions; choice and advanced text fields remain separate stages.

- Preserve PDF text strings consistently across form names/values, metadata, notes and attachment filenames. Undefined PDFDocEncoding bytes and malformed Unicode now fail explicitly instead of silently dropping or replacing characters; valid UTF-16 and UTF-8 BOM strings retain supplementary characters.

- Added native form-field discovery and eligible checkbox/radio controls, including keyboard activation, durable apply/undo/redo, verified saving, stale/tab/save guards and retained error drafts. Unsupported fields remain read-only; real window review remains separate from automated interaction tests.

- Added bounded AcroForm discovery and transactional checkbox/radio filling to the core, isolated CLI and path-free worker. Existing appearance streams are preserved; incomplete field/widget graphs and unsupported semantics are refused. Text/choice generation remains open. Added real subprocess and pinned qpdf/Poppler structure/pixel gates.
- Corrected npm concurrent-install verification: after a metadata race, reopen and hash the complete pinned binary again, accepting only a stable result. Persistent changes and tampered bytes remain refused. The failed preview 2 tag is preserved; the correction requires a new release version.

- Added guarded page duplication to the Rust API, isolated CLI and desktop organizer/palette. Copies follow their originals with independent page dictionaries, preserved inherited geometry/resources, durable undo/redo and stale-selection guards. Dedicated qpdf/Poppler gates check saved text, boxes and pixels; unsupported structures are refused.
- Isolated every current CLI document command in a bounded self-hosted child, preserving public formats, password stdin, native paths and verified no-clobber output. Added large text/JSON reply domains and supervisor-death cleanup.
- Corrected the Windows test step to stop on any Cargo failure, and retained the real metadata byte-limit test with a Unicode input that fits the OS command-line budget.
- Corrected Windows private-journal file creation after actual CI exposed an owner/DACL mismatch. Added explicit owner/private permissions at creation, unchanged-file refusal checks and embedded-NUL path rejection.
- Added guarded desktop page-range extraction into a new unsaved tab and confirmed deletion with durable history, stale-selection refusal and failure preservation. CLI and desktop now share bounded range parsing.
- Added durable desktop document/history recovery, explicit retained-session restore/discard controls, and retry/cancel handling for interrupted save acknowledgements. Originals and exported copies are never deleted by journal cleanup.
- Brought the original vector logo into the native header and moved community guidance into `.github/` to keep the root focused on the Rust workspace.
- Made the native Rust workspace the current source: desktop, CLI, document core, renderer, image converter, worker infrastructure, and independent evidence tools.
- Added guarded page organization, basic sticky-note operations, document-property editing, supported PNG/JPEG import, text search, and verified no-clobber copies.
- Refined the native desktop with ivory/forest themes, bundled licensed fonts, page thumbnails, tabs, history, and real workflow screenshots.
- Published documentation in nine languages with explicit preview limits.
- Archived the previous source before removing obsolete runtime, build, test, and release wiring. Moved the immutable synthetic corpus to `tests/fixtures/pdfs`.

This preview does not yet provide full feature parity. See [native status](docs/RUST_STATUS.md) and [migration gates](docs/MIGRATION_MATRIX.md).

## Earlier releases

Historical release notes and their original implementation remain available in [GitHub Releases](https://github.com/OthmaneBlial/pdf-editor-offline/releases) and the [pre-cleanup source](https://github.com/OthmaneBlial/pdf-editor-offline/tree/recovery-before-native-cleanup-20261012). Their capabilities and installation paths do not describe the native source.
