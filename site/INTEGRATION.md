# Website

A static site of two pages, `index.html` and `docs.html`, for
https://othmaneblial.github.io/pdf-editor-offline/. It needs no build step and no service,
and loads nothing from other servers. All links to its own files are relative, so it also
works in a subfolder.

- The pictures are copies of `docs/assets/screenshots/native/2026-12-23-*.png`, real windows of
  the program with sample documents. Replace both when the interface changes.
- `assets/logo.svg` is a copy of the app icon, `packaging/icons/icon.svg`.
- The fonts need `assets/fonts/OFL.txt`; their origin is in `assets/fonts/PROVENANCE.md`.
- Update the version in `docs.html` and in the JSON-LD block of `index.html` with a release.
- `copy.js` adds the copy buttons. Without JavaScript the commands stay readable.
