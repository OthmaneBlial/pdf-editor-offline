# Fill in PDF forms

The desktop app and the CLI fill in the fields of a PDF form (AcroForm) and save a new copy.

## In the app

Choose **Fill in the form…** in the Edit menu or with Ctrl+K. Every field is framed on the
page. Click one and type; Tab goes to the next field and Shift+Tab to the one before. A click
on a check box or a radio button changes it. The panel on the right lists all fields and
holds the choices of lists. **Fill in form** applies all answers at once, as one step that
Undo takes back. **Save as…** then writes the new file.

## In the CLI

```sh
cargo build --locked -p pdf-editor-offline-cli
./target/debug/pdf-editor-offline list-forms tests/fixtures/pdfs/forms.pdf --json
./target/debug/pdf-editor-offline fill-text tests/fixtures/pdfs/forms.pdf --field full_name --value 'Ada é' --font-file apps/desktop/assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf -o filled.pdf --json
./target/debug/pdf-editor-offline fill-button filled.pdf --field approved --off -o unchecked.pdf --json
./target/debug/pdf-editor-offline list-choices unchecked.pdf --json
./target/debug/pdf-editor-offline fill-choice unchecked.pdf --field priority --index 2 --font-file apps/desktop/assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf -o chosen.pdf --json
```

- `fill-button` takes `--off`, or `--widget OBJECT GENERATION` with an `object_id` that
  `list-forms` shows. This also tells radio buttons with the same name apart.
- `fill-choice` counts the options from zero. Repeat `--index` for a list with several
  answers. `--clear` empties the field and `--top-index` sets the first visible line.
- `--dry-run` checks everything and writes nothing. Existing files are never overwritten.

## What works

| Field | Notes |
| --- | --- |
| Text, one line | Written smaller when it is too long, down to 4 points |
| Text, several lines | Wraps between words; Enter starts a new line |
| One box per letter (comb) | Each letter is centered in its box |
| Check box, radio button | A mark is drawn when the form brings none |
| Drop-down list, list | One or several answers |
| Drop-down list with free entry | Choose an answer, or type one |

A field that only needs new text keeps its artwork. When its picture is missing, or cannot be
taken apart safely, the field is drawn again: background, border, one line per box, and
the text in the size, color and alignment that the form asks for. Turned fields stay turned.

The font has to contain every letter of the answer. It is embedded in the file, so the answer
looks the same everywhere. Answers in Arabic or Hebrew are shaped and ordered.

## What does not work

- Signed and encrypted documents are read only. So are password fields, file fields, fields
  marked read only, and fields that share one name.
- Scripts never run. Totals are not calculated, and dates or numbers are not checked.
- XFA is not supported. A form that has both kinds is filled in as an AcroForm, and its XFA
  copy, which would now be out of date, is removed. A form with only XFA has no fields here.
- The formatting inside a rich text field is lost when it gets a new answer.
- Required fields and radio buttons that must keep an answer cannot be cleared.

Filling in is ordinary editing: earlier answers can remain in older copies and in recovery
files. It is not secure deletion.

## How it is checked

One request with several fields succeeds or fails as a whole, and the result is opened again
before it replaces the document. Limits: 10,000 fields, 100,000 widgets, 64 KiB per answer,
1,024 lines, and 100,000 drawing steps per field.

Tests fill in forms with and without pictures, in all four directions, and look at the drawn
pixels: the answer has to stay inside its field, and each letter inside its box. A test in
the app clicks on the page, types, uses Tab, applies and reads the form again. More tests
compare the result with qpdf 12.4.2 and Poppler 26.10:

```sh
PDF_FORM_QPDF=/absolute/path/to/qpdf PDF_FORM_POPPLER_BIN=/absolute/path/to/poppler/bin cargo test -p pdf-core --test forms --locked -- --ignored
PDF_QPDF_BIN=/absolute/path/to/qpdf PDF_REFERENCE_BIN_DIR=/absolute/path/to/poppler/bin cargo test -p pdf-editor-offline-cli --test forms --locked -- --ignored
PDF_QPDF_BIN=/absolute/path/to/qpdf PDF_REFERENCE_BIN_DIR=/absolute/path/to/poppler/bin cargo test -p pdf-core --test choice_forms --locked -- --ignored
PDF_QPDF_BIN=/absolute/path/to/qpdf PDF_REFERENCE_BIN_DIR=/absolute/path/to/poppler/bin cargo test -p pdf-editor-offline-cli --test choice_forms --locked -- --ignored
PDF_QPDF_BIN=/absolute/path/to/qpdf PDF_REFERENCE_BIN_DIR=/absolute/path/to/poppler/bin cargo test -p pdf-core --test text_forms --locked -- --ignored
PDF_FORM_QPDF=/absolute/path/to/qpdf PDF_FORM_POPPLER_BIN=/absolute/path/to/poppler/bin cargo test -p pdf-core --test cff_forms --locked -- --ignored
PDF_QPDF_BIN=/absolute/path/to/qpdf PDF_REFERENCE_BIN_DIR=/absolute/path/to/poppler/bin cargo test -p pdf-core --test multiline_forms --locked -- --ignored
```
