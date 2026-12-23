# PDF Editor Offline, the command line program

Edit, redact, merge, fill in, read and shrink PDF files on your own computer.
[Watch the film of the app](https://othmaneblial.github.io/pdf-editor-offline/#film)

```sh
npm install --global pdf-editor-offline
pdf-editor-offline --help
```

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline compress photos.pdf --image-quality 75 --image-dpi 150 -o small.pdf
```

Version 4.0.0-preview.5 is a preview. Every command writes a new file and leaves the
original as it is: look at the copy before you rely on it. The package contains a small Node
installer and launcher; all document processing runs in the native executable, offline.
Node 22 or newer is required. See the [project documentation](https://github.com/OthmaneBlial/pdf-editor-offline)
for the supported native operations and current limits.

New in this version: change existing text, redact words and areas, read scans with an
installed Tesseract, add and remove passwords, export pages, pictures and text, shrink
photos, and merge real documents with their bookmarks, links and forms. Replaced and
deleted text can stay recoverable in a file; use `redact-areas` to remove it for good.
Certificate signing is not supported.
[Verified native CLI release](https://github.com/OthmaneBlial/pdf-editor-offline/releases/tag/v4.0.0-preview.5).

Supported binaries: macOS Apple Silicon/Intel, Windows x64, and static musl Linux
x64/arm64. Installation downloads an uncompressed executable from the pinned
official GitHub release. Its byte size and embedded SHA-256 must match before
atomic no-clobber publication. There are no archive parsers, package dependencies,
document-server calls, shell commands or download/checksum bypass flags.

Every launch rechecks the cached executable. A verified cached binary works
offline; missing binaries can be downloaded on first launch if npm install
scripts were disabled. Invalid cached files, symlinks, unsupported systems,
unapproved redirects, incomplete manifests and failed downloads produce errors.
No document contents are sent over the network. Arguments and standard streams
pass directly to the native CLI; exit codes are preserved. POSIX termination
signals are forwarded and re-raised; Windows follows Node's termination semantics.

The installer needs network access to GitHub release asset hosts for initial
download. Linux is the musl build; other architectures are explicitly unsupported.
This package is a CLI distribution, not the native desktop application.
