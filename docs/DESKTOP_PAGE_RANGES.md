# Arrange, extract, duplicate and delete pages

## Arrange pages

**Arrange** in the toolbar (or Pages → Arrange pages) shows all pages side by side.

- Click a page, Shift+click for a range, Ctrl/Cmd+click to add or remove one,
  Ctrl/Cmd+A for all. Arrow keys work too.
- Drag the selected pages to a new place, or press Alt with an arrow key.
- Rotate, duplicate, extract or delete the selected pages (Delete key).
- **Insert PDF…** adds all pages of another file after the selection.
- Double-click a page, or press Enter, to read it. Escape or **Done** leaves.

Every change can be undone, and the original file stays unchanged until you save a copy.

![All pages side by side, three of them being moved](assets/screenshots/native/2026-12-23-arrange-pages.png)

## Page ranges

The Pages menu and the command search also take page numbers. Enter one-based page numbers or ascending ranges separated by
commas, such as `1-3, 5`. Empty selections, overlapping ranges, duplicates,
reversed ranges and out-of-document numbers are refused.

## Extract

Extract opens a new unsaved tab in the entered order: `3, 1` produces page 3,
then page 1. Source bytes, revision, history and pending save evidence stay
unchanged. Save As writes the new document to a fresh path. Nothing is exported
until you choose a destination. Sixteen tabs and the existing 512 MiB combined
snapshot budget apply; failure leaves the source open and unchanged.

## Duplicate

Duplicate inserts one copy immediately after each selected original, in original
document order. Selecting `3, 1` in a three-page document produces
`1, copy of 1, 2, 3, copy of 3`. The selected original stays selected as its index
changes. Unlike deletion, this operation does not need a deletion confirmation.
The copied page dictionaries have distinct identities; content and resource
objects remain shared. Current page-dictionary edits such as rotation and crop
can change a copy independently. Future content-stream editing must account for
shared objects before modifying them.

A copy has its own annotations. Form fields become plain pictures in the copy, because
two fields of one name would share their value. Undo and redo work as usual.

## Delete

The dialog shows how many pages will remain. Review page deletion, then confirm
to apply it. Deleting every page is refused. Surviving pages keep their original
order. The selected page follows its surviving content, or moves to the next
survivor and then the last page when necessary. Undo/redo restores document bytes
through the existing bounded history; it does not preserve exact page-position
history. Every successful change is journaled before acknowledgement.

All three dialogs capture the source revision. A subsequent edit makes the selection
stale rather than silently interpreting its numbers against a different PDF.
Rejected operations retain the dialog input and current document/history.

## Preservation and privacy limits

Signed and encrypted documents are refused. Everything else keeps working for the
pages that stay: bookmarks, links, named places, form fields, layers, page labels and
tags. What leads to a removed page is removed with it. A bookmark whose own page is gone
stays as a heading while bookmarks below it remain.

When pages come from another PDF (insert or merge), their links, bookmarks, form fields
and layers come along. Fields are renamed when their name is taken. Attachments, tags,
scripts and XFA forms of that other file are left out.

Objects that nothing uses any more are left out of the result. Shared resources can
still hold data of removed pages, so extraction and deletion cannot replace redaction.

The GUI limits the range field to 4,096 characters and 8 KiB. CLI and desktop
share the core parser, which also bounds page count, input size and expansion
work. Tests cover real child-process replies, caller-order text and geometry,
durable history/copies, stale selections, failed journal/child preservation,
capacity and confirmation. The overview is also tested with simulated mouse and
keyboard against the real worker process.
