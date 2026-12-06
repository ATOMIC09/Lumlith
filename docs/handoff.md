# Handoff

Read this first in a new session. The rules are in [CLAUDE.md](../CLAUDE.md); they apply to every session.

## State (2026-12-07)

- The plan is agreed (decisions 12 to 19): `docs/plan.md` (milestones M0 to M7) and `docs/architecture.md` (crates, data flow, conventions).
- M0 T1 done: Cargo workspace, `deny.toml`, crate `world` (types, `WorldSource`, `SyntheticWorld` for `synthetic:demo`; 12 tests). Decisions 22 to 25.
- M0 T2 done: crate `cli`, binary `chunkray`, `info <world>` (3 integration tests). Decisions 26 and 27. **M0 is complete**; its proof is `chunkray info synthetic:demo`.
- Other files: `CLAUDE.md` (rules), `docs/brief.md`, `docs/decisions.md`, `docs/method.md`, `.claude/agents/coder.md` (Sonnet), `.claude/settings.json` (no attribution lines), `LICENSE` (AGPLv3).
- The remote `origin` is set; the user pushes. Nothing is in progress.

## Next task

**M1 research**, after the user has accepted M0 (`docs/plan.md`, M1 outline).

1. Ask the user for the go.
2. In the main session: research the game's world database format and the chunk section format; write the findings in `docs/research/` in our own words.
3. Plan the M1 tasks in `plan.md`, then write each task prompt and spawn the `coder` agent (prompts are not shown first, decision 26).
4. After each task: review (checklist in `method.md`), log, update this file, commit, report the proof and wait for the go.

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
| M0 T1 review | `9c2cd8d` | Decisions 22 to 25 |
| M0 T2 `cli` | `614a483` | `chunkray info synthetic:demo` prints 21 chunks; errors exit 1; `cargo deny check` ok |
