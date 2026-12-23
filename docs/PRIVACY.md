# Privacy contract

Current native document operations run on the user's device. The desktop and CLI implement no upload service, account system, remote processing, document telemetry, or automatic download of fonts. Licensed fonts are bundled.

The desktop records opened PDFs, committed edits, undo/redo snapshots, original paths and save destinations in a private local recovery journal. Unapplied property drafts and workspace presentation state are not recorded. Save As creates a temporary file beside the chosen destination and publishes a verified new copy. An interrupted save can leave a temporary file or an unresolved acknowledgement. Closing a tab does not promise erasure from journal backups, swap, filesystem history, backups, or storage hardware.

File → Recovery lists retained sessions without automatically opening their documents. Restore validates snapshots through bounded children and preserves existing tabs. Explicit session discard deletes only recognized private journal files; originals and exported destinations are untouched. Active sessions, unexpected files and unsafe filesystem entries prevent deletion. Default quitting retains open documents for recovery. There is no automatic seven-day deletion; old sessions remain until explicitly discarded. See [recovery controls and limits](DESKTOP_RECOVERY.md).

The desktop remembers its look and the names of recent files. A drawn signature is kept only when "Keep it for other documents" is checked. It is then stored without encryption in `signatures.json` beside the preferences, in a file that only your user account can read on Linux and macOS, until you choose "Remove from the list".

Project pages, dependency downloads, release downloads, and the optional npm installer use the network. These are distribution resources, separate from PDF processing. The npm wrapper downloads a native CLI binary; it does not process documents.

Reading the text in scans starts the Tesseract program installed on the same computer. The desktop passes page pictures to it directly, without files. The CLI keeps one page picture at a time in a private temporary folder and deletes it.

Future converters, certificate handling, and collaboration must publish their local data lifecycle and prerequisites before they become supported workflows. No cloud fallback is permitted silently.

The source behavior is inspectable, but comprehensive automated no-egress verification for every platform remains a release gate. See the [threat model](THREAT_MODEL.md) and [known limitations](KNOWN_LIMITATIONS.md).
