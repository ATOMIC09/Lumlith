# Handoff

Read this first in a new session. The rules are in [CLAUDE.md](../CLAUDE.md); they apply to every session.

## State (2026-12-07)

- The plan is agreed (decisions 12 to 19): `docs/plan.md` (milestones M0 to M7) and `docs/architecture.md` (crates, data flow, conventions).
- M0 T1 done: Cargo workspace, `deny.toml`, crate `world` (types, `WorldSource`, `SyntheticWorld` for `synthetic:demo`; 12 tests). Decisions 22 to 25.
- Other files: `CLAUDE.md` (rules), `docs/brief.md`, `docs/decisions.md`, `docs/method.md`, `.claude/agents/coder.md` (Sonnet), `.claude/settings.json` (no attribution lines), `LICENSE` (AGPLv3).
- The remote `origin` is set; the user pushes. Nothing is in progress.

## Next task

**M0 T2, `cli`** (`docs/plan.md`, M0 tasks), after the user has reviewed M0 T1.

1. Ask the user for the go.
2. Write the task prompt (`docs/method.md`), show it to the user, then spawn the `coder` agent.
3. Review it (checklist in `method.md`), log, update this file, commit.
4. Report the proof (`chunkray info synthetic:demo`) and wait for the user: M0 is then done.

Known nit for later: `SectionLayer::get` and `Chunk::block` do not check that x and z are below 16 (x = 16 silently reads the next row).

## Starting a session

- Read this file, then `docs/brief.md` and `docs/decisions.md`.
- Check the toolchain: `rustc --version`, `cargo deny --version` (if missing: `cargo install cargo-deny --locked`).
- Set `CHUNKRAY_DATA` to the test data folder (decision 18) and check its manifests (decision 10) before the first task that reads a world.
- Coder agents: subagent type `coder`. A new or changed agent file is only loaded by a new session.

## Task log

| Task | Commit | Result |
| --- | --- | --- |
| Ready for the next session | first commit | Rules, brief, decisions, method, handoff, coder agent, settings, `.gitignore`, licence |
| Plan | `bca66a7` | `plan.md`, `architecture.md`, decisions 12 to 19 |
| Licence and author | `8188349` | Decisions 20 and 21 |
| M0 T1 workspace and `world` | `16375ec` | 12 tests pass (block counts 536,064 / 43,008 / 2,560, layer 1: 16), `cargo deny check` ok |
