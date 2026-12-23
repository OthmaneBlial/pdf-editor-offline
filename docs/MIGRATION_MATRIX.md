# Rust migration matrix

Updated: 2026-12-23. The current source is native Rust; the previous implementation is preserved at [the recovery tag](https://github.com/OthmaneBlial/pdf-editor-offline/tree/recovery-before-native-cleanup-20261012).

**Partial** means a usable source subset exists, while the full family/parity gate remains open. **Pending** means the required workflow has no current replacement here. P0/P1/P2 schedule work; they do not authorize dropping a capability. Historical implementation and test names belong to the recovery tree. The inventory below preserves required behavior without obsolete current-source paths.

## What works in the current source

Every row is **Partial** against the full inventory below. The tests behind it are listed in
[native status](RUST_STATUS.md), the limits in [known limitations](KNOWN_LIMITATIONS.md) and
the measurements in [benchmarks](RUST_BENCHMARKS.md).

| Family | Works now | Still open |
| --- | --- | --- |
| Open/inspect | bounded parser, repair of cut or damaged files, geometry and security inspection, password opening | custom security handlers; signatures are detected, not verified |
| Render/navigate | Hayro rendering in a worker process, continuous and two-page views, page cache, thumbnails, bookmarks and links | complete font and transparency fidelity |
| Save As | verified new copy, never over an existing file, retry after a failure | saving in place, power-loss tests on every platform |
| Undo/redo and recovery | every edit is one step in a history that survives a crash | expiry of old recovery files |
| Page organization | overview with selection, dragging, rotation, duplication, extraction, deletion and insertion of another PDF; merge and split | tags and attachments of a second file |
| Watermark, numbers | text watermark, page numbers in header or footer | free header and footer text |
| Existing text | paragraphs, titles and cells edited on the page with wrapping and restyling, replace in the whole document | right-to-left, vertical and scanned text; blocks below do not move |
| New text, drawings, images | text frames, shapes, arrows, freehand, image insertion and replacement | editing them again after saving |
| Comments and marks | notes, highlight, underline, strikeout, on the page and in a list | shapes, stamps and free text as PDF comments |
| Forms | text, comb, check boxes, radio buttons, lists and free entry, filled in on the page; flatten | scripts, XFA, password and file fields |
| Signatures | drawn, typed and image signatures as artwork; drawn ones can be kept for later | certificate signing and verification |
| Password | open, protect with AES-256 and limits, unprotected copy | public-key security |
| Redaction | boxes, words, email addresses and long numbers; affected pages become pictures; the copy is checked | words inside scans have to be covered by hand |
| Cleanup | properties, XMP, attachments and actions removed from a copy | broader profiles |
| OCR | scanned pages read with the Tesseract program on the computer | the program has to be installed; no correction view |
| Export | PNG and JPEG pages, pictures, Markdown and plain text | HTML, SVG, EPUB and Office files, PDF/A |
| Compression | lossless streams; photos and scans stored again with a chosen quality and resolution | CMYK and black and white pictures |
| CLI | every operation above, JSON reports, dry run, completions | batches over several files |
| Packages | .deb and .AppImage, .msi and .zip, .dmg, each built and opened by one workflow | code signing; no result for macOS yet, since GitHub gave the trial runs no macOS machine |

## Full acceptance inventory

| Feature family | Required native replacement and preservation gate | Full parity | Priority / risk |
| --- | --- | --- | --- |
| Open and inspect PDF | Native bounded parser; page geometry/version/resources/password handling; original unchanged; explicit malformed-input errors | Partial: bounded inspection, repair of cut and damaged files, password opening; custom security handlers remain open | P0 / parser denial of service |
| Render and navigate | Actual Rust-owned rendering, page cache, zoom/scroll/thumbnails/search/navigation, Unicode/font fidelity | Partial: native renderer in a worker process, continuous and two-page views, bounded cache, thumbnails, search marks, bookmarks and links; full fidelity remains open | P1 / fidelity and latency |
| Save As/export | Write verified temporary output; atomic replacement without overwriting original prematurely; permission/locking/read-only errors | Partial: verified new-copy saving and picture, Markdown and text exports; saving in place and power-loss gates remain open | P0 / document loss |
| Undo/redo | One documented history model for overlays and document edits; redo invalidation; failed commands leave no partial state | Partial: supported document edits share durable snapshot history; broader workflows/manual recovery remain open | P0 / inconsistent document state |
| Recovery/storage cleanup | Native recovery journal/copies, restoration/previews, expiry, full sidecar inventory and confirmed deletion | Partial: durable desktop snapshots/history/save intents; explicit session restore/discard; no automatic expiry or full external sidecar cleanup | P0 / sensitive orphan files |
| Merge/split/extract | Copy pages/resources safely; deterministic user selection semantics; remap bookmarks/links/widgets or explicit refusal/warning | Done in source: merge, insert, split, extract, delete, duplicate and reorder keep bookmarks, links, named places, form fields, layers and labels; tags and attachments of a second file are left out, as documented | P1 / silent structure loss |
| Delete/duplicate/reorder/reverse | Page tree editing with index validation and preserved/remapped destinations | Done in source: bookmarks, links, named places, fields and tags that lead to removed pages are removed, the rest follows its pages | P1 / dangling references |
| Rotation/crop/resize | Distinguish page rotation, media/crop boxes and content transforms; preserve coordinate mapping | Partial: page rotation/crop and native coordinate mapping; general resize remains open | P1 / misplaced content |
| Insert blank/import pages | Validate dimensions/import ranges, copy reachable resources, preserve imported structure or warn | Done in source: blank pages and pages of another PDF, with bookmarks, links, form fields and layers; tags and attachments are left out, as documented | P1 / resource collisions |
| Blank/duplicate page detection | Bounded visual/content detection; user review before destructive removal | Pending | P1 / false deletion |
| Compression/repair | Lossless optimization first; explicit lossy tiers; reopen and compare; unsupported repair fails safely | Partial: lossless compression, repair of damaged files, and gray or RGB pictures stored again as JPEG with a chosen quality, resolution and size report | P1 / fidelity loss |
| Watermark/numbers/headers/footers | Overlay semantics, geometry/font/color/placement and page range validation | Partial: text watermark and page numbers; free header and footer text remains open | P1 / hidden or clipped text |
| Text insertion/rich text | Native text/font/color/alignment and layout; Unicode/RTL/CJK coverage; explicit overlay semantics | Partial: text frames with bundled or chosen fonts, wrapping and alignment; mixed styles in one frame remain open | P1 / font/layout fidelity |
| Existing-text replacement | Preserve/refine evidence-based refusal; true stream edits distinguished from replacement overlays; never claim arbitrary paragraph reflow | Partial: paragraphs edited on the page with wrapping, restyling, moving and document-wide replacement, in any embedded font with a fallback; right-to-left, vertical and scanned text is refused | P1 / irreversible content corruption |
| Font/text inspection/search | Native extraction and match geometry; font embedding/substitution warnings; search with result navigation/export | Partial: positioned text with word spaces, search marks on the page, selection and copy; a general font report remains open | P1 / wrong matches and substitutions |
| Images | Extract/insert/replace/rotate/resize/optimize; distinguish shared XObjects from placements; alpha/mask support | Partial: insertion, replacement, extraction as PNG and conversion to PDF; optimization and complex placements remain open | P1 / shared-resource mutation |
| Shapes/freehand/stamps | Native persisted geometry, style and appearances; selection/properties/history, keyboard access | Partial: persisted vector overlays, freehand/multi-stroke drawings and draft placement controls; existing-object editing/stamps remain open | P1 / appearance loss |
| Text markup/comments | Highlight/underline/strikeout geometry; PDF comments distinct from local notes; explicitly embed when advertised | Partial: notes, highlight, underline and strikeout as ordinary PDF annotations; stamps, arrows and free text comments remain open | P1 / misleading persistence |
| File/sound annotations | Preserve attachment bytes/types/appearance; safe inspection without executing embedded payloads | Partial: bounded file/security inventory, attachment display and guarded removal; sound/payload inspection remains open | P2 / embedded payload exposure |
| Bookmarks/TOC/links | Nested outlines and destinations, URI/internal links, update/delete and remapping after organization | Partial: bookmark panel, editing and CLI, clickable links, remapping when pages move; creating links remains open | P1 / navigation corruption |
| Object/property inspection | Safe bounded resource/object inspection with stable identifiers; unsupported transforms explicit | Partial: bounded document/security/text/image reports and source-bound identities; general object inspector remains open | P2 / unsafe arbitrary edits |
| AcroForms | All supported field types/values/options/appearances; flatten to separate copy; detect XFA/JS; never execute actions | Partial: text, comb, buttons, lists and free entry filled in on the page, fields drawn when they have no picture, flattening; scripts, XFA, password and file fields remain open | P1 / field loss |
| Drawn/image/typed signatures | Local signature asset storage and placement; clear visual-signature label | Partial: native drawn, typed and image artwork with durable history and explicit visual labels; drawn signatures can be kept locally, typed and image ones cannot | P1 / false identity claims |
| Certificate signing/verification | PKCS#12 credentials ephemeral, byte-range correctness, offline certificate trust, existing-signature invalidation warnings | Pending | P0 / invalid trust claims |
| Password/encryption/permissions | Supported algorithms explicitly enumerated, wrong-password safe errors, permissions inspection, no plaintext temp leaks | Partial: opening RC4 and AES files, AES-256 protection with limits, unprotected copy; public-key handlers remain open | P0 / confidentiality |
| Metadata cleanup | Info dictionary/XMP cleanup; inventory and result verification; distinguish edit from sanitization | Partial: targeted Info/XMP link removal and unreachable-object cleanup through a full-rewrite copy; unrelated custom/stream-internal data can remain | P0 / residual metadata |
| Sanitization profiles | Preview and explicit loss warnings; attachments/actions/widgets/layers/navigation according to profile; new-file rewrite | Partial: guarded metadata/file/action removal in core, isolated CLI/worker and separate journaled native tab; typed partial-scope report and pinned qpdf/Poppler proof; broader profiles/hidden content/manual UI review remain open | P0 / recoverable secrets |
| Permanent text/image redaction | Target review tied to document state; remove content/resources/revisions; independently verify extraction/raw streams/images/metadata/attachments | Partial: areas, words, email addresses and long numbers on any page, which becomes a picture with a searchable layer, plus the exact text and whole-image profiles; words inside scans are not found by the search | P0 / false irreversible deletion |
| Redaction proof/report | Fail/incomplete when evidence engine missing; preserve content-free checks/report semantics; no success from one extractor | Partial: closed surviving-object grammar, decoded glyph/value checks and exact canonical saved-byte verification; unsupported carriers refuse and report excludes targets; broader proofs remain open | P0 / false assurance |
| Accessibility inspection | Structural/render inventory, actionable warnings and preservation checks; no unsupported PDF/UA claims | Pending | P1 / lost accessibility |
| Change review/safe edit | Text/object/annotation deltas, masked visual diffs, preservation warnings, audit hash and promotion gate | Partial: source-bound edits, scoped layout reports, dry-run and verified copies; complete delta/visual review remains open | P0 / unreviewed destructive edit |
| Local OCR/searchable PDF | Explicit local engine/languages; searchable aligned layer; confidence/correction/removal; cancellation and bounded work | Partial: scanned pages read page by page with the installed Tesseract, invisible aligned text; correction, confidence and a bundled engine remain open | P1 / wrong recognition and job leaks |
| OCR/text search across documents | Match geometry, navigation, correction/search export, privacy-preserving multi-document search | Pending | P2 / inaccurate results |
| PDF ↔ images, text export | Dimensions/alpha/DPI/format validation, decoded text quality and deterministic output naming | Partial: PNG and JPEG export of any pages, picture extraction, plain text, PNG and JPEG to PDF; more formats remain open | P1 / misleading fidelity |
| Markdown/HTML/SVG/EPUB | Explicit extraction/layout tiers, escaping, safe local assets, metadata/language correctness | Partial: Markdown export; HTML, SVG and EPUB remain open | P2 / structure/layout loss |
| DOCX/PPTX/XLSX export | Per-format best-effort capability tiers, meaningful tables, partial conversion reports; never call arbitrary export high fidelity | Pending | P2 / fabricated conversion success |
| Office/Markdown/text/CSV/JSON → PDF | Native where feasible; explicit optional LibreOffice integration with isolated profile/timeouts/output checks | Pending | P2 / hidden runtime dependency |
| PDF/A | Correct profile generation plus independent validator; ordinary-PDF fallback cannot report PDF/A success | Pending | P0 / nonconforming archival output |
| Batch processing | Per-file outcomes, no output collisions, cancellation, bounded concurrency, dry run for destructive work | Pending | P1 / partial overwrite |
| Native standalone CLI | Rust independent executable, argument compatibility or versioned change; human/JSON output, exit codes, examples/completions; new merge/split/OCR/batch commands | Partial: isolated commands for every operation of the app, JSON, exit codes, dry run and completions; batches over several files remain open | P1 / automation breaks |
| Capability reporting/evidence APIs | Truthful installed capability detection, stable or explicitly versioned schema, no sensitive text in reports | Partial: implemented/unmigrated reports and source/artifact evidence; full versioned schema/installed-feature parity remain open | P0 / false capability claims |
| Offline assets/network behavior | Default runtime requires no server/cloud/account/telemetry; embedded assets; external actions opt-in | Partial: local document runtime and embedded assets; build/npm downloads are separate, broader audited network behavior remains open | P0 / privacy regression |
| Native UI usability | Native tabs, selection/property controls, workflow feedback, accessibility, responsive interaction; no dead controls | Partial: redesigned light and dark interface, tools beside the page, command search and keyboard use; a complete screen reader review remains open | P1 / lost usability |
| Trust Lab/corpus | Rust engine joins independent comparison; broaden adversarial/Unicode/encryption/font corpus; retain historical results | Partial: native/reference fixtures and preserved historical results; broader real/adversarial corpus remains open | P0 / untested engine assumptions |
| Performance | Reproducible startup/render/memory/open/save/merge/search/OCR benchmarks; publish measured legacy/Rust baselines | Partial: reproducible native baseline/large synthetic cases; rendering/RSS/scroll/OCR and comparative legacy baselines remain open | P1 / invented speedups |
| Desktop distribution | Standalone native default; macOS ARM/Intel, Windows/Linux x64, ARM where practical; checksums/provenance; truthful signing | Partial: Linux, Windows and macOS packages built in CI, with an opening test for each; signing and a first macOS result remain open | P1 / unverified installers |
| Rust library/WASM boundary | Documented Rust core API; no UI/process dependencies in core; browser target tested separately, not assumed desktop parity | Partial: reusable documented core/render/convert/worker APIs; publication/WASM/full operation parity remain open | P2 / accidental platform coupling |
| Docs/site/release continuity | Preserve identity/history/versioning; accurate feature status, actual native screenshots/downloads/benchmarks | Partial: recovery history, source guides and earlier real native captures; newest hosted/release/capture continuity remains open | P1 / misleading public claims |

## Required status transition evidence

For each row, record implementation path/public methods, Rust tests and their actual result, independent output verification where applicable, CLI command and GUI workflow integration, known fidelity/support limits, and removal eligibility. A passing parser/unit test alone does not establish rendering, UI, privacy or cross-platform parity. The source cleanup is already owner-authorized and backed up; it does not close any of these acceptance gates.

This matrix covers feature families, not every function/argument combination. The complete parity campaign must derive command/route cases and export behaviors from source and existing tests. It intentionally records pending evidence rather than inventing completion or performance numbers.
