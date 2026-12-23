# PDF Editor Offline

**A free PDF editor for your computer. It works without an account and never sends your files anywhere.**

[English](README.md) · [Français](docs/languages/fr.md) · [العربية](docs/languages/ar.md) · [Español](docs/languages/es.md) · [Português](docs/languages/pt-BR.md) · [Deutsch](docs/languages/de.md) · [简体中文](docs/languages/zh-CN.md) · [日本語](docs/languages/ja.md) · [한국어](docs/languages/ko.md)

[![Native Rust CI](https://github.com/OthmaneBlial/pdf-editor-offline/actions/workflows/rust.yml/badge.svg)](https://github.com/OthmaneBlial/pdf-editor-offline/actions/workflows/rust.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-forestgreen)](LICENSE)
[![npm version](https://img.shields.io/npm/v/pdf-editor-offline)](https://www.npmjs.com/package/pdf-editor-offline)

https://github.com/user-attachments/assets/678f5f38-cb27-4c5f-b84e-25df1ebfa686

One minute, with sound: the real app edits, redacts, signs and searches PDF files with the
Wi-Fi off. [Watch it with captions on the website](https://othmaneblial.github.io/pdf-editor-offline/#film).

![Clicking a paragraph in a PDF and typing a new sentence. The lines wrap and stay justified](docs/assets/edit-text-2026-12-23.gif)

Click a paragraph and type. The lines wrap and align as they did before, in the font of the
document. The original file stays as it is: you always save a new copy.

[Install](#install) · [What it does](#what-it-does) · [Command line](#try-the-native-cli) · [Limits](#limits) · [Build](#build-and-run)

## What it does

| | |
| --- | --- |
| **Edit text** | Change, restyle, move or delete paragraphs, titles and table cells. Replace a word in the whole document. |
| **Add** | Text, drawings, pictures, signatures you draw or type, page numbers, headers and footers, watermarks. |
| **Comment** | Highlight, underline or strike out words, place notes, and see every comment in one list. |
| **Arrange pages** | Drag, rotate, duplicate, delete, extract, crop, insert pages of another PDF, merge and split. Bookmarks, links and form fields follow their pages. |
| **Fill in forms** | Click a field on the page and type: text, check boxes and lists. Flatten the finished form. |
| **Redact** | Cover names, email addresses or areas for good. Nothing stays under the boxes, and the finished copy is checked. |
| **Protect** | Save a copy with a password (AES-256), or one without if you know the password. Remove hidden data. |
| **Read scans** | Make scanned pages searchable with [Tesseract](https://github.com/tesseract-ocr/tesseract) on your own computer. |
| **Export** | Pages as PNG or JPEG, pictures inside the file, text as Markdown or plain text. Make a PDF from pictures. Make a file smaller and compare its size before and after. |
| **Find your way** | Search, bookmarks, links, continuous pages, tabs, command search with <kbd>Ctrl</kbd>+<kbd>K</kbd>, light and dark theme. |

Every change can be undone. Damaged files are repaired in memory when possible, and unsaved
work can be recovered after a crash.

<table>
<tr>
<td width="50%"><img src="docs/assets/screenshots/native/2026-12-23-redact.png" alt="Redacting two names in a letter"><br>Cover every place where a name is written</td>
<td width="50%"><img src="docs/assets/screenshots/native/2026-12-23-arrange-pages.png" alt="All pages of a document in an overview"><br>Arrange pages in an overview</td>
</tr>
<tr>
<td><img src="docs/assets/screenshots/native/2026-12-23-read-scans.png" alt="A scanned letter after its text was read"><br>Search and copy the text of a scan</td>
<td><img src="docs/assets/screenshots/native/2026-12-23-dark.png" alt="The dark theme"><br>The dark theme</td>
</tr>
</table>

These are pictures of the real program on Linux with the [sample documents](examples/sample_pdfs)
of this repository.

## Install

**Desktop.** The desktop program is not published as a download yet. You can
[build it](#build-and-run) with one command, or [make a package](packaging/README.md) for your
system: `.deb` or AppImage for Linux, `.msi` or `.zip` for Windows, `.dmg` for macOS.

**Command line.** For macOS, Windows and Linux:

```sh
npm install --global pdf-editor-offline
```

The installer needs Node.js 22 or later. You can also
[download the program itself](https://github.com/OthmaneBlial/pdf-editor-offline/releases)
and run it without Node.js. The [changelog](CHANGELOG.md) lists what is new.

## Try the native CLI

Everything the desktop does to a file can be scripted:

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

Commands write a new file and never replace an existing one. Add `--dry-run` to check without
writing and `--json` for output that programs can read. [All commands](apps/cli/README.md)

## Limits

This is a preview. Save copies and look at them before you rely on them.

- Text that runs right to left or vertically cannot be edited. Text in scans cannot be edited
  either, only read.
- When a paragraph grows, the text below it does not move down.
- Signatures are drawings. They are not certificates and do not prove who signed.
- Signed documents open for reading only.
- Redacted pages become pictures, so their text can be searched but not edited.
- The program is in English. The packages carry no developer signature, so Windows and macOS
  warn before the first start.

[All known limits](docs/KNOWN_LIMITATIONS.md)

## Build and run

You need Rust 1.95 or later. On Linux, install the
[system libraries](.github/workflows/rust.yml) named in the build workflow first.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` builds the command line program.

## Privacy and safety

- Documents are opened, changed and saved on your computer. The program has no upload, no
  account and no usage statistics. [Privacy](docs/PRIVACY.md)
- Each step on a document runs in a separate process with time and memory limits, so a
  damaged or hostile file cannot take the program down with it. [Threat model](docs/THREAT_MODEL.md)
- Recovery copies of open documents stay in a private folder on your disk until you delete
  them. [Recovery](docs/DESKTOP_RECOVERY.md)

## How it is tested

The test suite covers the engine, the command line, the worker process and the desktop,
which is operated by simulated clicks and keys. Saved files are also checked with
[qpdf](https://qpdf.sourceforge.io) and [Poppler](https://poppler.freedesktop.org), two
independent PDF programs. [Status and evidence](docs/RUST_STATUS.md)

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## Help

Found a file that does not work? [Open an issue](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose)
with a small made-up document, never a private one. Corrections to translations and small
changes are welcome too: see [contributing](.github/CONTRIBUTING.md) and the
[roadmap](ROADMAP.md). For security problems, see [security](.github/SECURITY.md).

| Folder | Content |
| --- | --- |
| `apps/` | The desktop and command line programs |
| `crates/` | PDF engine, fonts, drawing, conversion and the worker process |
| `docs/` | Guides, translations and test evidence |
| `packaging/`, `distribution/` | Desktop packages and the npm installer |
| `examples/`, `tests/`, `tools/` | Sample documents, test files and development tools |
| `site/` | The website |
| `vendor/` | Changed copies of two libraries, with their licenses |

The on-page editing, forms, redaction, scans, interface and packages of version
4.0.0-preview.5 are the work of [ChaimaaAouloul](https://github.com/ChaimaaAouloul), in
[pull request 56](https://github.com/OthmaneBlial/pdf-editor-offline/pull/56).

[MIT license](LICENSE). Bundled fonts and libraries keep their own notices. Film music:
"Loopster" by Kevin MacLeod (incompetech.com), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
