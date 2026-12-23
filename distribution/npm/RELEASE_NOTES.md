The command line program can now do most of what the new desktop app does to a file.
Everything happens on your computer, and every command writes a new file.

**New commands**

- `list-text`, `edit-text`, `replace-text`: change the text that is already in a PDF. Lines
  wrap and align as before, in the font of the document.
- `redact-areas`: cover words, email addresses, long numbers or areas. The page becomes a
  picture, nothing stays under the boxes, and the finished copy is checked.
- `ocr`: make scans searchable with a Tesseract that is installed on your computer.
- `protect`, `unprotect`: copies with a password (AES-256), or without one if you know it.
- `export-pages`, `extract-images`, `export-text`: pages as PNG or JPEG, pictures inside the
  file, text as Markdown or plain text.
- `insert-pages`, `flatten`, `watermark`, `mark-text`, `list-bookmarks`, `set-bookmarks`.
- `compress --image-quality 75 --image-dpi 150`: smaller photos and scans.

**Better than before**

- Merge, split, extract, delete and reorder work with real documents: bookmarks, links, form
  fields and layers follow their pages. Many of these files were refused before.
- Damaged PDFs open when they can be repaired in memory. The original stays unchanged.
- Most real forms can be filled in.

**Thank you**

Most of this version is the work of [ChaimaaAouloul](https://github.com/ChaimaaAouloul), in
[pull request 56](https://github.com/OthmaneBlial/pdf-editor-offline/pull/56).

**Good to know**

- This is a preview. Look at the copies before you rely on them, and read the
  [known limits](https://github.com/OthmaneBlial/pdf-editor-offline/blob/main/docs/KNOWN_LIMITATIONS.md).
- Text that runs right to left or vertically cannot be edited. Drawn signatures do not prove
  who signed.
- The five programs carry no developer signature. Each was run on its own system before
  release, and the Linux ones are static. The npm installer checks size and SHA-256 before use.
- These files are the command line program. The desktop app is
  [built from source](https://github.com/OthmaneBlial/pdf-editor-offline#build-and-run).
