# Plan

Agreed with the user on 2026-12-07 (decisions 12 to 19). How the code is meant to fit together is in [architecture.md](architecture.md); how tasks are written and reviewed is in [method.md](method.md).

## Goal

A native Rust tool that renders Minecraft worlds three ways: a path-traced 3D image, a detailed 2D map (textures when close, colour when far, shading and shadows; its first job is dragging the render box) and later an isometric view. GUI and command line. Any OS and GPU (`wgpu`). Fast on big played worlds: the test world `big-town` has 49,011 overworld chunks (275 MB). Bedrock first; the world reader sits behind an interface so other editions can be added.

## Principles

1. **Big worlds from day one.** One region-streaming layer (regions of 32 x 32 chunks, scanned in parallel, nearest the view first) feeds all three views.
2. **One block model and material table** for every renderer, with flags per part (opacity, emission, light, medium, index of refraction), not per block.
3. **One CPU reference renderer is the truth.** The GPU tracer, the map and the isometric view each get a check command that compares them with it and prints counts. The checks are built before any speed work.
4. **Caches per region**, each with a format version and a checksum. A second run must give the same bytes.
5. **Only a snapshot copy of a world is read**, and the reader cannot write.
6. **Every milestone ends with one proof** shown to the user (an image or a number), and waits for the user's OK.

## Milestones

| # | Milestone | Proof |
| --- | --- | --- |
| M0 | Workspace, licence checks, synthetic world, command-line stub | `chunkray info synthetic:demo` |
| M1 | Fast Bedrock reading: own read-only database reader, chunk decoding (both block layers), snapshot copy, census | big-town census equals 1.70 billion non-air blocks and 3,629 states over all dimensions; whole overworld in under 60 s |
| M2 | Blocks and materials from the installed game: pack stack, textures, own shape rules per family, atlas | big-town coverage report: fallback states listed, 0 missing textures |
| M3 | CPU reference tracer: voxel bricks for a box, albedo mode, then sun and sky, tone mapping and exposure, 16-bit PNG and EXR, emitters, water and glass | Test-world renders beside the user's game screenshots; 0 magenta pixels |
| M4 | 2D map: column scan, region cache, top-down icons from the reference tracer, shading and shadows, check against the 3D reference | Whole big-town overworld map: time, cache size, columns off |
| M5 | GPU: `wgpu` path tracer and map pipeline | GPU against CPU within noise; samples per second |
| M6 | App: world picker, map view (pan, zoom, drag the box), scene files, render queue, progressive preview; own theme (mockups shown first) | Screenshots, then the user tries it |
| M7 | Isometric view: surface scan, mesh, live view | Check against the CPU tracer: 0 holes |

Later, not scheduled: denoiser, hardware ray tracing, the user's own resource packs, Java worlds, Nether and End specifics (fog, sky).

## M0 tasks

Each task is one coder task (template in `method.md`), reviewed before the next.

1. **M0 T1 workspace and `world`.**
   - Cargo workspace: edition 2024, resolver 3, `publish = false`, licence `AGPL-3.0` (only or later: ask the user first).
   - `deny.toml` with the licence list of decision 19.
   - `.gitignore` already exists.
   - Crate `world`:
     - types: block state (name and properties), chunk and region positions, dimension, chunk sections with a palette, biome per column;
     - the `WorldSource` trait (list chunks, read a chunk, report bounds);
     - a deterministic synthetic world `synthetic:demo` for tests.
   - Acceptance: `cargo test -p world`, `cargo deny check`.
2. **M0 T2 `cli`.**
   - The `chunkray` binary with `info <world>`.
   - Prints dimensions, chunk count and bounds for `synthetic:demo`.
   - Errors exit with code 1.

## M1 outline (tasks written when M0 is accepted)

- **Research first, in the main session:** the game's database format as the installed game writes it (file kinds, block compression, key layout) and the chunk section format (versions, palette, two block layers). Write the findings in `docs/research/` in our own words.
- **Tasks:**
  - snapshot copy and world discovery;
  - read-only table and log reader;
  - key layout and chunk listing;
  - section decoding;
  - little-endian NBT and `level.dat`;
  - parallel stream and census command.
- **Acceptance:** the census numbers above, chunks per second, and the world copy's manifest unchanged.

## M2 to M7

Planned in detail when the milestone before is accepted. Known starting points:
- **M2:** the shape families are ordered by how often big-town uses them; each family is checked against the user's screenshots.
- **M4:** the map draws top-down icons made by the reference tracer, so map and 3D render never disagree.
- **M7:** the isometric view keeps only the surface shell of the world, cached per region.
