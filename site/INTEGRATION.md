# Website

A static site of two pages, `index.html` and `docs.html`, for
https://othmaneblial.github.io/pdf-editor-offline/. It needs no build step and no service,
and loads nothing from other servers. All links to its own files are relative, so it also
works in a subfolder.

- The film (`assets/film.mp4`, captions in `film.vtt`) and the clips (`assets/clips/`) show
  the real program, version 4.0.0-preview.5 on macOS. A recorder outside this repository gave
  the app clicks and keys, and stored its own pictures, with the network blocked by the
  system. Waiting is shortened, so the film shows what happens, not how fast.
- Music of the film: "Loopster", Kevin MacLeod (incompetech.com), CC BY 4.0. Voice:
  ElevenLabs. Photos in the sample document: Zoe Richardson, Annie Lang and Jonathan Kemper
  on Unsplash. Keep these credits in the footer.
- `assets/logo.svg` is a copy of the app icon, `packaging/icons/icon.svg`.
- The fonts need `assets/fonts/OFL.txt`; their origin is in `assets/fonts/PROVENANCE.md`.
- With a release, update the version in `docs.html` and in the JSON-LD block of `index.html`.
- `site.js` adds the copy buttons, plays clips that are in view, marks the chapter and shows
  the connection of the visitor. Without JavaScript everything stays readable.
