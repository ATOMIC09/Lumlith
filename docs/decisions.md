# Decisions

Every decision: what, why, and what it replaced. Newest at the bottom.

| # | Date | Area | Decision | Why | Replaces |
| --- | --- | --- | --- | --- | --- |
| 1 | 2026-12-06 | all | The repository will be public: no personal information in any file or commit message (user names, home paths, real names, email addresses, handles, private repository names). Local paths come from environment variables or options | The user's rule | — |
| 2 | 2026-12-06 | all | ChunkRay is 100% original work. No code, text, data or images from other projects, and no mention of other tools as a model or a source in code, comments, docs or commit messages. The private BedrockRay trial is read only for facts and lessons; its code is never ported. Libraries used as dependencies are the only exception: they appear in `Cargo.toml` and in this log with their licence | The user wants the public project to be fully their own | — |
| 3 | 2026-12-06 | method | Rules live in this repository (`CLAUDE.md`, `docs/`), never in Claude's memory | Memory does not move between the user's machines | — |
| 4 | 2026-12-06 | method | The main session waits for the user's OK before every step and every task, including read-only runs | The user reviews every step | The brief's "decide the rest" |
| 5 | 2026-12-06 | docs | `docs/brief.md` is the user's brief, with two personal details removed (a byline handle and the trial's repository owner) and without the names of other projects (their ideas are kept as general lessons) | The brief is needed on every machine, and the repository is public and original (decision 2) | — |
| 6 | 2026-12-06 | git | Commit locally on `main`; never push and never touch GitHub: the user pushes (remote `origin` is set). No co-author or attribution lines: `.claude/settings.json` turns them off for this repository | The user's rules | — |
| 7 | 2026-12-06 | licences | Libraries used as dependencies are fine (for example `wgpu`). Every dependency and its licence is logged here; ask the user before one that is not free and open source or not compatible with AGPLv3 | The user | — |
| 8 | 2026-12-06 | models | Main session: Opus. Coder agents: Sonnet only; hard work is split into smaller Sonnet tasks | The user | — |
| 9 | 2026-12-06 | licences | AGPLv3: `LICENSE` is the official text from gnu.org. "Only" or "or later" is not decided yet | The brief | — |
| 10 | 2026-12-06 | data | Test data: the trial's copies in `%USERPROFILE%\Documents\BedrockRayData\`, used in place and read-only: `big-town` (49,011 overworld, 3,693 nether, 2,444 end chunks; 275 MB), `test-world`, `4-chunks`, `test-blocks` to `test-blocks5`, `pristine/`. Their manifests list paths with the folder name, so they are checked from that folder: `sha256sum -c --quiet <name>.sha256`. All 8 checked OK on 2026-12-06. Reference screenshots: the trial's `ref_screenshot/` | No second copy of 275 MB is needed; the copies are never written | — |
| 11 | 2026-12-06 | toolchain | Found on this machine on 2026-12-06: Rust 1.99.1 stable, `cargo-deny` 0.22.3 installed. Installed game: 57 vanilla packs up to `vanilla_1.26.65` (2,597 files under `textures/blocks`) | Facts for the design | — |
