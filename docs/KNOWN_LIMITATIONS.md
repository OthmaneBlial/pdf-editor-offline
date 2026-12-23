# Known limitations

The source in this repository is a preview. The published command line program
`4.0.0-preview.4` is older and does less; the [changelog](../CHANGELOG.md) lists the
difference. Save copies and look at them before you rely on them.

## Text

- Right-to-left, vertical and scanned text cannot be edited.
- When a paragraph grows, the text below it does not move. Underlines and links do not
  follow the words either.
- Letters that neither the font of the document nor the bundled Liberation fonts have, such
  as Chinese characters and emoji, are refused when you edit existing text.
- Replaced and deleted text can stay recoverable in the saved file. Use redaction to remove
  it for good.
- Selection stays on one page. Text export finds titles, lists and tables by letter size,
  bullets and position, and can be wrong.
- Reading scans needs an installed [Tesseract](https://github.com/tesseract-ocr/tesseract)
  with its language data. It makes mistakes, more of them with poor scans, handwriting and
  formulas. The desktop packages do not contain Tesseract.

## Redaction

- [Redact](TEXT_REDACTION_RUST.md) turns every page with a box into a picture. Its other
  words can be searched, but not edited.
- Words inside scanned pictures are found only after the scan was read. Look at the finished
  copy yourself.
- Links to web addresses, document properties, attachments and scripts are removed from the
  whole redacted copy.
- The original file, other open documents and recovery copies stay as they are.
- "Redact simple text pages" and "Redact images" keep pages as text, but accept only simple
  documents and refuse the others.
- "Remove hidden data" removes properties, attachments, scripts and other listed parts. It
  does not look for private information on the pages.
- Cropping hides content and does not remove it.

## Forms and signing

- Password fields and file fields cannot be filled in. Fields that share one name are
  read only. An answer in a formatted (rich text) field loses its formatting.
- Scripts in forms do not run: totals are not calculated and formats are not checked. Forms
  that exist only as XFA are not supported. Filling in a form removes its XFA copy.
- Artwork inside a field is kept when only its text has to change. Otherwise the field is
  drawn again with its background, border and text.
- [Signatures](VISUAL_SIGNATURES_RUST.md) are drawings, text or pictures. They hold no
  certificate and prove nothing.
- Only drawn signatures can be kept for other documents, up to eight. They are stored without
  encryption in a file that only your user account can read.
- Signed documents open for reading only.

## Pages and files

- Rendering may leave out rare PDF features. Open exported copies in another program too.
- Merged and inserted pages bring links, bookmarks, form fields and layers, but not the
  attachments, tags, scripts or XFA forms of their file. Signed and encrypted files are
  refused.
- Protected documents open for reading. Make a copy without the password to edit them.
  Supported are RC4 with 40 and 128 bits and AES with 128 and 256 bits.
- Limits set with a password, for example on printing, are requests that other programs may
  ignore.
- Comments made with other programs can be read, but some of them not changed.
- Pictures must be PNG or JPEG.
- Reducing the file size works on gray and RGB photos and scans. CMYK, indexed, black and
  white, JPEG 2000 and fax pictures stay as they are. Each reduction loses some detail.

## Program

- The desktop is not published as a download yet. `packaging/package.py` makes packages, see
  [packaging](../packaging/README.md). They carry no developer signature, so Windows and
  macOS warn before the first start.
- On macOS "Open with" does not pass the file.
- The program is in English. Bundled fonts do not cover every script.
- [Recovery copies](DESKTOP_RECOVERY.md) are not encrypted and stay on the disk until you
  delete them. Overwritten or deleted copies are not securely erased.
- Worker processes have time and memory limits. They are no sandbox for files or the network.
- The new desktop was tried by hand on Linux only. On Windows the automatic tests pass. On
  macOS the program was only built and started; its tests have not run there yet.

[Status and evidence](RUST_STATUS.md) · [Migration matrix](MIGRATION_MATRIX.md)
