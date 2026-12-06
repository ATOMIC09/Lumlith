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
   - Cargo workspace: edition 2024, resolver 3, `publish = false`, licence `AGPL-3.0-only` (decision 20).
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

## M1 tasks (proposed 2026-12-07, after the research)

Research: [research/bedrock-database.md](research/bedrock-database.md) and [research/bedrock-chunks.md](research/bedrock-chunks.md). All code goes in a new crate `bedrock` (plus `cli` for commands). Every task that reads a world ends with the manifest check.

1. **M1 T1 NBT and `level.dat`.**
   - Little-endian NBT reader: all tag types into a value tree; a fast path that reads a block state compound into `world::BlockState` (name and states, `version` dropped).
   - `level.dat`: 8-byte header, then NBT; expose the level name and storage version.
   - Acceptance: unit tests on hand-made bytes; reads big-town's `level.dat` (storage version 10).
2. **M1 T2 table files and manifest.**
   - Read `CURRENT` and the manifest (live tables, levels, log number); open a table read-only; footer, index, data blocks (compression 0, 2, 4); iterate a table's records (user key, sequence, kind, value).
   - New dependency: `flate2` (MIT or Apache-2.0) for inflate.
   - Acceptance: big-town 151 live tables (levels 0: 1, 2: 3, 3: 147) and 913,155 records; test-blocks 2 tables and 1,387 records.
3. **M1 T3 log reader and merged view.**
   - Log blocks, fragments and write batches; a cut tail ends the file quietly.
   - `Db::open` (read-only): all live tables plus the live log; newest sequence wins; deletions hide keys; full scan in parallel over files.
   - New dependency: `rayon` (MIT or Apache-2.0).
   - Acceptance: records, deletions, distinct and alive keys equal the table in `bedrock-database.md` for big-town, 4-chunks and test-blocks.
4. **M1 T4 key layout and chunk listing.**
   - Parse chunk keys with the guards in the research; a chunk index (dimension, x, z) to its record locations.
   - `BedrockWorld` implements `WorldSource` (list chunks, bounds); `chunkray info <folder>` works on a Bedrock world.
   - Acceptance: big-town per dimension: chunks with any key 49,011 / 3,693 / 2,444, chunks with sub-chunks 48,190 / 3,570 / 1,878, sub-chunk records 460,825 / 26,543 / 7,254.
5. **M1 T5 sub-chunk decoding.**
   - Versions 1, 8 and 9; both layers; every `bits` value; palette through T1; Bedrock cell order converted to ours (decision 22); `read_chunk` returns sections.
   - Acceptance: unit tests on hand-made sections (each `bits` value, one and two layers); every sub-chunk of 4-chunks, test-blocks and big-town decodes with 0 errors; bedrock only in y -64 to -60 of a big-town bottom section.
6. **M1 T6 snapshot copy and world discovery.**
   - `chunkray worlds` lists the game's worlds (folder, name from `levelname.txt`), with the worlds folder found from the OS or given by `--worlds-dir`.
   - A world inside the game's worlds folder is first copied (`level.dat`, `levelname.txt`, `db/`) to a snapshot folder (`--snapshot-dir`, default the OS cache folder) and only the copy is read; other folders are taken as copies already and read in place. A failed copy (game running, file locked) stops with a message.
   - Acceptance: tests on a temporary fake worlds folder; `chunkray worlds` on this machine lists names only (no paths printed in the report).
7. **M1 T7 census.**
   - `chunkray census <world> [--dim]`: parallel scan of every sub-chunk; prints chunks, sub-chunks, non-air blocks per layer, distinct states, bad records skipped, time and chunks per second; writes a state count table to `out/`. A second run gives the same table bytes.
   - Acceptance: big-town all dimensions 1.70 billion non-air blocks and 3,629 states; overworld in under 60 s; manifest unchanged.

The M1 proof is the census output for big-town.

## M2 to M7

Planned in detail when the milestone before is accepted. Known starting points:
- **M2:** the shape families are ordered by how often big-town uses them; each family is checked against the user's screenshots.
- **M4:** the map draws top-down icons made by the reference tracer, so map and 3D render never disagree.
- **M7:** the isometric view keeps only the surface shell of the world, cached per region.
