# Full-polish plan (`improve/full-polish`)

Goal: turn the 4.0.0-preview.4 native Rust workspace into a polished, reliable
open-source project. Ordered by impact. Tick items as they land (one logical
change per commit, conventional messages). See `HANDOFF.md` for how to resume.

## Findings from the initial read (2026-12-06)

- Workspace: ~146k lines of Rust across `crates/{pdf-core,pdf-render,pdf-convert,pdf-worker}`,
  `apps/{cli,desktop}`, `tools/native-evidence`, vendored `lopdf` + `hayro-interpret`.
- The project is already mature: LICENSE (MIT), CHANGELOG.md, `.github/CONTRIBUTING.md`,
  CI (`.github/workflows/rust.yml`, 5 platforms + quality job), release workflow
  (`native-cli-release.yml`), CodeQL, cargo-deny/audit, `--json`, `--dry-run`,
  `--password-stdin` and clap_complete are all already present.
- MSRV is **1.95** (`rust-version` in Cargo.toml). The machine default was 1.90, so
  use `cargo +1.95 …` (toolchain installed via rustup).
- `cargo fmt --check` is clean at baseline. Clippy/tests baseline: see the "Baseline" section below.
- Workspace lints already warn on `unwrap_used` / `expect_used`; most remaining
  `unwrap`/`expect` hits are in test modules (`*_tests.rs`, `tests/`). `apps/desktop/src/worker.rs`
  has the most non-test-looking hits (≈170): audit it first.
- Upstream issues: issues are disabled on the fork; check upstream issues with
  `gh issue list -R OthmaneBlial/pdf-editor-offline`.

## Baseline

- [x] `cargo +1.95 clippy --workspace --all-targets -- -D warnings`: clean at baseline (no warnings)
- [ ] Record `cargo +1.95 test --workspace` result here (pass/fail counts)

## 1. Stability

- [ ] Fix any clippy/compiler warnings from the baseline
- [ ] Audit `unwrap`/`expect`/indexing on user input in non-test code (start with
      `apps/desktop/src/worker.rs`, `apps/cli/src/main.rs`, `crates/pdf-core/src`)
- [x] Malformed PDF: truncated file, garbage bytes, empty file → clear CLI error with a `Hint:` line / JSON `error.hint`, exit code ≠ 0, no panic
- [x] Encrypted PDF without `--password-stdin` → clear message that suggests the flag (via error hints)

## 2. Tests

- [ ] Add tiny fixtures under `tests/fixtures/pdfs/` (malformed/empty/truncated) per `docs/FIXTURE_POLICY.md`
- [x] CLI integration tests for malformed/missing/existing-output error paths (exit code + `--json` error shape)
- [x] Page-range parser unit tests (edge cases: `8-`, `-3`, `1-3,5`, reversed, zero, out of range, whitespace)
- [ ] Check coverage of reorder/rotate/delete/extract/merge/split/save in `apps/cli/tests` and fill gaps

## 3. Verified saves

- [ ] Confirm every write path re-opens and validates the output (grep for save/write helpers in `pdf-core`)
- [ ] Confirm output == input is refused unless an explicit overwrite flag is given; add a test

## 4. CLI UX

- [ ] Review `--help` text for every subcommand; replace "migration preview" wording in `about`
- [x] Consistent error messages (single `Error:` prefix, `Hint:` line, `error.hint` in JSON)
- [x] `completions <shell>` subcommand: exists, tested and documented in apps/cli/README.md

## 5. Features (only where missing — check first, many already exist)

- [x] Page range syntax `1-3,5,8-` (and `-3`) accepted everywhere a page list is taken (shared `pdf_core::selection`)
- [x] Search: `--ignore-case`, `--regex`, `--pages`, `--context`; page numbers, matched text and snippets in results; human `page N: …` output
- [x] Metadata view/edit: already present (`metadata`, `set-metadata`, `remove-metadata`)
- [x] Compress: already present (`compress`, lossless stream compression)

## 6. Desktop (egui, `apps/desktop`)

- [ ] Keyboard shortcut list in docs; check existing shortcuts in `apps/desktop/src/ui.rs`
- [x] Stays 100% offline: no HTTP/TLS/socket crates or `std::net` use; `tokio` is present only without `net` (zbus D-Bus IPC for file dialogs)

## 7. Performance

- [ ] Generate a large synthetic PDF (e.g. 2000 pages) and time open/search/split; see `docs/RUST_BENCHMARKS.md`

## 8. CI

- [ ] Existing `rust.yml` triggers only on `push` to main / PRs with path filters: confirm it covers fmt/clippy/test on Linux/macOS/Windows
- [ ] Existing `native-cli-release.yml` builds binaries: confirm, don't duplicate

## 9. Docs

- [ ] README: tighten (currently very long, date-stamped "Made this week" sections); add a concise features/install/usage/architecture structure
- [ ] Root `CONTRIBUTING.md` (exists at `.github/CONTRIBUTING.md`: link or move)
- [ ] CHANGELOG entry for this branch

## Finish

- [ ] fmt/clippy/tests green, push, open PR to `OthmaneBlial/pdf-editor-offline` (see HANDOFF.md)

## Future work

- (add items here that are too risky or large to finish)

## Decisions log

- 2026-12-06: Search uses the `regex` crate (rust-lang maintained, pure Rust, offline) with
  `default-features = false` + `std,perf,unicode` for Unicode case folding; compiled size is
  capped at 1 MiB and queries at 4 KiB to bound memory on hostile input.
- 2026-12-06: Bad regex patterns map to `Error::Refused` (exit 4) because `pdf_core::Error`
  carries only `&'static str` messages and `Invalid` reads as "invalid document".

- 2026-12-06: `gh` on this machine is logged in as `OthmaneBlial` (upstream owner), which
  cannot push to `ChaimaaAouloul/pdf-editor-offline` and cannot fork its own repo. Per the
  user's instruction ("push in your own fork"), the branch is pushed to
  `OthmaneBlial/pdf-editor-offline` as `improve/full-polish` (never `main`, never force-push).
- 2026-12-06: Use Rust 1.95 via `cargo +1.95` rather than changing the machine's default toolchain.
