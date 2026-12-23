# Sample PDFs

Synthetic public fixtures for demos and smoke tests:

- `demo-basic.pdf`: text, geometry, and save-copy checks.
- `demo-redaction.pdf`: a visible `SECRET_TOKEN` for redaction checks.
- `demo-privacy.pdf`: metadata, an embedded file, a link, and an annotation for inspection and cleanup tests.
- `letter.pdf`, `invoice.pdf`, `report.pdf`: everyday documents for text editing: justified paragraphs, a table with a colored header, and four pages with bookmarks. All names, addresses and amounts are invented.

The last three are exported by LibreOffice Writer 24.2 from the reviewable text files in `source/`:
`soffice --headless --convert-to pdf --outdir <new folder> source/letter.fodt`

Preserve fixture bytes when testing; write outputs to a new path.
