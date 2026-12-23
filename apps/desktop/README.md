# Desktop app

The desktop program of PDF Editor Offline, written in Rust with
[egui](https://github.com/emilk/egui).

```sh
cargo run --release --locked -p pdf-editor-offline-native
```

Pass files to open them: `pdf-editor-offline-native report.pdf letter.pdf`. On Linux, install
the libraries named in the [build workflow](../../.github/workflows/rust.yml) first. To make a
package for Linux, Windows or macOS, see [packaging](../../packaging/README.md).

![A paragraph being edited, with its tools beside the page](../../docs/assets/screenshots/native/2026-12-23-edit-text.png)

## Find your way

- The menus and the bar below them hold the tools. An open tool stays in a panel on the right,
  so the page remains visible.
- **Ctrl+K** finds any command by name. **F1** lists all keyboard shortcuts. On macOS, use
  Command instead of Ctrl.
- The buttons on the left edge show the pages, bookmarks, comments, search and text.
- The moon at the top right switches between the light and the dark theme.

| Keys | Action |
| --- | --- |
| Ctrl+O, Ctrl+S, Ctrl+W | Open, save as a new PDF, close |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+F | Search |
| Ctrl+1, Ctrl+2, Ctrl+0 | Fit width, fit page, actual size |
| Ctrl+R | Rotate the page |

## Your files

- **The original never changes.** Save as… writes a new file, checks it by opening it again,
  and never replaces an existing one.
- Every change is one step that can be undone, also after a restart. After a crash, the program
  offers the documents that were open. [Recovery](../../docs/DESKTOP_RECOVERY.md)
- Up to 16 documents can be open, each up to 128 MiB.
- Redacting, cleaning and removing a password open the result as a new, unsaved document. The
  first one stays open and unchanged.

## How it works

The window never reads a PDF itself. Each step runs in a new process of the same program, with
limits on time, memory and output. When a file is damaged or hostile, that process ends and the
window shows an error. [Architecture](../../docs/ARCHITECTURE.md) ·
[Threat model](../../docs/THREAT_MODEL.md)

## Tests

```sh
cargo build --locked -p pdf-worker
cargo test --locked -p pdf-editor-offline-native
```

They operate the real interface without a window: clicks, keys and drags, with real worker
processes behind them. Tests marked as ignored compare saved files with pinned versions of
Poppler and qpdf; the [workflow](../../.github/workflows/rust.yml) shows how to run them.
`packaging/linux/smoke.sh` opens the finished program in a virtual screen.

Not checked: screen readers, and the finished program on macOS.
[Known limits](../../docs/KNOWN_LIMITATIONS.md)
