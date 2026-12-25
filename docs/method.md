# Method

How the main session hands work to coder agents and reviews it. The rules themselves are in [CLAUDE.md](../CLAUDE.md).

## Task prompt template

A coder agent starts with no memory of the project. The task prompt is its only context, so it must stand on its own. Spawn it with the subagent type `coder` (Sonnet, `.claude/agents/coder.md`).

```markdown
# Task: <id> <short name>

## Context
<2 to 4 sentences: the project, which milestone, what already exists>

## Goal
<one sentence: what must be true when this is done>

## Inputs
<files, crates, test data paths (as environment variables or options, never a home path)>

## Output
<exact files, types, functions or command-line behaviour to produce>

## Dependencies allowed
<crate, version, licence; or "none new">

## Constraints
- Change only <crates/files>.
- Read-only on world copies. Never bundle or commit game assets.
- Stage files by name (never `git add -A`).
- No personal information in code, tests or commit messages.

## Acceptance check
<the exact commands to run and the result they must give>

## Out of scope
<what not to do>

## Report back
- Files changed, the commands you ran, their output, the commit hash, and anything you were unsure about.
```

## Review of every returned task

1. Re-run the acceptance check yourself. Do not rely on the report.
2. Look at the output (an image, a table, a window) and compare it with what is expected.
3. Any new dependency? Check its licence and log it in `decisions.md`.
4. Anything outside the task's scope? Reject it or split it.
5. World copies unchanged: run the manifest check.
6. No personal information in the commit (files and message).
7. Log any choice in `decisions.md`, update `handoff.md`, commit, then report to the user and wait for the go.

## The full test

Once per version, when all its tasks are done; it counts as the test before the release (decision 311). Tell the user before it starts. After it, only what changed is tested again. A task is tested with the tests of the crates it changed.

## When a task fails

Do not patch it. Find the cause, then write a smaller follow-up task with the evidence (the failing output and the expected one).
