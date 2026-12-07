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

## M2 tasks (proposed 2026-12-07, after the research)

Research: [research/bedrock-packs.md](research/bedrock-packs.md) (pack stack, archives, block to texture data) and [research/block-families.md](research/block-families.md) (families ranked by use in big-town). Pack reading goes in `bedrock::packs`; edition-neutral models, materials, families, registry and atlas go in a new crate `blocks` (it depends on `world` only; `bedrock` fills its texture tables). The packs folder comes from `--packs-dir`, else the default store install path; tests that need the game read `CHUNKRAY_PACKS` and skip when it is unset. Game files are only read, never copied into the repository; images made from them go to `out/`. Every task that reads a world ends with the manifest check.

Families are grouped by geometry so that each task stays small; inside the plan they follow the ranking. States no family handles yet use a fallback model and are listed by the coverage report, so every task shows the fallback count going down.

1. **M2 T1 pack stack.**
   - Find the packs folder; stack `vanilla`, then `vanilla_<version>` in numeric version order (others ignored).
   - Strict `.brarchive` reader (magic, version 1, 256-byte entries, bounds); loose files too. File index by path without extension, later pack wins.
   - JSON with `//` and `/* */` comments, trailing commas and a byte order mark. Merge `blocks.json` per field, `terrain_texture.json` per key, flipbooks per `atlas_tile`.
   - `chunkray packs [--packs-dir]` prints the counts.
   - New dependencies: `serde`, `serde_json` (MIT OR Apache-2.0).
   - Acceptance: unit tests on hand-made archives and JSON; installed game: 57 packs, 1,352 `blocks.json` entries, 1,367 terrain keys, 64 flipbooks, 2,592 block images (1,243 PNG, 1,349 TGA; 134 in subfolders), 1,293 texture sets, 0 archive errors; `orange_terracotta` keeps its textures after the merge.
2. **M2 T2 images.**
   - Decode PNG and TGA (all kinds in the research) to RGBA8, top row first (TGA origin bit honoured); frame 0 of flipbook strips.
   - New dependency: `image` with only the `png` and `tga` features (MIT OR Apache-2.0; its dependencies checked by `cargo deny`).
   - Acceptance: all 2,592 block images decode with 0 errors (2,368 of 16 x 16, 42 larger squares, 174 strips, 8 other; corrected in the review); `grass_side_snowed` from `vanilla` (PNG) and `vanilla_1.21.90` (TGA) are equal pixel for pixel; `chunkray packs --dump <texture>` writes a PNG to `out/`.
3. **M2 T3 block textures.**
   - In `blocks`: edition-neutral face texture tables (per face a list of variants: image, overlay or tint colour; `isotropic`).
   - In `bedrock`: name to `blocks.json` key (exact, then `camelCase`, then a small alias table), faces (one, up/down/side, six), terrain key to images.
   - `chunkray blocks <world> [--packs-dir]` starts here: census scan, then texture coverage per name.
   - Acceptance on big-town: 778 non-air names: 769 exact, 4 `camelCase`, 2 aliases, 3 unknown (old stone slab names, 11 states, 149 blocks); 0 missing terrain keys, 0 missing images; faces one 584, three 118, six 73.
4. **M2 T4 models, materials, registry, cubes.**
   - Model: boxes and quads with per-face texture, UV, tint kind and cull face. Material per part: opacity (opaque, cut-out, blend) set by the family, with texture alpha read as coverage only for cut-out and blend (alpha is a tint mask on grass faces, see the research), emission (0 until M3), medium (none, water, lava).
   - Registry: one state to model id, built once per distinct state (the cell pair with layer 1 moved to T6).
   - Families: cube (one, three or six faces; `pillar_axis`; facing for six-face blocks), leaves (cube, cut-out). Anything else: fallback model (magenta), listed.
   - Coverage report `out/blocks-<world>.tsv`: per state its family or "fallback", blocks.
   - Acceptance on big-town: cube and leaves cover at least 1,636 million blocks (96.1%); fallback states listed with counts; second run gives the same bytes.
5. **M2 T5 model sheet.**
   - `chunkray models <world> [--family <f>]`: one tile per state, most used first, drawn by a small CPU rasteriser (fixed three-quarter view, nearest texel, fixed shade per face direction) into `out/models-<family>.png`.
   - Only for checking shapes against the user's screenshots until the M3 tracer exists; not a renderer.
   - Acceptance: sheet for cube and leaves; the user looks at it beside screenshots.
6. **M2 T6 liquids and low boxes.**
   - Water, lava and their flowing forms (height from `liquid_depth`), bubble column as water; the registry key becomes the cell pair (layer 0, layer 1), with layer-1 water added as parts of the layer-0 model.
   - Snow layer (`height`), carpets, path and farmland (15/16).
   - Acceptance: fallback drops by those families (3.57% + 0.04% of blocks); sheet.
7. **M2 T7 plants.**
   - Cross plant, double plant (`upper_block_bit`), crops (four-quad `#` shape, growth stage textures), coral fans and wall fans, pointed dripstone, kelp, seagrass, hanging vines.
   - Texture list index rules for these families (for example pointed dripstone up or down).
   - Acceptance: fallback count drops; sheet.
8. **M2 T8 flat covers and rails.**
   - Vine (`vine_direction_bits`), glow lichen and sculk vein (`multi_face_direction_bits`), leaf litter, pink petals, wildflowers, lily pad, ladder, rails (`rail_direction`), redstone wire, trip wire.
   - Acceptance: fallback count drops; sheet.
9. **M2 T9 neighbour pass, slabs and stairs.**
   - A second pass for shapes that depend on neighbours, used only when the state lacks the stored property.
   - Slabs (half, double), stairs (`weirdo_direction`, `upside_down_bit`, `corner` or neighbours), upgrade of the 3 old stone slab names.
   - Acceptance: 0 unknown names; fallback count drops; sheet with a corner stair test case.
10. **M2 T10 connected shapes.**
    - Fence, wall, pane and bars, fence gate: stored connections, else neighbours.
    - Acceptance: fallback count drops; sheet.
11. **M2 T11 attached shapes.**
    - Torch, button, pressure plate, lever, tripwire hook, door, trapdoor, coral wall fans (moved from T7).
    - Two T10 fixes: fences and fence gates `Cutout` (bamboo textures have holes); the pane post's broad faces use the glass texture, not the edge.
    - Acceptance: fallback count drops; sheet.
12. **M2 T12 atlas and the M2 proof.**
    - Texture atlas of the textures the models use (padding, mip levels), written to `out/`; the registry refers to atlas places.
    - Acceptance (the M2 proof): big-town coverage report with 0 missing textures and the fallback states listed (the "special" family, signs, banners and others left for later, with counts).

The M2 proof is the big-town coverage report.

## M3 to M7

Planned in detail when the milestone before is accepted. Known starting points:
- **M3:** "special" shapes (chests, beds, signs, banners, skulls and others) are added as the test-world scenes need them; biome tint uses the game's colour maps and `biomes_client.json`.
- **M4:** the map draws top-down icons made by the reference tracer, so map and 3D render never disagree.
- **M7:** the isometric view keeps only the surface shell of the world, cached per region.
