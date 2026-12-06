# Context for the orchestrator: ChunkRay

Dec 6, 2026

You are the orchestrator of a new repository: the final version of a native Rust tool that renders Minecraft worlds as a path-traced 3D image, a detailed 2D map, and later an isometric view. A trial repository already proved each part; this one is written from scratch and built for speed on big worlds. The project is called ChunkRay (the trial repository keeps its name, BedrockRay).

## What the user wants

- **3D render**: path traced.
- **Detailed 2D map**: textures when close, colour when far, shading and shadows so small objects stand out. Its first job is picking the render box by dragging a rectangle instead of typing six coordinates.
- **Isometric view**, later.
- **Fast on big played worlds.** The trial's test world has 49,011 overworld chunks (275 MB).
- **Both a GUI and a command line.**
- **Any hardware and operating system**, not only NVIDIA on Windows.
- **Not Bedrock only.** Bedrock comes first because the trial proved it, but the design must not tie the renderers to one edition: keep the world reader behind a clear interface so other formats, such as Java, can be added.
- **Licence:** AGPLv3.

## How the work is done

The same method as the trial repository:

- You research, design and review. You do not write source code: coder sub-agents write it, one small task at a time, from a self-contained task prompt. They run on Sonnet to save tokens (trial rule).
- Agree the design, the repository structure and the milestones with the user in this session before any code.
- Re-run every acceptance check yourself and look at the output. When a task fails, find the cause and write a smaller follow-up task.
- Log every decision in `docs/decisions.md`: what, why, and what it replaced.
- After every task, update `docs/handoff.md` (state, what exists, next task) and commit it, so another session can continue.
- Ask the user once, briefly, before anything about textures, licences, scope or anything hard to undo. Decide the rest. The user's token budget is tight: keep messages short.

## Hard rules

- Worlds are only read, on a copy, with the game closed.
- Textures, models and fonts are loaded at runtime from the user's installed game or resource pack. Never bundle, commit or ship them.
- Other projects are for ideas only: never copy their code. Record the licence of every new dependency in the decisions log.
- Commit locally on `main`. Never push.
- Renders, dumps and reports go to `out/`, which git ignores. Test data stays outside the repository.

## Read first: the trial repository

The trial is the BedrockRay repository (private; its local path is in CLAUDE.md). It is a reference, not a code base to copy: its own lessons say the product is written from scratch.

| File | What it gives you |
| --- | --- |
| `docs/lessons.md` | What was proven, Bedrock facts that cost time, design choices to keep, what to do differently, open speed problems |
| `docs/future.md` | Known faults and gaps |
| `docs/research/` | 2D map renderer, big-world test, isometric designs |
| `docs/decisions.md` | Evidence by decision number, and the paths of the test worlds |
| `CLAUDE.md`, `.claude/agents/coder.md`, `docs/plan.md` section 13 | Templates for the working method and the task prompt |

## The user's own survey of map approaches (November 2026)

- **One colour per block** at every zoom looks flat up close.
- **Pre-rendered textured tiles** look good but cost a lot: the highest zoom holds about three quarters of all tiles, and a big world can need hundreds of GB and many hours to render.
- **What makes small objects visible:** shading and shadows (a height cue) and textures when close. Roofs hide what is under them; a Y-cutoff helps.

## First task

Write no code yet. Read the trial files above, then propose to the user a design, a repository structure and a milestone order, for discussion. After the user agrees, set up `CLAUDE.md` and `docs/` (plan, decisions, handoff, architecture) with the rules above.
