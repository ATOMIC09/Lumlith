# Handoff

Read this first in a new session. The rules are in [CLAUDE.md](../CLAUDE.md); they apply to every session.

## State (2026-12-07)

- The plan is agreed (decisions 12 to 19): `docs/plan.md` (milestones M0 to M7) and `docs/architecture.md` (crates, data flow, conventions).
- No code yet. Other files: `CLAUDE.md` (rules), `docs/brief.md`, `docs/decisions.md`, `docs/method.md`, `.claude/agents/coder.md` (Sonnet), `.claude/settings.json` (no attribution lines), `LICENSE` (AGPLv3).
- The remote `origin` is set; the user pushes. Nothing is in progress.

## Next task

**M0 T1, workspace and `world`** (`docs/plan.md`, M0 tasks).

1. Ask the user for the go.
2. Ask the user one question first: AGPLv3 "only" or "or later" (decision 9), for the `license` field.
3. Write the task prompt (`docs/method.md`) and spawn the `coder` agent.
4. Review it (checklist in `method.md`), log, update this file, commit.
5. Report the proof and wait for the user before M0 T2.

## Starting a session

- Read this file, then `docs/brief.md` and `docs/decisions.md`.
- Check the toolchain: `rustc --version`, `cargo deny --version` (if missing: `cargo install cargo-deny --locked`).
- Set `CHUNKRAY_DATA` to the test data folder (decision 18) and check its manifests (decision 10) before the first task that reads a world.
- Coder agents: subagent type `coder`. A new or changed agent file is only loaded by a new session.

## Task log

| Task | Commit | Result |
| --- | --- | --- |
| Ready for the next session | first commit | Rules, brief, decisions, method, handoff, coder agent, settings, `.gitignore`, licence |
| Plan | (this commit) | `plan.md`, `architecture.md`, decisions 12 to 19 |
