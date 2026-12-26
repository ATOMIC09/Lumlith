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
| M0 | Workspace, licence checks, synthetic world, command-line stub | `lumlith info synthetic:demo` |
| M1 | Fast Bedrock reading: own read-only database reader, chunk decoding (both block layers), snapshot copy, census | big-town census equals 1.70 billion non-air blocks and 3,629 states over all dimensions; whole overworld in under 60 s |
| M2 | Blocks and materials from the installed game: pack stack, textures, own shape rules per family, atlas | big-town coverage report: fallback states listed, 0 missing textures |
| M3 | CPU reference tracer: voxel bricks for a box, albedo mode, then sun and sky, tone mapping and exposure, 16-bit PNG and EXR, emitters, water and glass | Test-world renders beside the user's game screenshots; 0 magenta pixels |
| M4 | 2D map: column scan, region cache, top-down icons from the reference tracer, shading and shadows, check against the 3D reference | Whole big-town overworld map: time, cache size, columns off |
| M5 | GPU: `wgpu` path tracer and map pipeline | GPU against CPU within noise; samples per second |
| M6 | App: world picker, map view (pan, zoom, drag the box), scene files, render queue, progressive preview; own theme (mockups shown first) | Screenshots, then the user tries it |
| M7 | Isometric view: surface scan, mesh, live view | Check against the CPU tracer: 0 holes |

Later versions are planned in a private file (decision 303).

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
   - The `lumlith` binary with `info <world>`.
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
   - `BedrockWorld` implements `WorldSource` (list chunks, bounds); `lumlith info <folder>` works on a Bedrock world.
   - Acceptance: big-town per dimension: chunks with any key 49,011 / 3,693 / 2,444, chunks with sub-chunks 48,190 / 3,570 / 1,878, sub-chunk records 460,825 / 26,543 / 7,254.
5. **M1 T5 sub-chunk decoding.**
   - Versions 1, 8 and 9; both layers; every `bits` value; palette through T1; Bedrock cell order converted to ours (decision 22); `read_chunk` returns sections.
   - Acceptance: unit tests on hand-made sections (each `bits` value, one and two layers); every sub-chunk of 4-chunks, test-blocks and big-town decodes with 0 errors; bedrock only in y -64 to -60 of a big-town bottom section.
6. **M1 T6 snapshot copy and world discovery.**
   - `lumlith worlds` lists the game's worlds (folder, name from `levelname.txt`), with the worlds folder found from the OS or given by `--worlds-dir`.
   - A world inside the game's worlds folder is first copied (`level.dat`, `levelname.txt`, `db/`) to a snapshot folder (`--snapshot-dir`, default the OS cache folder) and only the copy is read; other folders are taken as copies already and read in place. A failed copy (game running, file locked) stops with a message.
   - Acceptance: tests on a temporary fake worlds folder; `lumlith worlds` on this machine lists names only (no paths printed in the report).
7. **M1 T7 census.**
   - `lumlith census <world> [--dim]`: parallel scan of every sub-chunk; prints chunks, sub-chunks, non-air blocks per layer, distinct states, bad records skipped, time and chunks per second; writes a state count table to `out/`. A second run gives the same table bytes.
   - Acceptance: big-town all dimensions 1.70 billion non-air blocks and 3,629 states; overworld in under 60 s; manifest unchanged.

The M1 proof is the census output for big-town.

## M2 tasks (proposed 2026-12-07, after the research)

Research: [research/bedrock-packs.md](research/bedrock-packs.md) (pack stack, archives, block to texture data) and [research/block-families.md](research/block-families.md) (families ranked by use in big-town). Pack reading goes in `bedrock::packs`; edition-neutral models, materials, families, registry and atlas go in a new crate `blocks` (it depends on `world` only; `bedrock` fills its texture tables). The packs folder comes from `--packs-dir`, else the default store install path; tests that need the game read `LUMLITH_PACKS` and skip when it is unset. Game files are only read, never copied into the repository; images made from them go to `out/`. Every task that reads a world ends with the manifest check.

Families are grouped by geometry so that each task stays small; inside the plan they follow the ranking. States no family handles yet use a fallback model and are listed by the coverage report, so every task shows the fallback count going down.

1. **M2 T1 pack stack.**
   - Find the packs folder; stack `vanilla`, then `vanilla_<version>` in numeric version order (others ignored).
   - Strict `.brarchive` reader (magic, version 1, 256-byte entries, bounds); loose files too. File index by path without extension, later pack wins.
   - JSON with `//` and `/* */` comments, trailing commas and a byte order mark. Merge `blocks.json` per field, `terrain_texture.json` per key, flipbooks per `atlas_tile`.
   - `lumlith packs [--packs-dir]` prints the counts.
   - New dependencies: `serde`, `serde_json` (MIT OR Apache-2.0).
   - Acceptance: unit tests on hand-made archives and JSON; installed game: 57 packs, 1,352 `blocks.json` entries, 1,367 terrain keys, 64 flipbooks, 2,592 block images (1,243 PNG, 1,349 TGA; 134 in subfolders), 1,293 texture sets, 0 archive errors; `orange_terracotta` keeps its textures after the merge.
2. **M2 T2 images.**
   - Decode PNG and TGA (all kinds in the research) to RGBA8, top row first (TGA origin bit honoured); frame 0 of flipbook strips.
   - New dependency: `image` with only the `png` and `tga` features (MIT OR Apache-2.0; its dependencies checked by `cargo deny`).
   - Acceptance: all 2,592 block images decode with 0 errors (2,368 of 16 x 16, 42 larger squares, 174 strips, 8 other; corrected in the review); `grass_side_snowed` from `vanilla` (PNG) and `vanilla_1.21.90` (TGA) are equal pixel for pixel; `lumlith packs --dump <texture>` writes a PNG to `out/`.
3. **M2 T3 block textures.**
   - In `blocks`: edition-neutral face texture tables (per face a list of variants: image, overlay or tint colour; `isotropic`).
   - In `bedrock`: name to `blocks.json` key (exact, then `camelCase`, then a small alias table), faces (one, up/down/side, six), terrain key to images.
   - `lumlith blocks <world> [--packs-dir]` starts here: census scan, then texture coverage per name.
   - Acceptance on big-town: 778 non-air names: 769 exact, 4 `camelCase`, 2 aliases, 3 unknown (old stone slab names, 11 states, 149 blocks); 0 missing terrain keys, 0 missing images; faces one 584, three 118, six 73.
4. **M2 T4 models, materials, registry, cubes.**
   - Model: boxes and quads with per-face texture, UV, tint kind and cull face. Material per part: opacity (opaque, cut-out, blend) set by the family, with texture alpha read as coverage only for cut-out and blend (alpha is a tint mask on grass faces, see the research), emission (0 until M3), medium (none, water, lava).
   - Registry: one state to model id, built once per distinct state (the cell pair with layer 1 moved to T6).
   - Families: cube (one, three or six faces; `pillar_axis`; facing for six-face blocks), leaves (cube, cut-out). Anything else: fallback model (magenta), listed.
   - Coverage report `out/blocks-<world>.tsv`: per state its family or "fallback", blocks.
   - Acceptance on big-town: cube and leaves cover at least 1,636 million blocks (96.1%); fallback states listed with counts; second run gives the same bytes.
5. **M2 T5 model sheet.**
   - `lumlith models <world> [--family <f>]`: one tile per state, most used first, drawn by a small CPU rasteriser (fixed three-quarter view, nearest texel, fixed shade per face direction) into `out/models-<family>.png`.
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

## M3 tasks (proposed 2026-12-07, after the research)

Research: [research/m3-tracer.md](research/m3-tracer.md) (trial facts, the six named 4-chunks screenshots and their cameras, open M2 checks, design). New crates `scene` and `trace` (both edition-neutral); `bedrock` gives the context function and the biome data; commands in `cli`. Views a to f are the named 4-chunks cameras in the research. Every task that reads a world ends with the manifest check. Every render prints size, samples, time, samples per second, magenta pixels (counted from fallback hits) and a checksum. Side-by-side images with the screenshots are made by the main session in `out/` and never committed.

1. **M3 T1 scene bricks.**
   - Crate `scene`: render box, parallel chunk read, one model id per cell from a context function supplied by the caller, 8 x 8 x 8 bricks (top grid of `u32`, uniform bricks, pool of `u16` ids), emitter list placeholder, checksum.
   - `lumlith scene <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> [--probe x,y,z]` prints chunks read, non-air cells, bricks (total, empty, uniform, stored), models, bytes, time, checksum; `--probe` prints the states and model of one cell.
   - Acceptance: whole 4-chunks (x -128..239, y -64..-16, z -128..351): non-air cells 394,024 (census, layer 0) plus cells with only layer 1; probes of three known blocks; same checksum twice; build under 1 s; big-town 512 x 512 box around spawn: time and bytes per chunk printed (the trial's 75 KB per chunk is the mark to beat).
2. **M3 T2 camera and albedo render.**
   - Crate `trace`: camera (game convention, vertical FOV), brick and cell walk, part intersection, atlas texel lookup, cut-out, placeholder tint constants; `--mode albedo`; 8-bit sRGB PNG.
   - `lumlith render <world> --box ... --camera x y z --yaw --pitch --fov --size WxH --mode albedo [--threads n] [--out file]`.
   - Acceptance: views a to f render; magenta count equals the fallback pixels (non-zero until T3 to T5); same bytes twice and with 1 and 20 threads; the FOV question settled on view b (landmark pixel positions for vertical and horizontal FOV 90, the closer one logged); images beside the screenshots.
3. **M3 T3 redstone cubes.**
   - Pistons and sticky pistons (base, extended base, arm heads `piston_arm_collision` with the trial's facing table, checked), observer, dispenser and dropper, crafter, hopper.
   - Acceptance: 4-chunks fallback drops by these states; sheet; views a to c beside the screenshots: fronts and arms face the same way.
4. **M3 T4 repeaters, comparators, tilts.**
   - Repeater (delay, lit), comparator (mode, lit), wall torches tilted, lever handles tilted (on, off; wall, floor, ceiling).
   - Acceptance: fallback drops; views a to d beside the screenshots: repeater torches, comparator front, torch and lever tilt match (the `cardinal_direction` and tilt checks).
5. **M3 T5 beds and signs.**
   - Beds and standing, wall and hanging signs from the game's entity textures (own box and UV layout; no sign text in M3); chest if not done.
   - Acceptance: 4-chunks and test-world fallback 0 states; views a to f 0 magenta pixels in albedo.
6. **M3 T6 biome data.**
   - Decode `Data3D` (checked on the test data first) into numeric ids per cell; no names (the id table is deferred to M4, decision 51). Climate and map tints from the behaviour pack, colour maps and `biomes_client.json`, looked up by biome name. `lumlith biomes <world>` prints the numeric ids and cell counts.
   - Acceptance: 4-chunks, test-world and test-blocks hold one id each; big-town ids and counts printed; same table bytes twice.
7. **M3 T7 biome tint in the scene.**
   - One biome for the whole render: `--biome <name>` (default `plains`); its grass, foliage, dry foliage and water colours from T6's game data, used by albedo; lily pad and fixed tints stay constants.
   - Acceptance: albedo grass-top patch within 6 of 255 per channel of the screenshot patch in views a, d and e; leaves and water beside the screenshots.
8. **M3 T8 sun and sky.**
   - `--mode path`: diffuse bounces, sun disc with direct sampling, sky gradient, upward normal for upright quads, depth, seed, `--time` and sun angles; exposure and clamp only.
   - Acceptance: same bytes twice and with 1 and 20 threads; benchmark view (view b, 1280 x 618, depth 5, 20 threads) at least 5.0 million samples per second; views a to f at noon beside the screenshots.
9. **M3 T9 tone mapping and output.**
   - Exposure in stops, filmic curve, `--tone none`; 16-bit PNG; EXR of linear radiance (new dependency `exr`, BSD-3-Clause).
   - Acceptance: EXR read back equals the in-memory linear image; 16-bit and 8-bit PNG agree after rounding; `cargo deny check`; sun-lit view without clipped highlights beside the 8-bit clamp image.
10. **M3 T10 emitters.**
    - Emission per part from our table of light levels, seen and cast brightness, emission on hit; emitter list in the scene.
    - Acceptance: emitter counts per world (4-chunks, test-blocks5); night view of test-blocks5 beside `overall night glowing.png`: the same blocks glow; views without emitters byte-identical to T9.
11. **M3 T11 aimed emitter rays.**
    - One aimed ray per hit at a nearby emitter, no double count.
    - Acceptance: same mean light as T10 at many samples (within 1% on a fixed view) with lower noise at 64 samples (measured); samples per second printed.
12. **M3 T12 water and glass coverage** (split, decision 74).
    - T12 (done, decision 75): coverage by alpha times opacity, same-medium faces skipped.
    - T12b to T12f (done, decisions 76 to 80): sloped water tops (wider cell context), the shared-air corner rule chosen by the user from a comparison, flowing texture pointing downhill at the game's size.
    - Acceptance: views without see-through parts byte-identical; pool views beside the pool screenshots (heights, steps); glass tower in view f.
13. **M3 T13 Fresnel and refraction.**
    - Schlick mirror on water, glass and ice; Snell refraction in water; thin glass; own salted random numbers.
    - Acceptance: views without these materials byte-identical; pool view beside the screenshots; benchmark speed printed.

The M3 proof: views a to f (and the pool) rendered in path mode beside the screenshots, 0 magenta pixels, samples per second on the benchmark view.

## M4 tasks (proposed 2026-12-17, after the research)

Research: [research/m4-map.md](research/m4-map.md). The map is what a straight-down ray of the reference tracer sees: cells resolved with the scene's `CellRules`, top-down icons traced by `trace`, checked column by column against an orthographic albedo render. New crate `map` (edition-neutral). Every task that reads a world ends with the manifest check; every map run prints time, sizes and a checksum, and a second run gives the same bytes. Comparison images are made by the main session in `out/`.

1. **M4 T1 orthographic camera.**
   - `trace`: parallel rays, `lumlith render ... --ortho <blocks across the image height>` (yaw and pitch as now; pitch 90 is straight down).
   - Acceptance: perspective renders byte-identical to HEAD; 4-chunks seen from straight above at 16 pixels per block, albedo and path, same bytes for 1 and 20 threads; a block edge falls exactly on a pixel edge (number printed for a known block).
2. **M4 T2 top-down icons.**
   - `trace`: one cell's model traced from straight above, 16 x 16 texel-centre rays: linear colour, coverage, tint kind per texel; mips to 1 pixel. `lumlith icons <world> --box ...` writes a sheet of every model in the box.
   - Acceptance: a one-cell scene rendered by T1 at 16 pixels per block equals the icon (tint applied) for every model of 4-chunks (count of models equal, 0 differ); sheet looks right (stairs, slabs, fences, rails, water slopes); same bytes twice.
3. **M4 T3 column scan.**
   - Crate `map`: per chunk, top-down layers (cell key, y; same-medium skip; stop at the first full-cover icon or after 4), biome id at the top layer. `lumlith columns <world> [--dim] [--region rx rz]`.
   - Acceptance: probes of known columns in 4-chunks (pool, glass tower, a fence); layer-count table; big-town whole overworld time on 20 threads (goal under 30 s) and same checksum twice.
4. **M4 T4 region cache and flat map.**
   - Region file per 32 x 32 chunks (format version, world stamp, palette of cell keys, `flate2`); `lumlith map <world> [--dim] [--area] --ppb 1 --out` draws each column's composited mean colour (mip level 1 x 1, plains tint).
   - Acceptance: big-town whole overworld image; scan time, cache bytes per chunk (trial mark 492), time from the cache; same cache bytes twice; a changed format version rebuilds.
5. **M4 T5 textured map.**
   - Icons drawn at 1, 2, 4, 8 and 16 pixels per block by mip level; zoom below 1 averages columns.
   - Acceptance: 4-chunks at 16 pixels per block beside the T1 orthographic albedo render (should look the same); big-town spawn area at 4; time per million columns.
6. **M4 T6 map-check.**
   - `lumlith map-check <world> --area ...`: the same area as an orthographic albedo render at 16 pixels per block and as the map, compared per column (mean difference per column; off above a threshold); worst columns listed with block names.
   - Acceptance: 4-chunks 0 columns off (or every one explained); big-town spawn 512 x 512 count printed; the main session looks at the worst columns.
7. **M4 T7 shading.**
   - Solid and floor heights per column; slope and stepped shadow with the user-accepted trial values; optional water darkened by depth; `--shade`, sun angles.
   - Acceptance: 4-chunks and a big-town area beside the orthographic path render at the same sun: shadows fall the same way with the same lengths; whole overworld at 4 blocks per pixel shaded: time and memory.
8. **M4 T8 biome tint per column** (needs the user's answer on the biome id table, decision 86).
   - The id to name table; biome per column at its top layer, blended over 5 x 5 columns with 2 from neighbouring regions; the same tint in the scene for `render` and `map-check`.
   - Acceptance: every big-town id named; a savanna or swamp border in big-town beside the same area in 3D; map-check counts unchanged on plains worlds.
9. **M4 T9 nether and Y-cutoff.**
   - Nether columns start at the first air below the roof; `--top <y>` starts every column lower (roofs off).
   - Acceptance: big-town nether map (image, time); a town area with `--top` beside the orthographic render of the box with the same top.

The M4 proof: the whole big-town overworld map, shaded, with scan time, cache size, time from the cache, and map-check's columns off.

Done (decisions 88 to 99); proof in decision 100. Added after the review: **M4 T10 empty columns** (`map --empty`, decision 104). M4 accepted (decision 103).

## M5 tasks (proposed 2026-12-17, after the research)

Research: [research/m5-gpu.md](research/m5-gpu.md). New crate `gpu` (`wgpu` 31, `pollster`, `bytemuck`), inside `wgpu`'s default limits. Every GPU step is a twin of named CPU code and is compared with it; the CPU stays the truth. GPU tests skip with a message when no adapter is found and share one lock. Every task that reads a world ends with the manifest check; speed is the median of 3 runs. Comparison images are made by the main session in `out/`.

1. **M5 T1 crate `gpu` and `gpu-info`.**
   - Adapter rule (high performance, discrete before integrated, no software adapter; `--adapter <text>`), device with default limits; a compute smoke shader that fills an image.
   - Acceptance: `lumlith gpu-info` names the RTX 3070 and its backend and prints the limits; the smoke image's checksum equals the CPU-computed one; `cargo deny check` passes, new licences logged.
2. **M5 T2 tables as words (CPU only).**
   - `trace::pack`: compiled models, parts, faces, the scene's top grid and pool pages (at most 128 MiB each, at most 4), column tints, emitters and the aim index as `u32` words; unpack for tests.
   - Acceptance: every model of 4-chunks and of the big-town 1024 box unpacks equal; `lumlith scene ... --words` prints the bytes per buffer: the 1024 box fits the default limits; renders unchanged.
3. **M5 T3a GPU albedo: walk, boxes and quads.**
   - Scene and table upload, pinhole and orthographic cameras, the brick and cell walk, box and quad parts, cut-out alpha; `render --gpu` and `--compare` (pixels off by more than 2, diff image).
   - Acceptance: 4-chunks views a to e and an orthographic top view: pixels off only where the CPU ray meets water, glass or a liquid (counts printed); same bytes twice.
4. **M5 T3b GPU albedo: liquids, see-through, tint.**
   - Sloped liquid shapes with flow, blend coverage, per-column biome tint.
   - Acceptance: views a to f, the pool views and a test-blocks sheet: at most 0.05% of pixels off, all on edges in the diff images; the swamp or savanna border of decision 97 beside the CPU.
5. **M5 T4a GPU path: sun, sky, bounces.**
   - Sun disc and shadow rays, sky gradient and neutral sky light, Lambert bounces, upright plant shading, night factor; emitter hits counted fully (no aimed rays yet); batches of about 0.1 to 0.2 s; sums read back and finished by `trace`'s own code (8 and 16-bit PNG, EXR).
   - Acceptance: views a to e at 256 samples: mean within 0.5% per channel, at most 1% of 8 x 8 blocks off; same bytes twice and for two batch sizes; samples per second on view b against the CPU's 9.9 million.
6. **M5 T4b GPU path: Fresnel and refraction.**
   - Schlick mirror, Snell into water, thin glass, with the CPU's use numbers.
   - Acceptance: view f and the pool views at 256 samples within the path bar; views without water or glass unchanged from T4a.
7. **M5 T5 GPU aimed emitter rays.**
   - Emitter list and region index, the CPU's choice rule and weighting.
   - Acceptance: night view of test-blocks5: mean equal to T4a's within the bar, noise at 64 samples lower (measured); view b speed printed.
8. **M5 T6 icon cache and single region reads (CPU speed items, decision 101).**
   - Icons and split icons cached on disk with a format version and a pack stamp; each region read once in tinted shaded runs.
   - Acceptance: warm whole-overworld map (4 blocks per pixel, shaded, tinted) with the same image checksum `7438a2f6090993b5`; icon time from 4.4 s to under 0.5 s; region reads counted once.
9. **M5 T7 GPU map: flat and textured.**
   - Icon levels 16 to 1 in one atlas texture; per-region column buffers; a compute draw of an area at 1 to 16 pixels per block or 1 to 16 blocks per pixel, in batches of regions; `map --gpu --compare`.
   - Acceptance: 0 pixels off unshaded for the whole overworld at 4 blocks per pixel and the spawn at 16 pixels per block; draw time printed.
10. **M5 T8 GPU map: shading.**
    - Heights with the 33-block halo, slope, stepped shadow, water by depth.
    - Acceptance: the same two maps shaded, pixels off by at most 1 of 255 (count printed); draw time.
11. **M5 T9 GPU map: tint per column.**
    - Split icon terms and the tint grid with its halo.
    - Acceptance: the same two maps tinted within 1 of 255; a swamp border beside the CPU map.

The M5 proof: views a to f and the pool on the GPU beside the CPU at 256 samples (mean ratio and blocks off), the GPU speed against the CPU on view b, and the whole tinted, shaded overworld map from the GPU with its pixels off and draw time.

## M6 tasks (proposed 2026-12-22, after the research)

Research: [research/m6-app.md](research/m6-app.md). New crates `project` (shared by the command and the window) and `gui` (`eframe` 0.38.1 without its default fonts). Every window task is reviewed with the scripted mode and its screenshot, then tried by the user in about 2 minutes. A window shows only what works at that point. Tasks that read a world end with the manifest check.

1. **M6 T1 mockups (main session, no code). Done: look A, [design.md](design.md) (decision 121).**
   - Two looks, each with three screens: world picker, map with a dragged box, preview with the queue. Colours, fonts, spacing.
   - Acceptance: the user picks one, or says what to change.
2. **M6 T2 `gpu` on `wgpu` 30. Done (decision 125).**
   - Acceptance: the five images of the research byte-identical to `e86fc86`; the full test suite and `cargo deny check` pass.
3. **M6 T3 why the town is slow (measuring only). Done (decision 126, [research/m6-town-speed.md](research/m6-town-speed.md)).**
   - A bench command that counts, per bounce, bricks and cells walked, parts tested and rays still alive, and times variants that each remove one candidate cause.
   - Acceptance: a table that says where the time of town view A goes, with images unchanged. The fix is its own task (T3b), agreed with the user on that evidence.
   - **M6 T3b no loop counter in the path and albedo shaders. Done (decision 128).** Acceptance: the five images and the sums byte-identical, on the Intel UHD 770 too; the town at most 0.5 of the time in a paired run; each shader loop has its cap noted.
4. **M6 T4a `project`: open a world. Done (decision 131).** Settings, world lookup, snapshot, packs, registry and tints move out of `cli`.
   - Acceptance: `info`, `worlds`, `blocks` and `render` give byte-identical output to the commit before.
5. **M6 T4b `project`: render jobs. Done (decision 132).** Scene, atlas, tracer, CPU or GPU render and outputs, with progress and cancel.
   - Acceptance: views a to f, albedo and path, CPU and GPU, byte-identical; a cancelled job leaves no file.
6. **M6 T4c `project`: map jobs. Done (decision 133).** Region loading, models, tints and drawing.
   - Acceptance: the whole overworld and the spawn, shaded and tinted, byte-identical on CPU and GPU.
7. **M6 T5 scene files. Done (decision 135).** `render --save-scene <file>` and `render --scene <file>`.
   - Acceptance: a saved scene renders the same bytes as the options that made it; a wrong field or version gives a clear error.
8. **M6 T6 path session. Done (decision 137).** `gpu::path` split into create, add a batch (rows and samples), read, reset; sums stay on the GPU.
   - Acceptance: sums after 64 samples equal today's bytes for view b and town view A, for two batch sizes; longest batch printed, bar 20 ms.
9. **M6 T7 map tiles. Done (decisions 138 and 139).** 512 x 512 tiles drawn into textures, with the cache of 256.
   - Acceptance: tiles read back and joined equal `lumlith map` with 0 pixels off at 16 pixels per block, 1 pixel per block and 4 blocks per pixel, shaded and tinted; time per tile at all nine levels.
10. **M6 T8 window and world picker. Done (decisions 140 to 144).** Crate `gui`, one device shared by the window and its jobs (decision 134: `RenderJob` and `MapJob` take an open device), system font, scripted mode, the wall of worlds (picture, name, date), a dropped folder. Layout of `design.md`.
    - Acceptance: a screenshot from the scripted mode; the user opens a world (still to do by the user).
11. **M6 T9 map view. Done (decisions 145 to 149).** Pan, wheel zoom, dimension, height cut, block position under the pointer; worker loading.
    - Acceptance: a scripted pan and zoom over big-town with frame times (bar 16 ms, 95th percentile) and time to a full view, cold and warm; the final screenshot's map area equals `lumlith map`.
12. **M6 T10 render box. Done (decisions 150 and 151).** Drag, move and resize on the map, bottom and top height, size shown.
    - Acceptance: a scripted drag gives the expected box numbers; the saved scene file renders that box.
13. **M6 T11 preview. Done (decisions 153, 154, 157).** The box in 3D inside the window.
    - **T11a** `project`, `gpu`: a preview made from a scene: loads the box on a worker (progress, cancel), draws albedo and path samples into a texture on the window's device, tone curve on the GPU, no read-back. Acceptance: after 64 samples its pixels equal `lumlith render --scene`.
    - **T11b** `gui`: tabs Map and Preview; the image keeps the output's shape; drag to look, W A S D to move, Space and Shift for up and down, the wheel changes the speed; albedo while moving, path samples when still, with the samples so far; one button back to the camera that sees the whole box.
    - **T11c** `gui`: time of day strip; camera and time go into the saved scene.
    - **T11d** a lost or busy graphics card no longer ends the program (decision 144): message, and the window goes on.
    - Acceptance: frame times while moving, on 4-chunks and the town (bar 33 ms, 95th percentile); the saved scene gives the preview's picture.
14. **M6 T12 render queue. Done (decision 156).** Add, order, cancel, progress, open the result.
    - **T12a** `project`: queue with one job at a time, order, cancel, progress in samples; writes the image and its scene beside it.
    - **T12b** `gui`: image size, samples, "Add to queue"; rows with picture, state, progress, open, cancel, up and down; the preview pauses while a render runs.
    - Acceptance: two queued scenes give the same bytes as the command; cancelling the first starts the second.
15. **M6 T13 finish. Done (decision 158).** All screens against `design.md` at 100%, 125%, 150% and 200% display scale and at the smallest window; keyboard focus; texts that fit; then the M6 proof.
    - Acceptance: screenshots of the three screens; every part has its reason in `design.md`.

The M6 proof: from the window alone, open big-town, find a place, drag a box, set the camera, queue a render, and get the same image as the command from the saved scene. **Shown on 2026-12-23** (decision 159): 0 of 2,073,600 pixels different. The user has not tried it yet.

## M7 tasks

The isometric view: the whole world seen at an angle with parallel rays, real blocks, live in the window. Design, measurements and the final task list: [research/m7-iso.md](research/m7-iso.md) (decision 155). Only the bricks that can be seen are kept, and our own tracer draws them. S1 (faster first look at the map) is done (decision 154).

## Later, and leftovers

Planned in detail when the milestone before is accepted. Known starting points:
- **M5:** done (decisions 105 to 115); proof in decision 115.
- **M6:** done but for the user's own trial. Render boxes up to 2048 x 384 x 2048 fit (decision 157).
- **M5 leftovers (small tasks, any time):** move the RGBA PNG writer and the EXR reader from `cli` into `trace` on its existing `image` and `exr` crates; the magenta fallback shapes once the user's screenshots exist (decision 101).
- **Before M5 (kept for history):** the GPU twins of `trace` (path and albedo, per-column tint, orthographic camera) and of the map's drawing (icons as a texture array with mips, per-region column textures, slope, shadow, water depth, tint split). Trial facts: its GPU tracer used its own 32-bit random numbers and was compared with the CPU by statistics at 256 samples (whole-image mean within 0.5%, 8 x 8 block means), exact for albedo; its GPU map equalled its CPU map to 1 of 255 in at most 535 of 4.2 million pixels. Speed items from M4: cache the split icons; read each region once in tinted map runs.
- **M7:** the isometric view keeps only the surface shell of the world, cached per region.

## After the first trial: F1 to F9 (approved 2026-12-23, decision 166; all done, decisions 167 to 194)

The user's remarks and their causes are in `handoff.md`. No stops between tasks. Three lanes work side by side in worktrees of their own: window (`fix-gui`), engine (`fix-engine`), blocks (`fix-blocks`).

| Task | Lane | What | Acceptance |
| --- | --- | --- | --- |
| F1a | window | 3D camera: right turns right, W along the view, 8 blocks per second, Ctrl 5 times, pointer held while looking | unit tests of each move; a scripted flight |
| F1b | window | menu on right click: map and Isometric "Open 3D here", "Hide above this block", "Copy coordinates"; 3D "Turn around this block", "Copy coordinates" | scripted clicks, screenshots |
| F2a | window | one switch "Path tracing" for Preview and Isometric, off at the start; off: quick light, the card idle at rest | no GPU work at rest, counted |
| F2b | engine | Isometric: a tile shows each region as soon as it is there | first picture of a first visit in about 1 to 2 s; final tiles unchanged |
| F3a | window | map: shading, sun, water depth | the window equals `lumlith map` with the same options |
| F3b | engine, window | Isometric: light on and off, sun direction | off: no shadow, no noise; equals `lumlith iso` |
| F4 | engine, window | 32 and 64 pixels per block in both views | map 0 pixels off against the 16 level enlarged |
| F5 | engine, window | "Hide above" follows the drag: measure what keeping the columns of the view costs, then build | a new height on the map within 0.1 s, the same picture as `map --top` |
| F6 | window | name of the block under the pointer, save picture, Home, Q and E, brightness, reload | scripted, files compared |
| F7 | blocks | shapes for the pink blocks the trial's screenshots show | 0 pink in the test worlds, renders beside the screenshots |
| F8 | blocks | block entities and entities: sign text with glow ink, banners, items in frames and on shelves, armor stands | renders beside the screenshots |

## After the second trial: G1 to G6 (agreed 2026-12-23, decision 195; all done, decisions 195 to 203)

The user's remarks and their causes are in `handoff.md`.

| Task | What | Acceptance |
| --- | --- | --- |
| G1 | Preview: E flies up, Q down; Space and Shift stay; the hint names them | unit tests of each move; a scripted flight |
| G2a | Doors: open or shut and direction from the lower half, hinge from the upper half, for both halves. Repeaters: locked when a powered repeater or comparator points into their side; the bar takes the place of the moving torch | renders beside the user's door picture and `locked repeater.png`; big-town: both halves of every door on the same side |
| G2b | Lava with sloped tops, by the rule water has | the stream of the test world runs down without steps; water unchanged |
| G2c | Wall torches about 1 px deeper in the wall; all rails 1/64 block above the ground | render beside `torch.png`; no shadow gap under rails |
| G3 | Fronts: chiseled bookshelf (front side, each of the six books), loom, lit furnaces, barrel, glazed terracotta | renders of every direction beside `chiseled_bookshelf.png` and the game |
| G4 | Blocks drawn as black cubes: golden dandelion, both azaleas, copper grates, frogspawn, turtle and sniffer eggs, candle cakes, pitcher crop, dried ghast, sulfur spike | a test over the game's block table: no full opaque cube whose picture has holes |
| G5a | Pink blocks 1: bamboo, chorus plant and flower, big and small dripleaf (132,861 of 144,918 in big-town) | 0 pink of these names; renders for the user to compare with the game |
| G5b | Pink blocks 2: lanterns, candles, end rod, sea pickle, cocoa, cactus, scaffolding, flower pot, decorated pot | as G5a |
| G5c | Pink blocks 3: the other names (composter, cauldron, lectern, portals, anvils, bell, brewing stand, heads, shulker boxes, lightning rods, ...) | 0 pink in big-town and the test worlds |
| G6 | Large chests on the map and in the isometric view: the pairs are read with the regions | big-town: the same pairs as in 3D; opening a world not slower; caches are made again once |

## After the third trial: H1 to H6 (agreed 2026-12-23, decision 204; done, decisions 205 to 211)

The user's remarks and their causes are in `handoff.md`.

| Task | What | Acceptance |
| --- | --- | --- |
| H1 | Isometric view: panning reaches every block of the world, at any height of its ground | scripted: the last row of the test world in the middle of the view, from all four sides |
| H2 | Pitcher plants stand on the ground | render beside `pitcher plant.png` |
| H3 | Maps in item frames show their picture, turned as in the game | the wall of maps beside the user's game screenshot; opening a preview not slower without maps |
| H4a | Map and isometric view: beds and banners in their colours, heads and shulker boxes turned, plants in pots | the same models as in 3D, compared cell by cell |
| H4b | Map and isometric view: text on signs, items and maps in frames and on shelves | as H4a; the first scan of big-town at most 5% slower |
| H5 | Preview: field of view, saved in the scene | the queue's picture equals the command's with the same angle |
| H6 | Isometric view: a turn is a short motion instead of a jump | frames within 16 ms during the turn; the picture at rest unchanged |

## Missing details: I1 to I5 (agreed 2026-12-23, decisions 212 and 214)

| Task | What | Acceptance |
| --- | --- | --- |
| I1 | The red ring around the head of lit redstone torches, on the floor, on walls, on repeaters and comparators: the red pixels of the torch image that lie outside the stick, one pixel wide in the plane of each side | beside `normal repeater.png` and `piston,redstone_torch (night).png` |
| I2 | Books on lecterns (`hasBook`) and on enchanting tables, in 3D, on the map and in the isometric view | the 9 lecterns with books of big-town2; the user's eye for the shape |
| I3 | Decorated pots: the pictures of their sherds and the neck above the body, in all three views | the pot at 177, 69, 76 and trial chamber pots; big-town2 has 1,864, 403 with pictures |
| I4 | Armor stands on the map and in the isometric view | the same models as in 3D, cell by cell; the first scan of big-town at most 5% slower |
| I5 | Sign text goes on in the next line where it is wider than the sign, as decision 214 says, instead of being cut off. Built first | the same line breaks as in the game on the eight hanging and thirteen wall signs the user photographed in big-town2 |

Left out: maps on shelves. No test world has one, so there is nothing to check it against; it waits for a game screenshot.

## Beside it: J, K and L (started 2026-12-23, decision 215)

| Task | What | Acceptance |
| --- | --- | --- |
| J1 | Aimed rays only at lamps that reach the place (decision 216) | town view at 64 samples: rms at most 0.030 (was 0.069 at night, 0.070 by day), mean within 0.5%, not slower |
| J2 | A noise filter over what is left, with what each pixel shows (colour, direction, distance) as its guide; designed after J1 | set after J1 |
| J3 | The lists of J1 for the isometric view | as J1 |
| K1 | "Hide above" follows the pointer at 2 to 16 blocks per pixel | at most 50 ms per height (was 257 at 4) |
| K2 | The window closes at once; only new icons are written, while the program runs (decision 219) | window gone within 0.2 s of the close request |
| J1c | Lamp lists filled from neighbours and with rays by need (decision 235, prompt `out/prompts/j1c.md`) | rms at most 0.042 at night, 0.043 by day at 64 samples; lists of the big box in 0.6 s |
| K2b | The program ends once its files are written (decision 237, prompt `out/prompts/k2b.md`) | ended within 2 s under full load |
| K3 | Workers wait for the card without holding the window (decision 224), after J1 | a present while a worker waits for a long job takes no longer than without it |
| I6 | Armor stands: trims, mob and dragon heads, held items (prompt `out/prompts/i6.md`) | the stands of big-town2, in all three views |
| S1 | Sky by the time of day: zenith and horizon colours, the glow around a low sun, stars and the moon at night; the same in quick light and path tracing, in Preview and renders | beside game screenshots at noon, sunset and night; no slower |
| S2 | Clouds: a layer of flat blocks at the game's height, lit by the sun, seen in water; a switch | as S1; the ground's light stays the same with the switch off |
| S3 | Fog: the distance fades into the colour of the horizon; a slider, 0 is none | the edge of the box fades; near blocks unchanged |
| L | Release v1.0.0: icon, readme with pictures, version, licence list, zip, cleaned names (decision 220) | after J, K and S |

## Version 1.0.1: updates (decisions 300 and 301)

A patch. The user approves each task; U1 first. The process of a release is in [release.md](release.md).

| Task | What | Acceptance |
| --- | --- | --- |
| U1 | The automated build: checks, the three files, the scan, a draft release; a CI badge in the readme (295) | a run on GitHub, started by the user's push, makes a draft whose three files start here; a wrong tag stops with a clear message; no secret is there for a pull request |
| U2 | Drawing of the new parts of the panel: "Update" and "Download", progress, errors, "What's new", the question about renders | the user's yes; no code before it |
| U3 | The update signature: `xtask` makes the pair of keys and signs an `.msi`; the check in the program; the signing step of the Action | tests: right file passes; changed file, other version, other key, missing or broken line are refused |
| U4 | Self-update in the installed version, "Download" in the portable one | under the test name, on a desktop of its own: installed in the usual and in a chosen folder, portable beside an installed one, no network, download cut off, wrong signature, renders not finished, full disk; the old version still starts after each failure; settings stay |
| U5 | "What's new" in both versions | the notes of 1.0.0 and of a test release as text, lists, bold and links; nothing is fetched before it is opened |
| U6 | The release: version, notes, full test, tag, readme lines | the user publishes; 1.0.0 shows "New version" |

The first real self-update is the one from 1.0.1 to the version after it.

## Version 1.0.2: reading the map (decision 316)

A patch. One task at a time: a short design, the user's go, then the code. Rules for tests and trials: 311 and 312.

| Task | What | Acceptance |
| --- | --- | --- |
| V1 | Version 1.0.2 in `Cargo.toml` as the first commit. The file names that never change went into the second 1.0.1 (317) | the panel says 1.0.2 |
| V2 | Drawing: the grid close, at the zoom where it goes away, over snow, water and the black of missing land, and together with a box; the side column with the switch; the status bar with a long block name and a biome, at 800 x 500 too | the user's yes; no code before it |
| V3 | The biome's name in the status bar | names at known places of the test worlds equal the ids read straight from the world, in every dimension the worlds have; under "Hide above" it is the biome of the block that is shown; nothing for an unknown id; maps saved by 1.0.1 are not drawn again |
| V4 | The chunk grid | lines on multiples of 16, also at negative coordinates; the map without it is the same to the byte as before; "Screenshot" with it on and off; the switch is there after a restart, and settings of 1.0.1 open; moving the map stays as fast as before |
| V6 | "Hide above" says how it is used: handles, two short texts, hints, the "x", "Show all blocks"; "Draw new box for 3D" (323). Before V5 | as the drawing, also at 800 x 500 and scale 2; all lines can be taken at one height; the map itself does not change |
| V5 | The release: notes, full test, tag, readme lines (`release.md`) | the user publishes; an installed 1.0.1 updates itself to 1.0.2 with a click on "Update", and settings and saved maps are still there |

## Version 1.1.0: better light and sky (decisions 327 to 330)

A milestone, built in one go in the night of 2026-12-26 without a go before each task (326). Both renderers must give the same picture; the quick light of the preview follows them.

| Task | What | Acceptance |
| --- | --- | --- |
| M1 | Version 1.1.0; a light of its own for each dimension in the scene, handed to the CPU, the GPU and the quick light | pictures of the overworld by day are the same to the byte as before |
| M2 | Moonlight | the night views of the town and the lake beside the drawing (`out/v7/1-moonlight.png`, B); CPU and GPU agree |
| M3 | Nether and End: even light with darker corners, fog colour of the biome, the End's sky and glow | beside the screenshots; no white or black dots; bedrock, end stone and sky within 5 of 255 of the measured colours in the open |
| M4 | Deep water | beside the screenshot; sand under 6 blocks and gravel under 9 as fitted; shallow water nearly as before |
| M5 | Shadows of the clouds, and clouds from above | the shadow lies where the cloud stands against the sun; off with "Clouds"; no slower than 10% |
| M6 | The window for M3 and M5: no time of day in the Nether and the End, "Purple glow", "Clouds" at every height, fog 96 in a new scene of the Nether | scripts of the window; old scene files open and look as decided |
| M7 | Scenes as files | each state of the drawing, also at 800 x 500; the question in all five places; nothing is written without "Save" |
| M8 | The release: readme pictures, notes, full test, tag, push, draft checked | the user reads the draft and publishes |

## Version 1.2.0: Java worlds (decisions 339 to 346)

A milestone, built in one go after the user agreed to the whole plan (341). Bedrock's pictures stay the same to the byte.

| Task | What | Acceptance |
| --- | --- | --- |
| J1 | Room for a second edition: `project` alone says what belongs to which | 17 Bedrock pictures the same to the byte |
| J2 | Java worlds from 1.13 on are read | counts worked out beforehand for five worlds saved by 1.14.4 to 26.2; no damaged chunk |
| J3 | The files of the installed game, newest version of at least 1.20 | every picture of three versions opens |
| J4 | Normal blocks, water and lava; the command line opens Java worlds | all states of 26.4.1 have a model; light levels as in the game |
| J5 | Shapes the files do not hold | every face within a hair of the measured ones |
| J6, J7 | Colours, names, sky, fog, clouds | values from the game's colour maps; names read well |
| J8 | Signs, banners, pots, frames, maps, paintings, shelves, stands; nothing is cut at its cell | 16 views beside screenshots from the same spots |
| J9 | The window: both editions on the wall, "Java folder", packs per world | as the drawing (339); scripts of the window |
| J10 | Command line, readme, full test, tag, push, draft checked | the user reads the draft, tries it for two minutes and publishes |
