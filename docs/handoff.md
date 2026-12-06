# Handoff

Read this first in a new session. The rules are in [CLAUDE.md](../CLAUDE.md); they apply to every session.

## State (2026-12-06)

- The repository holds only the working method, no code and no design:
  - `CLAUDE.md`: rules;
  - `docs/brief.md`: the user's brief;
  - `docs/decisions.md`: decision log;
  - `docs/method.md`: task prompt template and review checklist;
  - `docs/handoff.md`: this file;
  - `.claude/agents/coder.md`: the coder agent (Sonnet);
  - `.claude/settings.json`: no attribution lines;
  - `LICENSE`: AGPLv3.
- `docs/plan.md` and `docs/architecture.md` do not exist yet: they come after the design is agreed.
- The remote `origin` is set; the user pushes. Nothing is in progress.

## Next task

The brief's first task. No code, and nothing written before the user agrees.

1. Ask the user for the go.
2. Read the trial's `docs/lessons.md`, `docs/future.md`, `docs/research/` and `docs/decisions.md` (path in CLAUDE.md).
3. Propose a design, a repository structure and a milestone order in chat, for discussion.
4. Once the user agrees:
   - write `docs/plan.md` and `docs/architecture.md`;
   - log the decisions;
   - update this file;
   - commit.

## Starting a session

- Read this file, then `docs/brief.md` and `docs/decisions.md`.
- Check the toolchain: `rustc --version`, `cargo deny --version` (if missing: `cargo install cargo-deny --locked`).
- Check the test data manifests (decision 10) before the first task that reads a world.
- Coder agents: subagent type `coder`. A new or changed agent file is only loaded by a new session.

## Task log

| Task | Commit | Result |
| --- | --- | --- |
| Ready for the next session | first commit | Rules, brief, decisions, method, handoff, coder agent, settings, `.gitignore`, licence |
