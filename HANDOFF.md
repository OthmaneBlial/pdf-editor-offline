# Handoff notes for the next agent (Antigravity or another session)

This branch is a long-running "full polish" task. Read this file, then `PLAN.md`,
then continue from the first unticked item in `PLAN.md`.

## The task (from the user)

Polish the native Rust PDF editor/CLI into a reliable, impressive open-source project:
stability → tests → verified saves → CLI UX → features → desktop → performance → CI → docs.
Work autonomously, make sensible decisions, and record them in `PLAN.md` → "Decisions log".
Put anything too risky or large under `PLAN.md` → "Future work" instead of half-doing it.

## Setup

```bash
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
git fetch origin improve/full-polish
git checkout improve/full-polish
rustup toolchain install 1.95 --profile minimal -c clippy,rustfmt   # MSRV is 1.95
```

Linux desktop build needs: `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libgl1-mesa-dev`.

## Rules (from the user — follow exactly)

- Work only on `improve/full-polish`. Never commit to `main`. Never force-push.
- One logical change per commit, conventional messages (`feat:`, `fix:`, `test:`, `docs:`, `refactor:`, `perf:`, `ci:`).
- Before **every** commit, run all three and only commit if they all pass:
  ```bash
  cargo +1.95 fmt --all
  cargo +1.95 clippy --workspace --all-targets -- -D warnings
  cargo +1.95 test --workspace
  ```
- Push after every few commits. With `gh` logged in as OthmaneBlial, push over HTTPS without changing global git config:
  ```bash
  git -c credential.helper= -c credential.helper='!gh auth git-credential' push https://github.com/OthmaneBlial/pdf-editor-offline.git improve/full-polish
  ```
- Keep `PLAN.md` updated (tick items, add ideas).
- No new runtime network dependencies, no telemetry, keep the binary lean, app stays 100% offline.
- Don't delete existing features unless clearly broken (explain in the commit).

## Where things stand

See the top of `PLAN.md` ("Findings" and "Baseline") and the "Decisions log".
Git author on this machine: `Othmane BLIAL`. Commits end with a co-author trailer
for the agent that wrote them.

## Finish (when PLAN.md is done)

1. fmt, clippy and tests all green; push the branch.
2. Open a PR from `improve/full-polish` to `main` of `OthmaneBlial/pdf-editor-offline` with:
   summary, improvements by category, test results, future work. Include this message:
   > @OthmaneBlial Hi Othmane, the project is finished! I've done a full polish of pdf-editor-offline: stability fixes, a full test suite, new CLI features, CI and new docs. Everything is in this PR and ready for your review.
3. Print a final summary: what changed, number of commits (`git rev-list --count main..improve/full-polish`), remaining future work.

## Open items for the user (not for the agent to decide)

- The user asked to "send Othmane an email in Gmail" but gave no address or content.
  Do not send anything until the user provides both.
