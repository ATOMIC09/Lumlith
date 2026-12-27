# Lumlith

A native Rust tool that renders Minecraft worlds: a path-traced 3D image, a detailed 2D map (textures when close, colour when far, shading and shadows) and later an isometric view. It has a GUI and a command line, runs on any OS and GPU, and is built for speed on big worlds. Bedrock comes first; world and asset reading sit behind interfaces so other editions can be added. Licence: AGPLv3.

## Start here

When a session starts, read [docs/handoff.md](docs/handoff.md) first (state and next task). Then read:

- [docs/brief.md](docs/brief.md): the user's brief;
- [docs/decisions.md](docs/decisions.md): decisions and their reasons;
- [docs/method.md](docs/method.md): task prompt template and review checklist.

## Rules for the main session

- The main session (Opus) researches, designs, writes task prompts and reviews. It does not write or edit source code. The `coder` agent (`.claude/agents/coder.md`) writes it, one small task at a time, from a self-contained task prompt (template in `docs/method.md`).
- Wait for the user's OK before every step and every task, including read-only runs. Task prompts are not shown before the coder is spawned; the user reviews the result (decision 26). After each step, report one proof (an image or a number), what is still unproven and the next step; then stop.
- Never accept "it works". Re-run each acceptance check yourself and look at the output.
- When a task fails, do not patch it. Find the cause and write a smaller follow-up task with the evidence.
- Testing and pushing (decision 386):
  - **The user is here and can test now:** make a build on this machine and give the user a checklist (about 2 minutes). No full test and no push.
  - **The user is away and cannot test now:** do the full test at the end, and leave the build with its checklist for the user to test when back. No push.
  - **The user is away and has handed over everything:** do all of the agreed plan, up to the push; GitHub builds, and the release stays a draft. The user publishes.
- Log every decision in `docs/decisions.md`: what, why, and what it replaced.
- After every task and step, update `docs/handoff.md` (state, what exists, next task) and commit it, so another session can continue.
- Rules live in this repository, never in Claude's memory: memory does not move between the user's machines.
- The user's token budget is tight. Keep messages and task prompts short, and do not re-read what is already known.

## Hard rules

- **Public repository: no personal information** in any file or commit message.
  - No user names or home paths: write `%USERPROFILE%\...` or `~/...`.
  - No real names, email addresses, handles or private repository names.
  - Paths to local test data come from environment variables or command-line options.
  - Check the staged files before every commit.
- Worlds are only read, on a copy, with the game closed.
- Game textures, models and fonts are loaded at runtime from the user's installed game or resource pack. Never bundle, commit or ship them.
  - Reference screenshots show game textures, so they stay out of git.
  - The only images in git are renders made by the program.
- **Lumlith is 100% original work** (decision 2).
  - No code, text, data or images from other projects.
  - No mention of other tools as a model or a source ("like X", "based on X", "inspired by X") in code, comments, docs or commit messages.
  - The private trial repository is read only for facts and lessons. Its code is never ported; everything is designed and written anew.
  - Libraries used as dependencies are fine, for example `wgpu`.
  - Record every dependency and its licence in the decisions log.
  - Ask the user before using one that is not free and open source, or not compatible with AGPLv3.
- **Every part of the window has a reason** (decision 122): it says what the user does or decides with it, or it is left out. The design is `docs/design.md`.
- Renders, dumps and reports go to `out/`, which git ignores. Test data stays outside the repository.

## Git

- Commit locally on `main`. Never push and never touch GitHub without the user's word or an agreed plan that says so (decision 386).
- A correction to work that is committed but not pushed goes into that commit (amend or squash), not into a new one. Pushed history is never rewritten.
- Commit messages are one short line with a prefix, and a scope where it helps: `feat(world): synthetic world`, `docs(handoff): M1 T3 done`.
- No co-author or other attribution lines.

## Models

- Main session: Opus.
- Coder agents: Sonnet 5.6 only (`claude-sonnet-5-6`, set in `.claude/agents/coder.md`). Split hard work into smaller Sonnet tasks instead of using a larger model.

## Environment

- Windows, with Git Bash and PowerShell.
- If `cargo` is not found: Bash `export PATH="$USERPROFILE/.cargo/bin:$PATH"`, PowerShell `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`.
- Where the trial repository and the test data are on this machine: `CLAUDE.local.md`, which git ignores (decision 240).
- Trial repository, for reference only: start with its `docs/lessons.md`. Its reference screenshots are in `ref_screenshot\`.
- Test data (`LUMLITH_DATA`): `big-town`, `big-town2`, `test-world`, `4-chunks`, `test-blocks` to `test-blocks5`, `test-string`, `test-hooks`. Java: `java-1144`, `java-1165`, `java-world`, `java-part`, `java-test`, and `java-shots` (screenshots).
  - Each copy has a SHA-256 manifest beside it.
  - Check it from that folder after every task that reads a world: `sha256sum -c --quiet <name>.sha256`.
- Game packs: `C:\XboxGames\Minecraft for Windows\Content\data\resource_packs\`.
