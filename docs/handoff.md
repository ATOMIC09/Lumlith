# Handoff

Read this first in a new session. The rules are in [CLAUDE.md](../CLAUDE.md); they apply to every session.

## State (2026-12-23, second trial done: the user's new remarks are the list G1 to G6, all built; the third trial done: H1 to H6, all built)

- The plan is agreed (decisions 12 to 19): `docs/plan.md` (milestones M0 to M7) and `docs/architecture.md` (crates, data flow, conventions).
- M0 T1 done: Cargo workspace, `deny.toml`, crate `world` (types, `WorldSource`, `SyntheticWorld` for `synthetic:demo`; 12 tests). Decisions 22 to 25.
- M0 T2 done: crate `cli`, binary `lumlith`, `info <world>` (3 integration tests). Decisions 26 and 27. **M0 is complete**; its proof is `lumlith info synthetic:demo`.
- Other files: `CLAUDE.md` (rules), `docs/brief.md`, `docs/decisions.md`, `docs/method.md`, `.claude/agents/coder.md` (Sonnet), `.claude/settings.json` (no attribution lines), `LICENSE` (AGPLv3).
- M1 research done: `docs/research/bedrock-database.md`, `docs/research/bedrock-chunks.md` (checked on the test data). M1 tasks T1 to T7 in `docs/plan.md` agreed by the user (decision 28).
- M1 T1 done: crate `bedrock` with `nbt` (value tree `Tag`, `read_root`, fast `read_block_state`) and `level` (`LevelDat`: storage version, level name). 21 unit tests plus a big-town test (needs `LUMLITH_DATA`). Decision 29.
- M1 T2 done: `bedrock::db` with `varint`, `logfile` (32 KiB block framing), `manifest` (`CURRENT`, live tables, log number, `find_files`) and `table` (`Table::scan`, records with user key, sequence, kind, value). 40 unit tests plus `tests/db_tables.rs`. Decision 30. Fact for T3: the 4-chunks table holds 3,238 records and 0 deletions, so its live log `000228.log` must add 432 records and all 118 deletions (totals in `bedrock-database.md`).
- M1 T3 done: `db::batch` (write batches), `Db::open`, `Db::index()` (parallel, newest wins, deletions hide keys) giving a `KeyIndex` of alive keys with locations, and `Db::value`. `tests/db_merged.rs` checks against a single-threaded oracle. Decision 31. Note: `LUMLITH_DATA` is set on this machine, so debug `cargo test -p bedrock` also runs the data tests (about 50 s).
- M1 T4 done: `bedrock::key` (chunk key parser with the guards), `BedrockWorld` (per-dimension chunk index with record locations, `WorldSource` listing and bounds; `read_chunk` returns `Unsupported` until T5), `lumlith info <folder>`. Decision 32.
- M1 T5 done: `bedrock::subchunk::decode_subchunk`, `BedrockWorld::read_chunk_checked` (and `read_chunk`), `BedrockWorld::for_each_subchunk` (parallel stream of live sub-chunks). Decision 33. Open question: 4-chunks has 1 bedrock cell above local y 4 in a bottom section (big-town has 0); probably placed in the world, not checked.
- M1 T6 done: `bedrock::discover` (worlds folders, `list_worlds`), `bedrock::snapshot` (`snapshot_world`), `lumlith worlds [--worlds-dir]`, `lumlith info <path or folder id> [--worlds-dir] [--snapshot-dir]` with a `source` line. Decision 34. `lumlith worlds` on this machine found 10 worlds (names not recorded here). Not yet tried: `info` on a real game world (it would write a snapshot under `%LOCALAPPDATA%\Lumlith\snapshots`).
- M1 T7 done: `bedrock::census`, `lumlith census <world> [--dim] [--out]`. big-town all dimensions: 1,702,309,383 non-air (layer 0) + 1,016,921 (layer 1), 3,736 states, 1.9 s; second run gives the same table bytes. Decision 35 explains the gap to the trial's 3,629 states. **M1 is complete**: accepted by the user (decision 36); 3,736 states is the big-town reference.
- M2 research done: `docs/research/bedrock-packs.md` (pack stack, `.brarchive` archives, block to texture data; checked on the installed game 1.26.65) and `docs/research/block-families.md` (families ranked by use in big-town). M2 tasks T1 to T12 agreed (decision 37).
- M2 T1 done: `bedrock::packs` (`PackStack::open`, archive reader, game JSON, merges), `lumlith packs [--packs-dir]`. Installed game: 57 packs, 395 archives, 0 errors, 1,352 `blocks.json` entries, 1,367 terrain keys, 64 flipbooks, 2,592 block images. Decision 38. Tests need `LUMLITH_PACKS` (on this machine the game's `resource_packs` folder, path in CLAUDE.md).
- M2 T2 done: `RgbaImage`, `decode_image` (own TGA decoder, `image` for PNG), `PackStack::image`, `read_pack_file`, `lumlith packs --dump <texture>`. All 2,592 block images decode, 0 errors. Decision 39. Research note: texture alpha is not always transparency (grass faces use it as a tint mask), so opacity is set by the family (T4).
- M2 T3 done: new crate `blocks` (`Face`, `Rgb`, `TextureVariant`, `FaceTexture`, `BlockTextures`), `bedrock::blockdata` (`block_textures`, `block_entry`: name to `blocks.json` key by exact, camelCase or alias, faces, terrain variants), `lumlith blocks <world> [--dim] [--packs-dir] [--out]` writing `out/textures-<world>-<dim>.tsv`. big-town: 778 names, 775 resolved, 3 unknown old slab names (149 blocks), 0 missing keys or images. Decision 40.
- M2 T4 done: `blocks::model` (`Material`, `Opacity`, `Medium`, `Tint`, `ModelFace`, `Part`, `Model`, `Family`, `Registry` keyed by one state), `bedrock::models` (family of a name, `build_model` for cube and leaves with `pillar_axis` and cardinal or `direction` turns, fallback model for the rest, `coverage`), `lumlith blocks` also writes `out/blocks-<world>-<dim>.tsv`. big-town: real models 504 states, 96.10% of non-air blocks; 3,231 fallback states. Decision 41. Orientation rules are unchecked until the T5 model sheet.
- M2 T5 done: `blocks::sheet` (`draw_model`, two orthographic views, nearest texel, fixed face shade, placeholder tint colours), the face texture convention in the `ModelFace` doc comment, `lumlith models <world> [--family] [--name] [--limit]` writing `out/models-<f>.png` and `.tsv`. Sheets for cube, leaves, oak_log (3 axes), pumpkin and furnace (4 directions each), grass_block look right. Decision 42. Still to check against game screenshots: that `cardinal_direction` names the side the front faces.
- M2 T6 done: liquids (height from `liquid_depth`, bubble column as water), snow layer, carpet, path, farmland; `Registry::cell` (layer 0 plus layer 1 parts); `census::pairs`; `lumlith blocks` writes `out/pairs-<world>-<dim>.tsv`. big-town: real models 99.71% of non-air blocks; 411 cell pairs (1,016,921 cells), 10 real (the rest have a plant in layer 0, T7). Decision 43. (Fixed in T9: a liquid in both layers gave two water boxes.)
- M2 T7 done: quad parts (`Shape::Box` / `Shape::Quad`, double-sided), `cross`, `crop`, `Model::turned_up`; plant models (CrossPlant, DoublePlant, Crop) with slot and variant rules per name; chains, fire and `small_dripleaf_block` moved to Special. big-town: real models 99.88%; cell pairs 95 real (978,075 of 1,016,921 cells). Decision 44. Sheet limit: both views look along a diagonal, so one plane of a cross is edge-on; T8 turns the views a little.
- M2 T8 done: `bedrock::attach` and `lumlith attach <world> --name <n>` (how often each neighbour of a block is solid; proves side mappings from the data), flat covers (vine, glow lichen, sculk vein, resin clump, leaf litter, petals, wildflowers, lily pad, ladder, redstone wire, trip wire) and rails (straight, sloped, curved), `Tint::DryFoliage`, sheet views turned 20 degrees off the diagonals. big-town: real models 99.97%; pairs 165 real (1,001,709 cells). Decision 45.
- M2 T9 done: neighbour pass (`needs_neighbours`, `context_of`, `blocks::Context`, `Registry::model_in` / `cell_in` keyed by layer 0, layer 1 and context), `Part::boxed_placed` (box faces show the matching part of the image), slabs (bottom, top, double; 3 old stone slab names upgraded), stairs (5 corners, upside-down), liquid full height under the same liquid, one liquid box when both layers are liquid, `lumlith neighbours <world>`. big-town: stored and computed stair corners agree 99.99% (16,475 of 16,477); real models 2,212 states, 99.97%. Decision 46.
- M2 T10 done: fences, panes and bars (stored `minecraft:connection_*` or neighbour rule), walls (stored connections), fence gates (`gate_direction`: Int `direction` or Str `minecraft:cardinal_direction`; open, in wall). big-town: fences agree with stored connections in 99.78% of cells, panes and bars 99.36%; gates have fences or walls across their facing axis (52 to 71%, along it 0 to 6%); real models 2,778 states, 99.99%. Decision 47. (Both T10 faults fixed in T11.)
- M2 T11 done: torches, buttons, pressure plates, levers, tripwire hooks, doors, trapdoors, coral wall fans; every holding side taken from `lumlith attach` tables; fences and gates `Cutout`; pane post sides use the glass texture. big-town: real models 3,202 states, 99.99%; fallback only Special (mixed) and SignBanner: 533 states, 185,665 blocks. Decision 48. Unchecked until M3: which of the two sides a closed door sits on; torch and lever tilt.
- M2 T12 done: `blocks::atlas` (`AtlasBuilder`, `Atlas` with ids, places, mip levels, 4 px edge borders), `bedrock::atlas` (collects every face image of the registry's models, strips cut to their first flipbook frame), `lumlith blocks` prints the atlas and the M2 proof line and writes `out/atlas-<world>-<dim>.png` and `out/fallback-<world>-<dim>.tsv`. big-town: atlas 512 x 1024, 610 textures, 5 mip levels, 0 missing textures; fallback 533 states (428 Special, 105 SignBanner), 185,665 blocks, 0.01%. Decision 49. **M2 is complete and accepted by the user (decision 50).** Note for later families: models built from neighbour contexts are not walked for the atlas; today they use the same images as their context-0 forms.
- M3 research done: `docs/research/m3-tracer.md` (trial facts, the six named 4-chunks screenshots with their cameras, open M2 checks as acceptance checks, design of `scene` and `trace`). M3 tasks T1 to T13 proposed in `plan.md`, waiting for the user's go. The numeric biome id table is deferred to M4 (decision 51). Open: optional extra screenshots. 4-chunks still has 61 fallback states (601 blocks: pistons, observers, dispensers, hoppers, repeaters, comparators, beds, a sign), handled in T3 to T5.
- M3 plan agreed (decision 52). M3 T1 done: crate `scene` (render box, 8 x 8 x 8 bricks of `u16` scene ids, `CellRules`/`CellModels`, checksum), `bedrock::scene_cells`, `lumlith scene <world> --box <dim> x0 y0 z0 x1 y1 z1 [--probe x,y,z]` (max exclusive). 4-chunks box `-128 -64 -128 240 -16 352`: 394,024 non-air cells, checksum `8b5611a2771db431`; big-town 512 box: 68 KB per chunk, 0.6 s. Decision 53.
- M3 T2 done: crate `trace` (camera, walk, albedo), `blocks::surface`, `lumlith render`. Views a to f render at 24 to 38 million samples per second, same bytes for any thread count. Game FOV 90 = our vertical FOV 104 (screenshot aligned on its crosshair); fitted pitches b 57, d 26, f 45 (decision 54). Magenta = 4-chunks fallback cubes (T3 to T5).
- Views a and c fitted by a search (decision 55): a eye 51.7 -56.48 77.1, yaw 175.25, pitch 19.75; c eye 18.3 -51.53 209.1, yaw 180.5, pitch 40.5 (FOV 104). b, d, f keep block-centre eyes (b looks rough); e not fitted.
- M3 T3 done: families `Piston`, `FacingCube`, `Hopper`; `turn_model` (general box turn); extended piston base from the neighbour context; `lumlith neighbours` pistons table proves the piston `facing_direction` table on big-town (all six values). 4-chunks fallback 30 states / 213 blocks (beds, sign, repeaters, comparators); views a, b, c magenta 3,624 / 38,674 / 52,295. Decision 56.
- View b and d cameras refitted (decision 57): b eye 33.6 -55.98 208.5, yaw 179.5, pitch 60.75; d eye -1.9 -58.23 102.6, yaw 188, pitch 28.
- M3 T4 done with two review faults (decision 58): repeaters, comparators, wall torch and lever tilts; 4-chunks fallback 5 states / 56 blocks (beds, sign). Faults: gate `cardinal_direction` is the input side (flip `GATE_OUTPUT_OPPOSITE`); floor lever axis swapped (`up_north_south` swings along x, off leans west).
- M3 T4b done (decision 59): gate output opposite `cardinal_direction`; floor levers `*_north_south` swing along x. Comparator, repeaters and floor lever match the screenshots. Unproven: `up_east_west` and ceiling lever leans.
- M3 T5 done (decision 60): beds, chests, standing, wall and hanging signs from entity textures. 4-chunks and test-world fallback 0; views a to f 0 magenta in albedo. Gaps: bed colour and double chests need block entities; sign text later. View e fitted; view f not yet.
- M3 T6 done (decision 61): `lumlith biomes` (numeric ids from `Data3D`), `lumlith tints` (per-biome colours from the game). Small worlds: one id (1, plains); big-town 58 ids. Plains grass #92bc59.
- **Pack tests had been skipping** (decision 62): set `LUMLITH_PACKS` to the game's `resource_packs` folder for every test run. The 4 stale pins were fixed in T6b (decision 63); the full suite passes with both variables set.
- M3 T7 done (decision 64): `lumlith render --biome <name>` (default plains) tints grass, leaves and water from the game's data; grass patches within 2.3 of the screenshots in views a, d, e.
- M3 T8 done with one review finding (decision 65): `--mode path` (sun, sky, shadows, bounces), 11.5 M samples/s on the benchmark. Blue sky light tints top faces (red 4 to 8 low) and vertical faces; T8b makes the sky light neutral. View f fitted.
- M3 T8b done (decision 66): sky light neutral; lit grass patches within about 7 of the screenshots.
- Redstone wire wrong (decision 67): straight pieces turned 90 degrees, corners, T joins and `up` pieces drawn as full crosses. Fixed in T8c (decision 68): matches views b and c.
- M3 T9 done (decision 69): `--tone shoulder|none`, `--bits 16`, `--exr`; new dependency `exr` (BSD-3-Clause) and 12 crates under it (all MIT, Apache-2.0, BSD or Zlib).
- M3 T10 done (decision 70): emitters from our light table, seen and cast brightness, night (`--time 18000`). Night view of test-blocks5 fitted (eye 40.6 -12 331, yaw 180, pitch 90, FOV 40). Open: night ambient (moon), fallback emitters (lanterns, campfires, candles, beacon, end rod).
- M3 T11 done (decision 71): aimed emitter rays with balance weighting; same mean, less noise near lights; 9.8 M samples/s.
- Observer arrows fixed in T11b (decision 73); the observer at 45 -54 72 is still unexplained (low priority).
- Pool cameras fitted (decision 74): the pool screenshots are crops shot at a narrower FOV (horizontal 126 over 2560 px). Side: eye 69.95 -52.8 188.375, yaw 179, pitch 38.4, `--fov 118.9 --hfov --size 2212x714`. Top: eye 72.875 -46.5 174.438, yaw 180.75, pitch 90, `--fov 126 --hfov --size 2560x1400`, then crop (464, 64) 1364 x 1256. T12 split: water corner heights are T12b.
- M3 T12 done (decision 75): see-through coverage (water 0.65 from the biome, stained glass, ice, slime, honey), same-medium and same-block faces skipped, `see_through_pixels`. The pool floor shows through; flat stepped water tops still show a grid of dark sides (T12b).
- M3 T12b done (decision 76): sloped water tops from our own corner rule (context `u32` per layer, scene key `u128`, `Shape::Liquid`). The pool's step grid is gone. Open: corners next to falling water rise to full height, which may not match the game's flatter cascade.
- M3 T12c done (decision 77): `--water-rule shared|own-weighted|tilt|no-raise` for comparison; own-weighted and tilt rejected by the screenshots (steps across open water); shared and no-raise differ only beside falling water, where neither matches the game's ramps. Waiting for the user's choice.
- M3 T12d done (decision 78): `shared-air` and `no-raise-air` (air around a corner counts as level 0). shared-air is the closest to the game (ramps at the corner cascades); waiting for the user's choice.
- M3 T12e done (decision 79): shared-air is the one water rule; sloped tops show the flowing image pointing downhill. Open: the game's streaks are about twice as large.
- M3 T12f done (decision 80): flowing streaks at the game's size. **T12 is complete.** Open: water colour, flatter corner sheets in the game, lighting patches beside the falls.
- M3 T13 done (decision 81): Fresnel mirror on water, stained glass and ice, Snell refraction into water, path mode only. Limits: clear glass centres do not reflect; no exit refraction.
- M3 proof made (decision 82): nine path renders, 0 magenta, beside the screenshots; benchmark 8.7 to 8.9 M samples/s (20 threads). Waiting for the user's acceptance of M3.
- M3 T13b done (decision 83): quads read the same texel from both sides; the black squares under redstone wire are gone. Redstone still differs: powered wire colour (game orange-red), holes in junction blobs.
- M3 T13c done (decision 84): redstone wire colour fitted to measurements of the game (powered wire orange-red); the junction holes match the game.
- **M3 is complete and accepted by the user (decision 85).**
- A stray uncommitted duplicate of `read_archive_files` in `crates/bedrock/src/packs.rs` was stashed at the start of T12 (`git stash list`); the user decides whether to drop it.
- M4 research done: `docs/research/m4-map.md`; tasks M4 T1 to T9 proposed in `docs/plan.md` (decision 86), awaiting the user's go. Open for the user: the biome id table (options A, B, C in the research; A recommended).
- M4 T1 done (decision 88): orthographic camera, `render --ortho`.
- M4 T2 done (decision 89): top-down icons, `lumlith icons`.
- M4 T3 done (decision 90): crate `map`, column scan, `lumlith columns`.
- M4 T4 done (decision 91): region cache, `lumlith map` flat colour, whole big-town overworld 1.9 s from the cache.
- M4 T5 done (decision 92): textured map at 1 to 16 pixels per block; 99.9% of pixels equal to the 3D top view on 4-chunks.
- M4 T6 done (decision 93): `lumlith map-check`; outside tilted plants every compared column is identical to the 3D top view.
- M4 T7 done (decision 95): `map --shade` (slope, shadows, water by depth); whole overworld shaded in 2.9 s from the cache. Candidate later task: model the fallback blocks listed in decision 95.
- M4 T8a done (decision 96): biome id names, biome per map column (cache format 3), `map --biome-colours`.
- M4 T8b done (decision 97): tracer biome tint per column (`render` without `--biome`).
- M4 T8c done (decision 98): map tint per column, map-check 0 off outside tilted plants.
- M4 T9 done (decision 99): nether under the roof, `--top <y>` height cut. All M4 tasks done; the proof run follows.
- **M4 is complete, awaiting the user's acceptance (decision 100)**: whole big-town overworld map shaded and tinted per column, 36 s cold, 7.6 s from a 15.5 MB cache, map-check 1 off column in 11.1 million (tilted plants apart). Open for the user: model the fallback blocks (decision 95); speed (split icon cache); empty chunks drawn sky-coloured.
- M4 review (decision 101): speed items moved to M5; M4 T10 (`map --empty`, default black) proposed, waiting for the user's confirmation and go; magenta fallback shapes deferred until the user attaches screenshots (list in decision 101; trial screenshots already cover sculk sensor, campfires, fire, spawners, vault).
- M5 research done (decision 102): `docs/research/m5-gpu.md`; tasks M5 T1 to T9 proposed in `docs/plan.md`, awaiting the user's go. Open for the user: the albedo bar.
- M4 T10 done (decision 104): `map --empty black|transparent|grey`, default black. **M4 is accepted (decision 103).**
- Run mode (decision 103): M5 T1 to T9 without stops between tasks, then an M6 start prompt; at most two follow-ups per missed bar, then stop and ask.
- M5 T1 done (decision 105): crate `gpu`, `lumlith gpu-info`, `gpu-test` (GPU bytes equal the CPU's on the RTX 3070 and the Intel UHD 770).
- M5 T2 done (decision 106): `trace::pack`, `scene --words`; big-town 1024 box fits the default limits.
- M5 T3a done (decision 107): GPU albedo first hit, `render --gpu --compare`, off at most 0.0355% on views a to e.
- M5 T3b done (decision 108): GPU albedo with see-through surfaces and column tints, all views within 0.05%. T4a and T4b joined as T4.
- M5 T4 done (decision 109): GPU path tracing, mean within 0.02% of the CPU, 58 to 88 M samples/s (CPU 9.9 M).
- M5 T5 done (decision 110): GPU aimed emitter rays; night noise as low as the CPU's; 81 M samples/s on view b.
- M5 T6 done (decision 111): icon cache and single region reads; warm whole map 4.1 s (was 8.2 s).
- M5 T7 done (decision 112): GPU map flat and textured with one tint, byte-identical to the CPU.
- M5 T8 done (decision 113): GPU map shading, byte-identical; one region loader for CPU and GPU.
- M5 T9 done (decision 114): GPU map tint per column, byte-identical.
- **M5 is complete, awaiting the user's acceptance (decision 115)**: GPU path mean within 0.007% of the CPU on seven views, 80 M samples/s on view b (CPU 10.7 M); whole overworld map on the GPU 0 pixels off, draw 0.13 s. The run of decision 103 (no stops) ends here.
- M6 research done (decisions 116 to 119): `docs/research/m6-app.md`; tasks M6 T1 to T13 proposed in `docs/plan.md`, **the go comes with the start prompt below**. Speed correction: in big-town the GPU is only 1.3 to 1.6 times the CPU (decision 117); the cause is not proven.
- **M5 is accepted by the user (decision 120).** The app uses the system font.
- M6 T1 done (decisions 121 to 124): the user picked look A; `docs/design.md` holds its colours, sizes, spacing and the reason for each part. Mockups: `out/m6-mockups/a1.png` to `a3.png` (not committed; `src/gen.py` makes them).
- M6 T2 done (decision 125): `gpu` on `wgpu` 30.0.2, five images byte-identical, 503 tests pass. The check script `out/m6t2/images.sh <exe> <out dir>` makes the five images in about 20 s; `out/m6t2/base.sums` holds the sums (not committed).
- M6 T3 done (decision 126): the town is slow mainly because of the loop counter `wgpu` adds to every shader loop; `render --bench counts|times|variants` measures it.
- M6 T3b done (decision 128): the tracing shaders run without it; town renders 1.9 to 2.0 times faster (11.4 to 11.8 M samples/s, CPU 5.7 M), images byte-identical on both GPUs. A new loop in `walk.wgsl`, `path.wgsl` or `albedo.wgsl` needs a `// Ends:` note above it that is true, or the card can hang.
- M6 T6 done (decision 137): `gpu::PathSession` adds samples in batches of some rows, so the window can stay smooth; sums bit-identical however the batches are cut, longest timed batch 16.8 ms in the town. A shader change must keep the first lines of `main` in `path.wgsl` (`row0`), which the bench variants match.
- M6 T7 done (decisions 138 and 139): map tiles of 512 x 512 pixels that line up with the regions, painted one region at a time (`gpu::MapPainter`), loaded in short steps and kept in a cache of 256 (`project::MapTiles`). `map --gpu --tiles` writes the same bytes as `map --gpu`. For T9: a step takes up to 0.3 s warm, and the first look at a part of a world is slow (about 0.3 s per region scanned).
- M6 T8 done (decisions 140 to 144): `lumlith-app`, the window. A wall of the worlds' own pictures (the user found the mockup's list too plain); a world opens by click, Enter, a dropped folder or the command line; errors stand on the picture. Start it with `cargo run --release -p gui`; `--script <file>` drives it (steps in `--help`).
- M6 T9 done (decisions 145 to 149): the map of an opened world: drag to pan, wheel to zoom, dimension, height cut on a scale that shows where the tops of the view lie, X Y Z under the pointer, length bar. 0 pixels off against `lumlith map` in 14 views; frames 95% within 3.3 ms. Map caches: `%LOCALAPPDATA%\Lumlith\maps`.
- M6 T10 done (decisions 150 and 151): "Draw box" on the map, handles, grip, box top and bottom on the height scale, "Save scene". The saved scene renders with `lumlith render --scene`.
- **M6 T11 to T13 and the proof are done** (decisions 153, 156 to 159): tab Preview (fly, time of day, samples), render queue, a lost graphics card opens the window again, all display scales, keyboard. The proof: 0 of 2,073,600 pixels different between the queue's picture and `lumlith render --scene`. 759 tests, 0 failed. Waiting for the user's trial.
- S1 done (decision 154): the first look at a town view takes 2.7 s instead of 10.5 s, a render box of 1024 x 1024 loads in 4.7 s instead of 8.1 s.
- In a window process single pixels can differ from the command in the last digit (decision 159): compare by counting pixels, not with `cmp`, when long window renders are checked.
- Not proven for M6: a real driver reset, a real mouse, touchpad and keyboard, real drag and drop from the desktop, a world really open in the game, saving into the real documents folder, `Open` starting the system's viewer, Linux and macOS.
- M7 is done (decisions 155, 160 to 165): the tab Isometric, the whole world from four sides, path traced, moved like the map; the quick light in the preview; a fault in the GPU walk mended that had spoiled up to 2% of the pixels of every GPU picture.
- Open for the user, decided on the real app: the length bar in place of the zoom text, and the zoom and place a world opens at (now 1 pixel per block at the spawn point).
- The remote `origin` is set; the user pushes.

## Night run (approved by the user 2026-12-23, starts after the compaction)

The user wants more than one milestone done in one night, in two usage windows of 5 hours. Order: M6 T11, T12, T13, M6 proof, S1, then M7 from T1 on (`plan.md`). **The user approved this plan** ("I approved this plan", 2026-12-23) after reading it in full: that is the go for the whole list, without stops between tasks and with M7 before M6 is accepted. Do not ask for a go again. First step after the compaction: set the timer, then M6 T11a.

- Every task as before: small coder tasks, own review, checks repeated by the main session, screenshots looked at, full test suite, manifests, decisions, handoff, commit; `main` moves only to finished, tested work. Never push.
- A bar missed after two follow-ups: write down the evidence, go on with the next task that does not depend on it.
- Stop everything: a world copy has changed, less than 8 GB of disk are free, a library has a licence problem, a step cannot be undone.
- Ask nothing during the night; decide by `design.md` and the brief, and log it as "decided for the user, open to change". The machine is free, also the graphics card and windows on the screen.
- Delete only files made in the run. Builds: `cargo clean` in worktrees no longer used.
- The usage limit may end a turn: set a timer in the session that goes on with this list. After each task the state here must be enough to go on from.
- In the morning one report: pictures, numbers, what is not proven, decisions made for the user, a list to try in 5 minutes.
- The session works in `.claude/worktrees/agent-a3103e66df79f6562`; `main` is moved with `git -C ../../.. merge --ff-only <branch>`. Test scripts: `out/m6t9`, `out/m6t10` there and in the main folder.
- Build folders of `cr-base`, of the temporary coder worktree and of the trial repository were deleted on 2026-12-23 with the user's yes; pictures and sources stay.

## Next task

**Next session, start here (written 2026-12-25): build version 1.0.2.** Its plan is agreed: decision 316, tasks V1 to V5 at the end of [plan.md](plan.md). 1.0.1 is built and published, for the second time, below.

**The first 1.0.1** (2026-12-25, its tag was on `13a0d8e`; deleted, see below). Checked without signing in: "latest" is 1.0.1, the installer downloads, `check-update` takes it with the public text ("Lumlith would install this as version 1.0.1"), the licence links open, the published window shows the published text under "What's new", and the user's installed 1.0.0 shows "New version". Scan: installer 0 of 62, command line 0 of 70, window 1 of 69, Microsoft `Trojan:Win32/Wacatac.B!ml`; published all the same by the new rule (314).

**The second 1.0.1 is published as the latest release (2026-12-25, 317, 318), tag `v1.0.1` on `2aa67cb`.** Its files have names that never change, and "Update" asks for `lumlith-setup-windows-x64.msi`.
- Before: the update for real under the name `LumlithTest`, from 1.0.1 to 1.0.2, six cases (good, chosen folder, cut, changed file, 404, portable), all right; the installer was asked for under its fixed name. Logs and pictures in `out/v1/up/e2e/runs`.
- The release run: all seven jobs green, 13 minutes. Scan 0 of 63, 69 and 70, so the explaining sentence of 318 has not been seen in a real release yet. Defender here found nothing.
- After: the published files have the checksums of the checked draft; `check-update` takes the public text and refuses one changed byte; the three links of the readme lead to the three files; "What's new" shows the public text (seen in a test build that was given GitHub's answer: a window that runs a script does not ask GitHub, `about/page.rs`); the user installed it before publishing, and the program installed there is the new build (same checksum).
- The text of the first 1.0.1 is saved in `out/release/1.0.1-first/release-text.md`.

**A release commit is tested once (319):** built, `983d1b9`, only `checks.yml`; seven cases against small local repositories (`out/r1/cases.sh`). The first half is proven on GitHub: the push of `d49b116`, without a tag, looked for one in 5 s and then ran all tests. Still to be seen: the tag of 1.0.2 has to run them once, with all jobs of the release run at work.

**1.0.2 has begun.**
- V1 is done: `488cde9`, only the 13 crates of the workspace moved; the panel says "Version 1.0.2".
- V2, the drawing, is approved (320): `design-20-chunk-grid.png` and `design-21-chunk-grid-details.png` in `out/v1-mockups`, made from real pictures of the window by `out/v2/sheets.py`; the pictures `p1` to `p16`, `town`, `far` and `small` there are the map without a grid, to compare with.
- V4a, the grid in the window, is done: `fb26de1` (`chunk_grid.rs`, `switch::grid_row`, `/map/chunk_grid` in the settings). Checked with `out/v4/compare.py` on the big test world: without the grid the map is the same as in 1.0.1 to the byte at five zoom levels; with it the lines lie where the drawing has them, only crossings are blended twice; dragging needs 0.7 instead of 0.6 ms of work a frame; hint, 800 x 500 with a box and scale 2 looked at.
- V4b, the lines in "Screenshot", is done: `53beca1` (`chunk_grid::lines` decides for window and file, `MapView::resting`). Checked with real files (`out/v4/saved`): with the grid the file equals the window in every pixel at two zoom levels; without it, it is the same file as from 1.0.1; the box stays out; the switch is still on after a restart. **V4 is finished.**
- V3a, the names, is done: `5158df4` (`bedrock::shown_names`, functions `block` and `biome`), from the approved list `docs/names.md` (321). Checked with a program of its own (`out/v3/check`) against the list and all 1,560 block ids of the game: none wrong, 1,420 keep the words of their id, all 87 biomes named.
- V3b, the biome in the status bar, is done: `cebbd91` (`project::Column`, `block_name::Named`). Checked with `out/v6/points.py`: at 160 random places of the big test world (Overworld, the same hidden above 40, Nether, End) the window says the biome that `lumlith columns --probe` prints; a wrong name put in on purpose is noticed. The isometric bar shows the block only. **V3 is finished.** A hidden window draws about 9 frames a second, so 160 places take 2.5 minutes.
- V6, the last addition to 1.0.2 (323): "Hide above" says how it is used, "Draw new box for 3D". The drawing is approved: `out/v1-mockups/design-22-hide-above.png`, made by `out/v6/sheet.py`; the pictures `open`, `cut`, `boxcut`, `menu`, `smallcut` in `out/v6` are the window before. In two tasks. V6a is done: `094079f` (`column/handles.rs`): handles, the "x", "Show all blocks", "Draw new box for 3D"; tried in real windows (`out/v6/h1.txt`, `x1.txt` to `x3.txt`, pictures beside them): with all lines at one height the left handle moves "Hide above", the "x" and the right click bring all blocks back, 800 x 500 points at scale 1.5 looked at. V6b is done: `28e6579`, `47f0b11` (`column/notes.rs`): the two texts, the hints; shares below 10% with one decimal, because most bars are under 1%; a hint leaves label and field of "Hide above" free. Looked at in all three dimensions, the isometric view and 800 x 500: `out/v6/hide-above-real.png`. **V6 is finished, and with it all features of 1.0.2.** The readme has its line and a new picture of the map window.
- V5: **the full test of 1.0.2 is done** on `7abeca9` (the only one for this version, 311): 1,358 tests in 58 programs, none failed, none skipped for a missing world, pack or card; the 9 marked `ignore` only measure times or stress the card. Format, clippy, licences and the licence list are clean, all 11 world manifests right before and after. `out/v5/run.py` runs it: programs that use the card one after another, the others four at a time; 24 minutes, nearly all of it the card's row. The tag `v1.0.2` is on `c6d1fae` and pushed. The release run was green in 10 minutes and the tests ran once, so 319 is proven. The draft is checked: checksums, update signature (a changed byte is refused), Defender, no private paths, its window started with the new features. One alarm, APEX on the window: 324. **1.0.2 is published as "Latest"** (2026-12-26), its text and files are those that were checked. **The first real update from GitHub worked:** the user clicked "Update" in the installed 1.0.1; the installed program is now byte for byte the one of the release. With it 1.0.2 is finished. **Next:** nothing is begun. The application for free signing waits until Lumlith is better known (325). The next version, 1.1.0, is being decided with the user from the private list `out/features.md` (303), entry "1.1.0, being decided", with the answers so far. The design is approved (327 to 330) and the night build began on 2026-12-26 at 02:10: tasks M1 to M8 in `plan.md`, in one go up to the draft release; for this version only, the main session pushes `main` and the tag once (326). Reference pictures: `out/v7/` (screenshots of the game in `game/`, not for git). Two lanes: the renderer (M1 to M5) on `main`; scenes as files (M7) in the worktree `.claude/worktrees/scenes`, branch `scenes`; M6 after they are joined. The designs of the tasks still to come, with all numbers, are in `out/prompts/v11-notes.md`. **All features of 1.1.0 are built and checked on `main`** (last code commit `97c67d3`). The full test is done on `97ed85c` (the only one for this version, 311): 1,419 tests in 58 programs, none failed, none skipped, 9 marked `ignore`; format, clippy, dependencies and the licence list are clean, all 11 world manifests right before and after; 17 minutes. **The tag `v1.1.0` is on `e2ec977` and pushed (the one allowed push, 326, is used; the rule for it is gone).** The release run was green in 13 minutes. The draft is checked: checksums, update signature (a changed byte and a wrong version are refused), VirusTotal 0 alarms in all three files, Defender, no private words, its window started and driven. **Next: the user reads the draft and publishes it.** One known flaw, not fixed: a new box keeps the fog of the scene before it (329); where that fog is shorter than the distance the box is first seen from, nothing but fog is seen, most of all with a fog brought along into the End. Proposal for 1.1.1: a new box in another dimension takes that dimension's usual fog. **Decided afterwards (333):** the user publishes 1.1.0 as it is; 1.1.1 gets one switch "Clouds" for every height, which never changes by itself, and the usual fog for a new box in another dimension. **1.1.0 is published as "Latest"** (2026-12-26). **1.1.1 is begun:** the switch "Clouds" is done and checked in the window (`8e92b29`). Fog: the user could not find the chunks of a new Nether box. Reproduced in the window of the release: the usual 96 blocks of fog count from the edge of the box, so in a box drawn wider than its chunks the empty part in front of them already is all fog. The usual fog of the dimension (333) does not help there. Fixed (334): every new box starts with fog off (`2bfa12a`), and in the Nether the slider has a mark at 96 with the hint "In the game: 96 blocks" (`c9c6a6f`); all checked in the window, pictures in `out/v8/`. **Next:** the two small features of 1.1.1, saving the whole map from the window and the Help menu: both designs are approved (335, 336) and the user lets the main session do all of 1.1.1 up to a checked draft, in one go. What is left, step by step: `out/prompts/v111-notes.md`. Tasks: `v111-4-mapsave.md` (sizes and job, running), then the menu and the note, then the help panel, then the full test, version and release text. **For 1.1.1 the user allows one push of `main` with the tag `v1.1.1`** (2026-12-26), when everything is tested and there is no problem; the user publishes. The rest of 1.1.1 is in `out/features.md`. **All of 1.1.1 is built and checked on `main`** (last code commit `8438dd2`, version `659f99e`; decisions 333 to 338). The full test is done on `f193c54` (the only one for this version, 311): 1,453 tests in 58 programs, none failed, none passed over, 10 marked `ignore`; format, clippy, dependencies and the licence list are clean, all 11 world manifests right before and after; 16 minutes. The tag `v1.1.1` is on the commit of this line; the one push the user allowed for 1.1.1 is used for it. The release run was green in about 13 minutes. The draft is checked: checksums, update signature (a changed byte and a wrong version are refused), VirusTotal 0 alarms in all three files, Defender, no private words, its window started and driven (a map saved, the help panel, a new Nether box without fog). **1.1.1 is published as "Latest"** (2026-12-26), after the user's own test; its files and text are those that were checked, and `check-update` takes the public text. **1.2.0, Java worlds, is being built** by the plan the user agreed to (341): J1 to J10, one push of `main` with `v1.2.0` at the end. Notes, facts and task prompts: `out/prompts/v12-*.md` (private). Checks: `python -I out/v12/same.py <name> <exe>` draws 17 Bedrock pictures in 40 s, which must be the same to the byte as those of `e18624c`; `python -I out/v12/java.py <name> <exe>` draws Java worlds beside the game's screenshots. Done: J1, the edition is asked in `project::edition` only (`28663af`, `e809428`, `0bc3588`), 17 of 17 pictures the same; J2, crate `java` reads worlds from 1.13 on (`844d845`), five worlds with 0 damaged chunks, 35,196 chunks in 2.6 s; J3, the newest installed release of 1.20 or later is read (`a50e756`); the rule of water and lava is shared in `blocks::liquid` (`fc34f92`). In work, each in a worktree under `.claude/worktrees`: `j4a` block models, `j6` colours, names, sky, `j8a` what signs, banners, frames and stands carry. Next: J4c joins them in `project` and the command line (first picture), J5 blocks without boxes, J8b their drawing, J9 the window. Test data beside the Bedrock worlds, each with a manifest: `java-1144`, `java-1165`, `java-world` (1.21.5), `java-part` (1.21.4 and 1.21.5), `java-test` (26.2, the test place), `java-shots` (16 screenshots of it).

**What a session for 1.0.2 has to know:**
- First commit: the version in `Cargo.toml` (`release.md`, "Version and tag"), so that no build of new code calls itself 1.0.1. The coder does it.
- The free hand of 308 was for 1.0.1 only: again one task at a time, a short design first, then wait for the user's go. New parts of the window are shown as a drawing before any code.
- Tests (311, 312): after a task the tests of the crates it changed; one full test when all tasks are done, and tell the user before it starts; one run on GitHub and one test of 2 minutes by the user. No trial tag, unless the release run, its keys or the making of the installer change.
- The way to the release: `release.md`. The tag's message is the text of the notes, made with `--cleanup=verbatim`, or the headings are lost. `git push origin :refs/tags/<tag>` deletes a tag on GitHub only; `git tag -d <tag>` deletes it here.
- **1.0.2 is the first real self-update** (1.0.1 to 1.0.2). A draft is not seen by the look for updates, so it can only be tried once 1.0.2 is published: the user, with 1.0.1 installed, clicks "Update". Until now it ran only against a server on this computer, under the name `LumlithTest`.
- These stay as they are (298 to 303): nothing is downloaded or installed before a click on "Update"; no pop-up; "Update" only in the installed version, "Download" in the portable one; the Action makes a draft and the user publishes; unfinished renders are asked about first.
- Changing the self-update: `out/try-update/build.sh` makes both test versions, `e2e.py` and `server.py` beside it run the cases (git-ignored; the head of `build.sh` says how). `build.sh` takes about 6 minutes, the six cases of the second 1.0.1 about 2.
- Not proven for 1.0.1: an update that ends while the window is minimized; the question about renders with real unfinished ones; a full disk (only a unit test).
- The user pushes rarely, with a release (322): do not ask for a push in between.
- The user's part is always: pushing, keys, publishing. `gh` is for reading only.
- For V3: the maps already hold a biome id per column, at its highest block (`RegionColumns::biomes` in `map/src/scan.rs`, saved with the map in `cache.rs`; `cuts.rs` reads them under a height cut); `bedrock::biome_names::biome_name` gives the name. The question for the block's name is `NameAsk` in `gui/src/map_worker.rs`, its words are in `block_name.rs`. `name_fits` in `status.rs` leaves out a name that is too long for the bar: with a biome, the biome should go first (for the drawing).
- For V4: the switches are in `gui/src/light.rs`, what is remembered in `saving.rs` and `project/src/settings.rs` (group `map`); "Screenshot" is `map_screen/picture.rs`.
- The session that planned 1.0.2 also builds it (the user's choice, 2026-12-25). Later versions stand only in `out/features.md`, which is private (303): nothing of it goes into the repository. They are not discussed before 1.0.2 is out.

**Open beside 1.0.2, not begun:** the application for the free signing of the programs, which waits (325). Tidying up old worktrees and branches, with the user's yes to a list.

### How 1.0.1 was built

1.0.1 holds three things: the automated build, self-update and "What's new".

**State of U1 (2026-12-25, decision 304 has the design):**
- U1a is done and pushed: `.github/workflows/checks.yml`, `.github/count-tests.py`, `rust-toolchain.toml` (1.99.1), version 1.0.1, the badge in the readme. The first run on GitHub (`a841aa4`) is green, 5 min 25 s from nothing, no cache: clippy 73 s, building the tests 84 s, running them 140 s; the count is the same as here. The main session may read runs with `gh` (the user's word); it still changes nothing on GitHub.
- U1b is done and tried on GitHub (decisions 304, 305, `release.md`): the tag `v1.0.1-try1` made a draft with the three files in about 12 minutes (checks 10, build 5.5 beside them, scan 2), `v9.9.9` was refused at the first step. Text, checksums and debug files of the draft are right, "latest" is still 1.0.0, the key is there for tags `v*` only.
- **The scan of the trial: installer 0 of 61, command line 0 of 70, window 1 of 68, Microsoft with `Trojan:Win32/Wacatac.B!ml`, a guess by machine learning as with 1.0.0.** Count on it for the real 1.0.1: the draft then waits until Microsoft has cleared the file (text in `out/release/microsoft-report.txt`).
- U1 is finished: the user tried the files of the draft and deleted it with both trial tags.
- U2 is done: the drawing is approved (decision 306, `design.md`).
- **The user lets the main session go on to the end of 1.0.1 without asking before each task (308);** pushing, keys and publishing are theirs.
- U3 is done (307): crate `crates/update`, `release.py sign`, the job `sign`, `xtask check-update`.
- The key is there (`8f3189d4`): the public half in `crates/update/update-key.pem`, the private one as the secret `UPDATE_KEY` of the environment `release`, the backup with the user.
- U4a is done: `crates/gui/src/self_update` (download into memory, check, store beside a copy of the program, `--apply-update`: `msiexec /i ... /qb-!`, start again with `--updated` or `--update-failed`). The cargo feature `try-update` makes a build that takes server, name, data folder, key and a script from `LUMLITH_TRY_...`; a release has none of it.
- U4b is done: the line with "Update" or "Download", the question, the box, the texts after a failure and after the restart (`about/release.rs`, `update_box.rs`, `app/updating.rs`); pictures in `out/u4`.
- U5 is done: `about/notes.rs` (reads the text), `about/fetch.rs`, `about/page.rs`; pictures in `out/u5`.
- The way of an update was tried for real under the name `LumlithTest`: see the task log. Its scripts are in `out/try-update`, git-ignored.
- **The full test of 1.0.1 is done** on `658134e` (the only one for this version, 311): 1,322 tests of 58 groups, none failed, none skipped; all 11 world manifests; licences. The graphics loop, `map-check` and `iso-check` are left out, as nothing they check changed since 1.0.0.
- The update for real, under the name `LumlithTest`, on `5f38740`: good, chosen folder and data folder with spaces, cut, silent, 404, one byte changed, other key, no line, damaged installer, cancelled, no server. In every case the right version starts again, the settings stay, nothing is left behind. Six cases ran again on the final code (`9f13b7e`), logs and pictures looked at: good without a shortcut on the desktop, chosen folder with one, cut, changed file, portable beside an installed one, "What's new": all right. Again with `out/try-update`: build both versions with `LUMLITH_SOURCE` set, or the window knows no address and shows no update.
- The trial `v1.0.1-try2` ran on GitHub, all green, 21 minutes. `check-update` with the built-in key takes its installer and text, so the job `sign` is proven. Scan 0 of 63, 69 and 67. The user started its window and opened a world; draft and tag are deleted. A trial installer is only opened and cancelled: Windows takes two builds of one version for the same product.

- What and why: decisions 299 to 303. Tasks U1 to U6 with their acceptance: the end of [plan.md](plan.md). The process: [release.md](release.md). Older ones that matter: 274, 277, 279, 282, 286, 288, 291, 295, 298.
- What exists: `gui/src/newer.rs` asks `releases/latest` and takes only the number; `gui/src/about.rs` holds the label, the panel and the row that opens the release page; `gui/src/close_ask.rs` the question about renders; `gui/src/uninstall.rs` starts Windows' installer; `xtask/src/release.rs` and `xtask/src/setup/` build the three files (`OPEN_AT_END` is on; the package replaces older versions and refuses to go back).
- Without packs, worlds and a card, as on GitHub, 1,099 of the 1,260 tests really run; 161 skip (33 worlds, 60 packs, 68 card), 9 are ignored.
- For U3 a library for signatures is needed: a small one with a free licence, logged (`deny.toml` allows MIT, Apache, BSD, ISC, Zlib and a few more).
- The user does by hand: pushing, making the two keys and storing them as GitHub secrets, publishing. Give short steps when it is time; tests they do take 2 minutes at most.
- **Another session plans later versions at the same time.** It writes only `out/features.md`, which is private (303); this one leaves that file alone and has the repository for itself.

**Before the release (2026-12-25): version 1.0.0 is built with all of 272 to 294 and waits for the user's scan; nothing is pushed, nothing published.** The tag `v1.0.0` is on `bac0652`, the commit the files are built from; later commits change only docs. The repository on GitHub is renamed to `Lumlith` and private until the release; the local remote is set. The folder on the user's computer keeps its old name, as the worktrees depend on it. No coder is at work; `scene-split` and `string` are joined.

| File in `out/release/1.0.0`, git-ignored | SHA-256 begins with |
| --- | --- |
| `lumlith-app-1.0.0-windows-x64.exe` | `89e51ae8` |
| `lumlith-cli-1.0.0-windows-x64.exe` | `271055aa` |
| `lumlith-setup-1.0.0-windows-x64.msi` | `d0d98174` |

**These are the only copies: no `xtask release` for 1.0.0 before they are published, it would write over them.** Their debug files are in `out/release/1.0.0-debug`, for reading crash reports. All other builds were deleted on 2026-12-25 with the user's yes, also the build folders of the project and the worktrees: the next build starts from nothing.

Checked on this state: 1,260 tests of 57 groups, none failed; fmt, clippy, licences; all 11 world manifests; no personal information in the new commits. With the release files: `map-check` 2 columns off on both towns (known: x 145 z 190, x 117 z 296), `iso-check` equal; the graphics loop of 8 minutes (51 runs, 478 tests, no crash); all cases of install, update and removal under the test name, then 12 removals in a row on a busy computer, nothing left behind; Defender finds nothing; Remove noise and "Save scene file too" stay after a restart, clouds do not; the map names "String" under the pointer.

The night render is `9c5b8817a8cc` now (`out/release/try/night-new.json`, the scene in its new form; `render --scene ... --gpu --no-clean`). It was `623ef1aa10ef` and still is with the scene split alone. The difference is the string in the box: of 16 parts of the box, 14 are the same to the byte with the program before and after, and in the other two only string changed.

VirusTotal by the user (2026-12-25): installer and command line clean; the window 1 of 62, Microsoft with `Trojan:Win32/Wacatac.C!ml`, a guess by machine learning, as with the old setup (284). An earlier window was 0 of 70. Defender on this computer, cloud on, finds nothing in the same file, also in a copy marked as downloaded and started outside the project folder. "Reanalyze" gave the same. Reported to Microsoft as wrongly detected with the text in `out/release/microsoft-report.txt`; Microsoft removed the detection. No build was made to change the verdict.

Not tried: a game really installed on another drive, the system's folder window by a person, the removal by a click in Windows' settings, the installer's pages at 150% and 200%.

The user said yes to the "Portable" line for the window's file (it stands in the release notes) and to deleting the Inno Setup tools (done). The licence links of the panel and the notes open the files of the repository at the tag, so the release needs no licence files.

Order from here:
1. The three files are scanned and the window is cleared by Microsoft. Nothing is built again: a build made again is another file.
2. Then the user: `git push origin main v1.0.0`; draft the release from the tag `v1.0.0`, title `Lumlith 1.0.0`, with the text of `out/release/release-notes.md` and the three files; make the repository public; publish; look at the page without being signed in (pictures, downloads, licence links) and start the program: the panel says "up to date".
3. After the release: version 1.0.1, see "start here" above. New parts of the window are shown as a drawing before they are built.
4. Tidying up, with the user's yes: the worktrees and branches of 1.0.0 (`msi`, `join`, `uninstall`, `setup-6`, `scene-split`, `string` and older), the old folders `ChunkRay` in the local app data and the documents (the user's own).

Tests of installers and system windows run on a desktop of their own, so that they never take the user's keyboard: `out/join/hidden.ps1` with `uninst.ps1` in the worktree `agent-a1785f00e320d7b17`.

Lessons of this day: a coder's shell can fall back to another worktree, so prompts ask for `git rev-parse --show-toplevel` first; no `rm` with a variable in the path, use new folders; scripts never open a system window (`pick`); two coders on one worktree's index would mix their commits, so the main session commits docs there only while none works; test scripts with old variable names skip without a word.

Not tested, told to the user: another computer, AMD cards, a computer without Vulkan (only imitated), other systems than Windows, long use by hand; the freeze of 223 is not explained.

The user's word on the release: plain readme without sales talk, times or lists of what is missing (they edit `README.md` themselves; keep their text); pictures sunrise (house from its front yard, camera 192, 126, 146), map, isometric, day, night (pond at 141, 72, 72); `CLAUDE.md` and the files on how the work was done stay public; no website.

For the user's eye: how armor stands hold things (`out/k-final/`), the enchanting table's book, the pot at 177, 69, 76 and the hanging signs at 211, 71, 70 and 223, 84, 301 (`out/i-final/`).

Open: the preview that froze by itself (223) is not explained; a hang between OpenGL and the rest of the driver was found while opening the card (251) and its cause is out of the way, which may or may not have been it. The crash of the map tests (250) has not come back since.

Ideas and plans for later versions are in a private file, `out/features.md` (decision 303).

The tower with the huge red cloth at about x 117, z 297 and the banners must be in no public picture: leave them out of the box.

Below: the notes of the time before.

What comes next, in this order:
1. K1, K2 and I6 are in `main` and in the release build (decision 233). Review J1b and K3 when they come (diff, numbers, pictures), join them, then S1 in lane C. Review L1.
2. J2, a filter for the noise that J1b leaves: designed from its numbers (guides: colour, direction and distance of what a pixel shows). J3, the lamp lists for the isometric view.
3. S1 to S3: sky by the time of day, clouds as flat blocks with a switch, fog with a slider (decision 222), before the release. Facts: the game has `textures/environment/clouds.png` (256 x 256), `sun`, `moon_phases`, `end_sky`, sky colours by the time of day in `atmospherics.json` (pack `vanilla_1.21.90`) and fog distances and colours per biome in `fogs` (`vanilla_1.16.100`), all in archives. They touch the shaders of lane C, so after it. S1's prompt is written (`out/prompts/s1.md`, fill in lane and branch) from three game screenshots of the user (decision 232).
4. L, the release v1.0.0 (decision 220): icon (231: number 4 of `out/icon/ideas6.png`), readme with pictures of the town (buildings only; no banners and no readable signs: the town has many red banners, look at every picture in full size), licence list, zip for Windows. The history is not rewritten (226).

The freeze in the preview (21:40, by itself, not at closing: decision 223) is still open. A recorder runs until about 05:45 and hears only the release build: `out/check/freeze/listen.py`; it writes `freeze-<pid>-1.txt` beside itself. Ruled out: decision 224 and "Open fault" below.

Lesson of the join: caches of a lane's own `out/` hold regions of that lane's code under the same format number; move them away before `map-check` on the joined state.

Found and left: dragon heads (and other mob heads without a rule) worn by armor stands are not drawn, in no view; with armor trims and items in hands they are the next small list.

For the user to check after the build: the hanging signs at 211, 71, 70 (ten `=` in a line: 60 pixels, taken as fitting) and 223, 84, 301 (a Thai line of 60.5).

Facts found for them: the lit redstone torch's image has a ring of red pixels around the head, which the game shows as thin plates in the planes of the four sides, on repeaters too; `Lectern` has `hasBook` and `book` (9 in big-town2), `EnchantTable` has `rott`, their book has an image but no shape file; which sherd is which side is decision 213. For the user to check after the build: the pot at 177, 69, 76 (flow in front, guster behind), the shape of the books.

After that the state before this list:


**The user tried the program a fourth time** (`target\release\lumlith-app.exe` in the main folder, built from `main`). H1 to H6 are done and in `main` (decisions 205 to 211). They went on to the next task, with the freeze below left open.

What to know of H1 to H6:
- What block entities hold reaches the map and the isometric view as properties of our own on the block states (`bedrock::view_data`, `bedrock::chest_halves::ViewSource`). A new kind of block with data needs a line in `can_hold`, `data_of` and `read` there, and new cache formats (now map 13, isometric regions 10).
- Pictures of maps are named `world/map/<id>/<hash>` (`bedrock::maps`) and read from the world that is open; after it is closed the name gives nothing.
- The turn: `gui::iso_screen::swing` (window), `gui::iso_worker::swing` (angle, pace), `project::iso_tiles::swing` (pictures). Script steps `swing <share>` and `swing off`; `mark` prints the times between pictures, and why a turn was made at once.
- Lanes: `.claude/worktrees/m7-pages` (`h-details`, the joined branch) and `.claude/worktrees/m6t11-gui` (`h-window`) are idle now.

**Open fault: the window froze three times** (2026-12-23, 21:40 to 21:41), each time soon after a start, when the camera was moved in the preview of a box of about 512 x 512 in the town. The cause is not known. The next try did not freeze, so the user went on ("If the freeze happened again I will tell you").
- Not the cause, as far as checked: map files being rebuilt (none was written in the last freeze), the shaders and `gpu` (unchanged since the second trial). Scripted runs with the same moves do not freeze, but they run without screen sync and without holding the real pointer; they need the step `visible`, or a hidden window gives 8 frames a second.
- Also ruled out, with numbers (2026-12-23, late): the driver making the shaders anew on the first run of every new build (1.5 to 3.5 s once, but the window answers within 0.24 s meanwhile, also with all cores busy; the stalls of 1 to 1.5 s at the end of a run are the window closing); long steps on the card (at most 62 ms for the same box, with 12,113 or 60,202 lamps). `out/check/freeze/gaps.py <exe> <world> <script> <cache>` lists when a window does not answer.
- A clue in the user's screenshot: the line "About ... s to render" is missing, so the worker had not finished `Preview::measure`; look at what the worker and the window share there.
- When it comes back: `python out/check/freeze/listen.py <folder of the exe and its .pdb> <out folder> Lumlith <seconds>` waits for a frozen window without touching it and writes the call stacks of all threads twice (`stacks.py <pid> <folder>` does it at once). Git-ignored, main folder, tested on a fake frozen window. Ask the user to leave the window frozen for 15 s.

Known and small, not mended:
- Where land of the new side is not loaded, the last picture of a turn shows sky instead of the flat sheet of the land until the tiles come.
- One column of `map-check` on `big-town2` differs (x 145, z 190: a mast tip of eight thin glass panes and rods); it was there before H4.
- Two windows started at the same moment with the same new cache folder: one said once that it could not write a cache file.
- Not seen in a real world: a map in a frame on the floor, on the 2D map (no test world has one).

**Review and join, for the next list as for G and H.** Per lane: read the diff, repeat the checks, look at every picture. Join in one lane, then `bash out/check/pool.sh 5` (all tests, longest first; exit codes of 127 mean that nothing ran), clippy, fmt, `cargo deny check`, `map-check`, `iso-check`, a render with `--gpu --compare`, all manifests. Then `main` with `git merge --ff-only`, the release in the main folder (the user keeps the window closed meanwhile), the window once with a script, decisions, this file, one report.

Helpers, git-ignored: `out/check/rawbe.py <db folder> <id> <n>` (raw values of block entities), `out/check/pots.py` (which sides of pots face walls), `out/g2a/find.py` (lists cells by state), `out/check/maps.py` (map records), `out/check/sheet.py` (a sheet of the game's images of some blocks), `out/g1/fly2.txt` (window script: box, preview, flight), `out/new-blocks/new-blocks.png` (all new shapes with names, for the user); in `m6t11-gui` `out/h6/run.sh` and `out/h6b/` (times of the turn at ten sizes and zooms).

Test world `big-town2` (in the test data folder): a newer copy of the town, made from the program's own snapshot, with its manifest.

**The user's third remarks (2026-12-23), with the causes.** All built.

1. 3D, a wall of maps shows the empty map picture: decided so in F8c. The pictures are in the world: records `map_<id>` with 128 x 128 RGBA texels (big-town copy: 5,765 records of 65 KB); the frame's item names the id (`map_uuid`, read already). The stored turns of one wall are 135 and 315: a map turns by a quarter per step of 45, so both are the same turn (to be proved with the user's game screenshot).
2. Isometric view, panning stops too early: `plane_bounds` in `iso_screen.rs` takes the ground at y 63 (`GROUND`); the test world's ground is at y -61, which lies about 107 blocks further down on the screen.
3. Isometric view and map, only red beds, no text, no items: these views read block states only; colours, text and items are in the block entities, which so far only 3D reads (known, decision 202 shows the way: a property of our own).
4. Pitcher plant floats: its lower image has 5 empty rows at the bottom (`pitcher_crop_bottom_stage_4` is made for the crop on its pod); in the game both halves stand 5 px lower.
5. Wishes: field of view in the preview (the scene file has it already, 50 degrees, no control); smooth turning of the isometric view.

Still for the user's eye: places of candles and sea pickles, the side big dripleaves face, the long axis of anvils, end rods and bells on walls, the turn of heads, a half turn of glazed terracotta, doors with the hinge on the right.

To be proposed later, not approved: a first release; the red glow around lit redstone torches; books on lecterns, sherds on pots.

Names of the newest game version whose images are not in the game's packs yet stay pink (for example `chiseled_packed_ice`, `icicle`); no test world has them.

Tests: `bash out/check/pool.sh 5` in a checkout runs everything, longest first, in about 4 minutes after the build (git-ignored, on this machine).

### Before the second trial


**The user tries the program again** (`target\release\lumlith-app.exe` in the main folder, or `cargo run --release -p gui`). Their first remarks (list below) are all built: tasks F1 to F9 of `plan.md`, decisions 166 to 194, all merged into `main`. After their word M6 and M7 are accepted.

To be proposed then, not approved yet:
- a first release.

Known and open:
- Path tracing still shows speckles after 64 samples at lamps and on water: more samples or a filter would be a task of its own.
- "Hide above" on the map follows at 25 to 37 heights a second at 1 pixel per block, but only 3 to 4 at 4 blocks per pixel (about 80 regions are drawn anew).
- A box that reaches out of the view follows only the heights that were on the screen once.
- Armor stands show in 3D only, not on the map and in the isometric view.
- Not drawn: smoke, maps on shelves, armor trims, items in the hands of armor stands, other creatures.
- The Nether's isometric view keeps its roof until "Hide above" is set.
- Not proven: a real mouse (above all the held pointer while looking), a real driver reset, less graphics memory, worlds much larger than 179 regions, Linux and macOS, a mouse over a remote desktop.

**The user's first remarks (2026-12-23), with the causes found in the code.** **The user approved the list (F1 to F8 in `plan.md`, decision 166) as one long build without stops: do not ask for a go again.** **All done, in `main`**; the commits are named in decisions 167 to 194.

1. Preview, camera: a drag turns the view the other way round than in the trial, W stays level, the first speed is a quarter of the box's longest side per second (128 blocks for a 512 box; the trial 8). Wanted: the trial's controls (right turns right, W along the view, 8 blocks per second, Ctrl 5 times faster, pointer held while looking).
2. Path tracing uses the card all the time and brings noise. Wanted: a switch for it, on every view that uses it (Preview, Isometric); off shows the quick light and leaves the card idle at rest. Isometric, first visit: show each part as soon as it is read.
3. Light settings, agreed: map: shading on and off, sun direction and height, water depth on and off (`map` has all of them); Isometric: light on and off.
4. Zoom: the limit is 16 pixels per block (length bar "8 blocks"); the trial had 64.
5. "Hide above" acts 0.25 s after the pointer rests or on release, and each height reads the whole view from the world again. Wanted: the map follows the drag. Measure memory and speed first.
6. In the trial's windows but not here: name of the block under the pointer, save the view as a picture, Home (back to the start), Q and E to turn, brightness. New: a menu on right click.
7. In the trial's renders but not here: sign text with glow ink, banners, item frames and shelves with items, armor stands with armor; block entities and entities are not read yet.
8. Pink blocks: the trial's screenshots already show sculk sensors, fire, campfires, spawners, vault, shelves, banners, item frames, end portal frame, stonecutter and beacon (about 19,000 of 175,000 pink blocks of big-town). The others wait for the user's screenshots.

Test builds fill the disk (60 GB in one night): give coders `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`, and `cargo clean --profile dev` in idle worktrees.

Window checks: `out/m6t9/session.sh <script> <cache dir>` runs `out/m6t9/<script>.txt` in the window and compares every `shot` with `lumlith map` pixel by pixel (`town`, `column2`); `out/m6t9/onscreen.sh <script> <cache dir>` only prints the `mark` times (`speed`, `loading`; both show the window on the screen). Times count only after the script step `visible`. `out/m6t10/box3.txt` drives the render box. `out/m6t10/suite.sh` runs the whole test suite but `gui` in parallel groups (5 to 9 minutes). New worktrees for coders start at `origin/main`, which is far behind: `git merge --ff-only main` first.

Check scripts, git-ignored, on the machine they were made on: `out/m6t7/check.sh <exe> <name>` (16 maps through tiles against `out/m6t6/t6.exe`, with times; under a minute) and `out/m6t7/extra.sh <exe>` (cold, warm and no cache, one thread, wrong options); `out/m6t6/check.sh <exe> <name> [speed]` (view b and the town at 64 samples against `out/m6t5/final.exe`, the session bench, and three alternating speed runs; about a minute) and `out/m6t6/speed.sh` (longer speed runs); `out/m6t5/scene.sh <exe> <name>` (seven views from options and from the saved file, and wrong files; under a minute); in `out/m6t4` `review.sh <commit> <name>` builds a commit in `../cr-base`, compares 86 commands with the baseline (`regress.sh`, `same.sh`), runs the full suite in parallel groups, clippy, fmt, deny and the manifests (8 to 11 minutes).

The start prompt of an earlier session. What to do in it is done; its rules for coder tasks still hold:

```text
Read CLAUDE.md, then docs/handoff.md, docs/design.md, docs/decisions.md (newest: 204 to
213), docs/method.md, docs/architecture.md and docs/brief.md.

State: M0 to M7 are accepted, and my first remarks (F1 to F9), my second (G1 to G6) and my
third (H1 to H6) are built. Go on as "Next task" in docs/handoff.md says: first my remark
about a sign, then the missing details I1 to I4, for which my go is given.

After I4 wait for my go before each task.

For every coder task later:
- Spawn the coder agent without showing me the prompt (decision 26).
- In every prompt: set LUMLITH_DATA and LUMLITH_PACKS for tests, quote the packs path
  (it has spaces), and add `cargo fmt --all -- --check` to the acceptance checks.
- Give expected checksums only from the current HEAD; build the previous commit in a
  throwaway worktree to compare.
- Tell the coder to report as soon as its checks finish.
- Review with the checklist in method.md:
  - re-run the acceptance checks yourself, and run the full test suite in the background
    in parallel groups (bedrock; cli; gpu then the rest);
  - look at every image beside the matching screenshot at full size;
  - run the manifest check for every world read.
- After each step: log decisions, update handoff.md, commit, report one proof in plain
  language (no jargon), then wait for my go.

If coder tool calls fail with "auto mode classifier gave no verdict", tell me so I can
switch to accept-edits mode. If a coder stops at a usage limit, resume it with
SendMessage once the limit resets, rather than starting a new one. If a coder goes
idle without reporting, check `git log` and ask it to report with SendMessage.
If a coder says a command was denied and asks you to run it, do not; tell me.
```

Every test run: `LUMLITH_DATA` and `LUMLITH_PACKS` set; `cargo fmt --all -- --check` in every acceptance check. A throwaway worktree `../cr-base` exists for comparison builds (`git -C ../cr-base checkout <hash>`); remove it with `git worktree remove ../cr-base` when no longer needed.

Cameras (FOV 104, size 1280 x 618): a 51.7 -56.48 77.1 yaw 175.25 pitch 19.75; b 33.6 -55.98 208.5 yaw 179.5 pitch 60.75; c 18.3 -51.53 209.1 yaw 180.5 pitch 40.5; d -1.9 -58.23 102.6 yaw 188 pitch 28; e 105.6 -58.43 174.0 yaw 183 pitch 16.5; f 37.5 -26.08 228.6 yaw 178.75 pitch 43 (fitted without sky pixels). Commits are signed: if git cannot find gpg, use `git -c gpg.program="C:/Program Files/GnuPG/bin/gpg.exe" commit`.

Known nit for later: `SectionLayer::get` and `Chunk::block` do not check that x and z are below 16 (x = 16 silently reads the next row).

## Starting a session

- Read this file, then `docs/brief.md` and `docs/decisions.md`.
- Check the toolchain: `rustc --version`, `cargo deny --version` (if missing: `cargo install cargo-deny --locked`).
- Set `LUMLITH_DATA` to the test data folder (decision 18) and `LUMLITH_PACKS` to the game's `resource_packs` folder (decision 62) and check its manifests (decision 10) before the first task that reads a world.
- Coder agents: subagent type `coder`. A new or changed agent file is only loaded by a new session.
- If coder tool calls fail with "auto mode classifier gave no verdict", auto mode's server check is down: ask the user to switch to accept-edits mode, then resume the coder.

## Task log

| Task | Commit | Result |
| --- | --- | --- |
| Ready for the next session | first commit | Rules, brief, decisions, method, handoff, coder agent, settings, `.gitignore`, licence |
| Plan | `bca66a7` | `plan.md`, `architecture.md`, decisions 12 to 19 |
| Licence and author | `8188349` | Decisions 20 and 21 |
| M0 T1 workspace and `world` | `16375ec` | 12 tests pass (block counts 536,064 / 43,008 / 2,560, layer 1: 16), `cargo deny check` ok |
| M0 T1 review | `9c2cd8d` | Decisions 22 to 25 |
| M0 T2 `cli` | `614a483` | `lumlith info synthetic:demo` prints 21 chunks; errors exit 1; `cargo deny check` ok |
| M1 research | `6a574e0` | Database and chunk formats checked on test data; M1 tasks proposed |
| M1 plan agreed | `a38ccec` | Decision 28 |
| M1 T1 NBT and `level.dat` | `27e09a5` | 21 unit tests; big-town `level.dat` storage version 10, 117 top-level tags, `LevelName` matches `levelname.txt`; `cargo deny check` ok; manifest unchanged |
| M1 T1 review | `120dd78` | Decision 29 |
| M1 T2 tables and manifest | `9ac2252` | big-town 151 tables (0: 1, 2: 3, 3: 147), 913,155 records, 853 deletions; test-blocks 2 tables, 1,387 records; 0 bad blocks; big-town scan 3.2 s on one thread (release); manifests unchanged |
| M1 T2 review | `22e9ea3` | Decision 30 |
| M1 T3 log and merged view | `e686992` | Records, deletions, distinct and alive keys equal the research table for big-town (909,645 alive), 4-chunks and test-blocks; 0 key set differences against an oracle; big-town index 424 ms; manifests unchanged |
| M1 T3 review | `54a6344` | Decision 31 |
| M1 T4 chunk keys and listing | `e6539a8` | big-town chunks 49,011 / 3,693 / 2,444, with sub-chunks 48,190 / 3,570 / 1,878, sub-chunk records 460,825 / 26,543 / 7,254 (all as in the research); `lumlith info` on big-town; manifests unchanged |
| M1 T4 review | `2f36998` | Decision 32 |
| M1 T5 sub-chunk decoding | `ddfb1f4` | All 494,622 big-town sub-chunks decode with 0 errors in 1.1 s (all dimensions); 452,477 one layer, 42,145 two; bedrock in bottom sections only at y -64..-60; test-blocks stair at x 0, y -60, z 7; manifests unchanged |
| M1 T5 review | `26d7493` | Decision 33 |
| M1 T6 discovery and snapshot | `9b8b759` | Snapshot copy tested on a temporary copy of test-blocks (same chunk lines as in place); `lumlith worlds` lists 10 worlds here, no paths printed |
| M1 T6 review | `dd0b556` | Decision 34 |
| M1 T7 census | `6f4c086` | big-town 494,622 sub-chunks, 0 bad, 1,702,309,383 + 1,016,921 non-air, 3,736 states, 1.9 s; overworld 1.8 s; same table bytes twice; manifests unchanged |
| M1 T7 review | `1f0bc6f` | Decision 35 (gap to the trial's 3,629 states explained) |
| M1 accepted | `30b4fa6` | Decision 36 |
| M2 research | `05b5290` | Packs and families researched; M2 tasks T1 to T12 proposed |
| M2 T1 pack stack | `a85be97` | 57 packs, 395 archives, 0 errors; 1,352 / 1,367 / 64 JSON entries; 2,592 block images (1,243 PNG, 1,349 TGA), 1,293 texture sets; `cargo deny check` ok; manifests unchanged |
| M2 T1 review | `76b1888` | Decisions 37 and 38 |
| M2 T2 images | `64ce67b` | 2,592 decoded, 0 errors (2,368 of 16 x 16, 42 larger squares, 174 strips, 8 other); `grass_side_snowed` PNG and TGA equal in RGB; 8 dumps (one per TGA kind) equal to an independent decoder; `cargo deny check` ok |
| M2 T2 review | `88fe6da` | Decision 39; alpha facts in the research |
| M2 T3 block textures | `9cc1f5e` | big-town 778 names: 769 exact, 4 camelCase, 2 alias, 3 unknown (149 blocks); 0 missing keys, 0 missing images; forms 584 / 118 / 73; 104 multi-variant names; same table bytes twice; manifests unchanged |
| M2 T3 review | `d25622c` | Decision 40 |
| M2 T4 models and cubes | `1482ee4` | big-town: Cube 475 states, Leaves 29, real 1,636,877,605 blocks (96.10%), fallback 3,231 states, 0 build errors; same table bytes twice; manifests unchanged |
| M2 T4 review | `fa678ab` | Decision 41 |
| M2 T5 model sheet | `a61e121` | Sheets: cube 64 tiles, leaves 29, oak_log 3, pumpkin 4, furnace 4, grass_block 1; logs, fronts and grass look right; same PNG bytes twice; manifests unchanged |
| M2 T5 review | `d70519d` | Decision 42 |
| M2 T6 liquids, pairs, low boxes | `3df543d` | big-town: Liquid 62 states, SnowLayer 9, Carpet 55, path and farmland real; real 1,698,456,618 blocks (99.71%); 411 pairs, 1,016,921 cells, 10 pairs real; same tables twice; sheets look right; manifests unchanged |
| M2 T6 review | `5c03700` | Decision 43 |
| M2 T7 plants | `fce45df` | big-town: CrossPlant 2,734,783, DoublePlant 143,873, Crop 5,375 blocks real; real 1,701,340,649 (99.88%); pairs 95 real, 978,075 cells; same tables twice; sheets look right; manifests unchanged |
| M2 T7 review | `2fc641c` | Decision 44 |
| M2 T8 flat covers and rails | `422d68f` | attach proves the side mappings (vine sides 73 to 77% solid, lichen and sculk vein 99.6 to 100%, ladder 99.8 to 100%); FlatCover 1,363,581 and Rail 58,360 blocks real; real 1,702,762,590 (99.97%); same tables twice; sheets look right; manifests unchanged |
| M2 T8 review | `b1de2c0` | Decision 45 |
| M2 T9 neighbours, slabs, stairs | `bf3b0b8` | stair corners agree 99.99% with stored ones; attach confirms `weirdo_direction` (high side solid 56 to 85%); Slab 32,004 and Stairs 84,960 blocks real; real 1,702,879,554 (99.97%); water 36.2 million and lava 1.05 million cells raised to full height; same tables twice; sheets look right; manifests unchanged |
| M2 T9 review | `f785129` | Decision 46 |
| M2 T10 connected shapes | `346d782` | fence agreement 99.78%, pane and bars 99.36% (all four sides); gate orientation confirmed; Fence 185,714, PaneBars 33,011, Wall 4,854, FenceGate 252 blocks real; real 1,703,103,385 (99.99%); same tables twice; sheets look right except bamboo holes; manifests unchanged |
| M2 T10 review | `99e2e1d` | Decision 47 |
| M2 T11 attached shapes | `62561cd` | holding sides from attach (torch 95 to 99.4%, button and lever 100%, wall fans 100%, open trapdoors 69 to 100%, door axis 78 to 91%); Torch 15,496, ButtonPlateLever 7,638, WallFan 7,522, Trapdoor 4,752, Door 1,846 blocks real; real 1,703,140,639 (99.99%); same tables twice; sheets look right; manifests unchanged |
| M2 T11 review | `f18f292` | Decision 48 |
| M2 T12 atlas and proof | `acc8e6a` | big-town: atlas 512 x 1024, 610 textures, 5 levels, 0 missing; fallback 533 states, 185,665 blocks (0.01%); atlas PNG and all tables identical on a second run; manifests unchanged |
| M2 T12 review | `0f5b5da` | Decision 49; M2 complete, awaiting acceptance |
| M2 accepted | `32cc435` | Decision 50 |
| M3 research | `b19496c` | Trial facts, screenshot cameras, open checks, design; M3 tasks T1 to T13 proposed |
| M3 T1 scene bricks | `7bf3f15` | 4-chunks 394,024 non-air cells, 1,593 stored bricks, same checksum twice; big-town 512 box 68,004 bytes per chunk, 0.6 s; workspace tests, clippy, deny ok; manifests unchanged |
| M3 T1 review | `5f726ba` | Decisions 52 and 53 |
| M3 T2 camera and albedo | `595e9b4` | Views a to f, 24 to 38 M samples/s; same bytes 1 vs 20 threads; sheets byte-identical; magenta 6,571 to 146,470 (fallback cubes); tests, clippy, deny ok; manifest unchanged |
| M3 T2 review | `8b75fb1` | Decision 54 (game FOV 90 = vertical 104) |
| M3 T3 redstone cubes | `a119893` | 4-chunks fallback 30 / 213; big-town 478 / 181,577; piston table proved on big-town; views a to c beside the screenshots; other sheets byte-identical; tests, clippy, deny ok; manifests unchanged |
| M3 T3 review | `d260585` | Decisions 55 and 56 |
| M3 T4 repeaters, comparators, tilts | `45bffac` | 4-chunks fallback 5 / 56; big-town 439 / 181,242; magenta only beds; tests, clippy, deny ok; manifests unchanged; two orientation faults found |
| M3 T4 review | `ffbf2d9` | Decisions 57 and 58 |
| M3 T4b gate and lever fix | `835182a` | Comparator, repeaters, floor lever match the screenshots at 2560 x 1236; fallback 5 / 56; tests, clippy, deny ok; manifest unchanged |
| M3 T4b review | `49c9ab0` | Decision 59 |
| M3 T5 beds, chests, signs | `cc1de3d` | 4-chunks and test-world fallback 0; big-town 325 / 175,268; bed rule proved by data; views a to f 0 magenta; tests, clippy, deny ok; manifests unchanged |
| M3 T5 review | `e4197b2` | Decision 60 |
| M3 T6 biome data | `d0267fa` | one id in every small world; big-town 58 ids, 0 errors, same table twice; plains colours match; manifests unchanged |
| M3 T6 review | `f406b0b` | Decisions 61 and 62 (pack tests had been skipping; 4 stale pins) |
| M3 T6b test pins | `f265c8c` | full suite 29 groups, 0 failures with both variables set; every changed pin explained |
| M3 T6b review | `bc580fb` | Decision 63 |
| M3 T7 biome tint | `6371eb8` | grass patches within 2.3 per channel in views a, d, e; sheets byte-identical; tests, clippy, deny ok; manifest unchanged |
| M3 T7 review | `59db157` | Decision 64 |
| M3 T8 path mode | `922506f` | 11.3 to 11.8 M samples/s; same bytes 1 and 20 threads; albedo unchanged; tests, clippy, deny ok; blue cast found |
| M3 T8 review | `ec81934` | Decision 65 |
| M3 T8b neutral sky light | `bac0965` | open white face 1.0 per channel; grass patches within about 7; same bytes 1 and 20 threads; 11.7 M samples/s; tests ok |
| M3 T8b review | `eb15e2a` | Decisions 66 and 67 (redstone wire wrong) |
| M3 T8c redstone wire | `93b8819` | lines, corners, T joins match views b and c; other sheets byte-identical; same bytes 1 and 20 threads; tests ok |
| M3 T8c review | `8b0a4af` | Decision 68 |
| M3 T9 tone and output | `d2235a9` | tone none byte-identical to the pre-T9 build; EXR exact read-back; 16-bit PNG; deny ok; 11.5 M samples/s; tests ok |
| M3 T9 review | `a433a69` | Decision 69 (`exr` and its crates logged) |
| M3 T10 emitters | `27674c0` | emitters glow as in the night screenshot (real models); no-emitter box byte-identical; same bytes 1 and 20 threads; 11.6 M samples/s |
| M3 T10 review | `34fe436` | Decision 70 |
| M3 T11 aimed emitter rays | `b5af5fc` | same mean within 0.25%; 64-sample noise 30 to 45% lower (night); no-emitter box byte-identical; 9.8 M samples/s; tests ok |
| M3 T11 review | `324b821` | Decisions 71 and 72 (observer arrows wrong) |
| M3 T11b observer arrows | `54d0de9` | west-facing observer top matches the game; other sheets byte-identical; same bytes 1 and 20 threads; tests ok |
| M3 T11b review | `5a59311` | Decision 73 |
| rustfmt packs test | `2706f62` | workspace passes `cargo fmt --check` |
| M3 T12 see-through coverage | `7e21329` | no-see-through box byte-identical in both modes; glass inner frames gone; slime and stained glass show through; same bytes 1 and 20 threads; 8.1 to 8.3 M samples/s (2% slower); tests, clippy, fmt ok; manifest unchanged |
| M3 T12 review | `2edc250` | Decisions 74 and 75 |
| M3 T12b sloped water tops | `342c453` | no-water box and views a, b, d, e byte-identical; c, f change only in the pool; sheets identical; same bytes 1 and 20 threads; speed equal; pool grid gone; no holes with opaque water; manifest unchanged |
| M3 T12b review | `cba73bc` | Decision 76 |
| M3 T12c water rule option | `af6ede1` | default and `shared` byte-identical to `cba73bc`; four rules rendered on side, top and inside views; hand-checked corner heights; manifest unchanged |
| M3 T12c review | `fba18b6` | Decision 77 |
| M3 T12d air water rules | `ddca953` | default and old rules unchanged; shared-air and no-raise-air rendered on side, top and inside views; hand-checked corner heights; manifest unchanged |
| M3 T12d review | `1d3cc48` | Decision 78 |
| M3 T12e shared-air and flow texture | `0585f77` | no-water box and sheets identical; flow-off top equals T12d shared-air; same bytes 1 and 20 threads; streaks radiate as in the game; manifest unchanged |
| M3 T12e review | `eafd214` | Decision 79 |
| M3 T12f flow at half scale | `f1c50f7` | no-water box and liquid sheet identical; streaks match the game's size; manifest unchanged |
| M3 T12f review | `2660d2b` | Decision 80 |
| M3 T13 Fresnel and refraction | `382b0d2` | no-water and slime boxes byte-identical; albedo unchanged; sheets identical; same bytes 1 and 20 threads; speed unchanged; changes only on water and glass; manifest unchanged |
| M3 T13 review | `8bea85a` | Decision 81 |
| M3 proof | `e020b19` | Decision 82: nine path renders, 0 magenta, 8.7 to 8.9 M samples/s |
| M3 T13b quad texel fix | `2cb9141` | black squares under wire gone; albedo changes only on quads seen from behind; same bytes 1 and 20 threads; manifest unchanged |
| M3 T13b review | `05a5a45` | Decision 83 |
| M3 T13c redstone colour | `fbeba8e` | wire colours within 5 of the game at signals 0 and 12 to 15; manifest unchanged |
| M3 T13c review | `79cd7eb` | Decision 84 |
| M3 accepted | see `git log` | Decision 85 |
| M4 research | see `git log` | Decision 86; tasks T1 to T9 proposed |
| M4 T1 orthographic camera | `264c0f3` | perspective byte-identical; top view same bytes 1 and 20 threads; manifest unchanged |
| M4 T2 top-down icons | `e80d807` | verify 377 models 0 pixels differ; same checksum twice; manifest unchanged |
| M4 T3 column scan | `9bda262` | big-town overworld 24.2 s, same checksum twice; 4-chunks same bytes 1 and 20 threads; manifests unchanged |
| M4 T4 region cache and flat map | `3c2911a` | 283 bytes per chunk; warm 1.9 s; same cache bytes twice; manifests unchanged |
| M4 T5 textured map | `523094c` | 1,949 of 2.09 M pixels differ from the 3D top view (tilted plants, layer cap); manifests unchanged |
| M4 T6 map-check and layer cap | `dde4e37` | 4-chunks and two big-town areas 0 off; confirmed by an independent comparison; manifests unchanged |
| M4 T7 shading | `ec79a45` | shadows match the path render's direction and length; same bytes twice; manifests unchanged |
| M4 T8a biome names and column biome | `2a59722` | every big-town id named; drawing unchanged; manifests unchanged |
| M4 T8b tracer tint per column | `c8372f9` | plains worlds byte-identical; swamp border looks right; manifests unchanged |
| M4 T8c map tint per column | `288fa75` | 0 off on three areas; `--biome plains` unchanged; manifests unchanged |
| M4 T9 nether roof and height cut | `08bd600` | nether shows ground; cut town 0 off; manifests unchanged |
| M4 proof | see `git log` | Decision 100: 36 s cold, 7.6 s warm, 15.5 MB cache, map-check 1 off column |
| M6 T1 mockups | see `git log` | Look A picked; `docs/design.md`; decisions 121 to 124 |
| M6 T2 `wgpu` 30 | `e45c731` | five images byte-identical; 503 tests pass; clippy, fmt, deny ok; manifests unchanged |
| M6 T2 review | see `git log` | Decision 125 |
| M6 T3 part 1 counts and times | `3d92b0c` | light sums equal; counts the same twice; five images byte-identical |
| M6 T3 part 2 variants | `d606277`, `156afb2` | no loop counter: town 0.37 to 0.42 of the time, small view 0.62 to 0.73, same sums |
| M6 T3 review | see `git log` | Decisions 126 and 127, `research/m6-town-speed.md` |
| M6 T3b no loop counter | `1838958` | five images identical on the RTX 3070, two on the Intel; town 1.9 to 2.0 times faster |
| M6 T3b review | see `git log` | Decision 128 |
| M6 T4a project: worlds and packs | `ba24513` | 86 commands byte-identical (times masked); 515 tests passed, 0 failed |
| M6 T4a review | see `git log` | Decision 131 |
| M6 T4b part 1 progress and cancel | `5289800` | images identical, speed the same in alternating runs |
| M6 T4b part 2 render jobs | `8d47233` | 86 commands byte-identical (times masked); 524 tests passed, 0 failed; a cancelled job leaves no file |
| M6 T4b review | see `git log` | Decision 132 |
| M6 T4c map jobs | `54bbaae` | 86 commands byte-identical (times masked); map times the same; 531 tests passed, 0 failed |
| M6 T4b fix cancel test | `a11e61b` | the late return is the driver closing the device; 60 runs under full load, 0 failures |
| M6 T4c review | see `git log` | Decisions 133 and 134 |
| M6 T5 serde update | `282b167` | `cargo deny` no longer warns; no output changed |
| M6 T5 scene files | `c5f5aee`, `13c763b` | seven views byte-identical from options and from the saved file; 545 tests, 0 failed |
| M6 T5 review | see `git log` | Decisions 135 and 136 |
| M6 T6 path session | `d43d198` | 64 samples of view b and the town byte-identical; five ways of cutting batches bit-identical; longest timed batch 16.8 ms (bar 20); 553 tests, 0 failed |
| M6 T6 review | see `git log` | Decision 137 |
| M6 T7a tiles on the GPU | `c2b7e0b`, `414057d` | tiles joined equal `draw_map`, 0 bytes off at nine levels; longest paint 30 ms to 3 ms; 561 tests, 0 failed |
| M6 T7b region store and tile cache | `d101f85` | 16 maps through tiles byte-identical; longest paint 1.5 ms; 568 tests, 0 failed |
| M6 T7 review | see `git log` | Decisions 138 and 139 |
| M6 T8a groundwork | `4e7c8cb` | jobs on an open device give the same bytes; 578 tests, 0 failed |
| M6 T8b window and wall | `b244f10`, `0bedfe3` | 1 to 60 worlds without holes; names on screen after 0.7 s; 596 tests, 0 failed |
| M6 T8c opening a world | `81456c9`, `cdf1f36`, `ed75e75` | big-town opens in 1.1 to 1.5 s with the window still drawing; 610 tests, 0 failed |
| M6 T8 review | see `git log` | Decisions 140 to 144 |
| M6 T9a tiles in short steps | `313ddca` | 16 maps through tiles byte-identical; first part of a cold view after 0.6 s |
| M6 T9b spawn and map cache | `8709904` | big-town opens at -17, 68; only the 8 newest cut caches stay |
| M6 T9c to T9f map view | `6eabde9`, `177b249`, `58c4d28`, `bfc0749`, `baa7cd2` | 14 views with 0 pixels off; frames 95% within 3.3 ms (bar 16) |
| M6 T9g later maps as fast as the first | `b9b05eb` | three cuts 13, 17, 22 s before, 9.6, 10.1, 10.0 s after; 657 tests, 0 failed |
| M6 T9 review | see `git log` | Decisions 145 to 149 |
| M6 T10 render box | `b77d135`, `f24f0b9`, `51205d1`, `497c698` | expected box numbers at every step; the saved scene renders that box; 696 tests, 0 failed |
| M6 T10 review | see `git log` | Decisions 150 and 151 |
| M6 T11 preview | `346b77a`, `40b95b1`, `8139778`, `1ed8b2b`, `9e940bf`, `d9812aa` | 0 pixels off against the command; frames 95% within 2.4 ms while flying; back after a lost card in 1 to 2 s |
| M6 T11a2, T11a4, S1 faster loading | `2ddb8f1`, `b588d19`, `d003942` to `188872d` | first look 10.5 to 2.7 s; box of 1024 blocks 8.1 to 4.7 s; same bytes |
| M6 T11e larger boxes | `8db6471` | 2048 x 384 x 2048 blocks render at 120 M samples/s |
| M6 T12 render queue | `8c2a4c1`, `4a54de1`, `873acb4`, `654d83c`, `60b5296` | same picture as the command; frames 95% within 16 ms during a render |
| M6 T13 finish | `3e0eb16`, `d07664e`, `1d442bd` | four scales, two sizes, keyboard only from the wall to a render |
| M6 proof | see `git log` | 0 of 2,073,600 pixels different; 759 tests, 0 failed |
| M7 T1 to T3 (branch `m7`) | `ce10fed`, `c1ca10d`, `58e3fe6`, `5beca2a` | whole overworld 74 MB, loaded in 0.56 s, 0 lost pixels on nine areas |
| M7 T4 regions on the GPU | `39a8a55`, `39840e1`, `f427346` | 0 pixels different from the one-box scene; the whole town in 14 ms |
| M7 T5 fault in the GPU walk | `6c0d4f4` | wrong pixels against the CPU 1.3 to 0.02%; 774 tests, 0 failed |
| M7 T6 light | `d9267f5`, `63f1506`, `76f24db` | quick light 3 to 10 ms, within 10% of the finished picture by day |
| M7 T7 tile maker | `0b5a10d`, `412c6e0`, `f4a28d5`, `4a814c4`, `cbca315`, `007ad22` | a view in 0.7 to 1.7 s from the cache; no seams; memory below its budget |
| M7 T8 tab Isometric | `064e598`, `779ed33`, `75487d2` | frames 95% within 5.3 ms; window equals the command in all pixels |
| M7 T9 proof | see `git log` | 7.4 million pixels from four sides: 0 missing; the window equals the command in 4.7 million pixels; 792 tests, 0 failed |
| G1 E and Q fly up and down | `d282e5d` | in the window E lifts the camera by 32 blocks and Q brings it back to the same place; both still turn the isometric view; `gui` tests for the keys pass; manifest unchanged. Script: `out/g1/fly2.txt` |
| G2a doors and locked repeaters | `4398546` | 8 doors and 8 locked repeaters as in the game's screenshots; 980 tests, 0 failed; manifest unchanged |
| G2b lava slopes | `65b3bd9` | the stream runs down without steps; CPU and GPU agree in all 2,040 picture parts at night; manifest unchanged |
| G2c torches and rails | `cf085d3` | torch as in the game screenshot; no shadow gap under flat rails |
| G3 fronts, books in shelves | `a3c14de` | shelves as in the game screenshot; barrels, looms, furnaces, terracotta turned |
| G4 black cubes | `e7e69c4` | a test over the whole block table finds no opaque cube with holes |
| G5 pink blocks | `2128166`, `e6e5a68`, `a43a5e2` | big-town 144,913 to 0 |
| G6 large chests | `bab1951` | 398 pairs on the map and in the isometric view, as in 3D |
| G1 to G6 joined | `a43a5e2` | 1,037 tests, 0 failed; map-check 0 off, iso-check equal, CPU and GPU 15 of 921,600 pixels apart; eight manifests unchanged |
| H1 pan limit | `4357a88` | all four ends of the test world pass the middle of the view |
| H5 field of view | `0040c2f` | 30 to 110 degrees; queue and command give the same bytes |
| H2 pitcher plants | `d1ae03d` | seven plants stand on the grass, halves joined |
| H3, H4c maps in frames | `2ccce56`, `e4b37c1` | the wall of 52 maps is one picture in 3D and in the isometric view, cold and warm |
| H4 block data in the flat views | `000cf83`, `eec2f7e` | beds, signs, frames, shelves, banners as in 3D; `iso-check` equal true |
| H6 swinging turn | `f384d11`, `615fd45`, `5612bde`, `b6620b7` | 7 to 18 ms between pictures; picture at rest unchanged |
| U1a checks on GitHub | `8585ea2`, `868c5e3`, `15e00e3` | the workflow's Windows steps pass in a fresh clone: 1,260 tests, 1,099 really ran, 161 skipped, none failed |
| U1b release run | `cb0b480`, `540700f` | against stand-ins: right and wrong tags, clean, alarm, no answer, wrong key, redirect, changed file; 16 s between requests; a run on GitHub is still to come |
| U2 drawing of the update | `design-18-update.png`, `design-19-update-other.png` | approved by the user (306) |
| U3 update signature | `7de9646`, `d7974d7`, `ea368a9` | the real trial installer signed with a throwaway key passes; one changed byte, other version, unknown key, no or two lines refused |
| U4a self-update behind the window | `d62b326`, `4ce1823`, `cd60438`, `4cbe655` | against a small server: good, cut, silent, 404, too large, redirects, wrong file (nothing written), cancelled; a release build holds nothing of the trial; no real installation yet |
| U4b self-update in the window | `5f38740` | all states beside the drawings, also at 800 x 500 and scale 1.5; keyboard and clicks by script |
| U5 "What's new" | `e26efaa`, `22e94ea` | beside the drawings, also at 800 x 500 and scale 1.5; the notes of 1.0.0; asked for only when opened |

## 1.2.0, Java worlds (2026-12-26): approved by the user

- On `main`, decisions 339 to 354: Java worlds of 1.13 and newer, drawn with the files of the newest installed Java Edition (1.14 or newer); `project::edition` is the one place that knows both editions. The first draft (tag `v1.2.0` on `ef8e9c5`) **must not be published**: it shows worlds saved by 26.3 and newer as empty (349).
- Since that draft: all chunk forms up to 26.4.1, names and files of older games with a strict test over 20 versions (350), the version on every Java world and the tabs All, Java and Bedrock (351), plants a little beside the middle, dry sea pickles, "7 blocks missing" with its panel (352), the panel about the world with "Copy" (353), the first camera under the clouds (354), saved maps that know their game (355), the height of the clouds (360).
- New code: `crates/map/src/missing.rs`, `crates/scene/src/missing.rs`, `crates/gui/src/missing/`, `bar_panel.rs` (what both panels share), `world_info/`, `crates/project/src/facts*.rs`, `crates/java/src/renamed.rs` and `older_tests.rs`.
- Checked: the 17 Bedrock pictures of the comparison and four Java maps are the same to the byte; every block state of 20 game versions looks the same by its old and its new name; the numbers of the panel agree with `census` and a count of its own.
- The full test of the version as it is now is done on `995c149` (only documents changed after it): 1,658 tests in 71 programs, none failed, 13 marked `ignore`; format, clippy, dependencies and licences are clean, all 19 world manifests right, no private words in the commits since 1.1.1. It took 17 minutes, as other programs used a third of the processor.
- The user tried the build on this machine (359) and found four things, all done: "Copy" (356), single vowels in names (357), clouds in the way (360: their height is a setting) and one reset of the graphics card that could not be repeated (358). The user approved 1.2.0 after that.
- The full test of the final state is done on `8d4a40a` (only documents changed after it): 1,669 tests in 71 programs, none failed, 13 marked `ignore`; format, clippy, dependencies and licences are clean, all 19 world manifests right, no private words in the commits since 1.1.1.
- Published by the user on 2026-12-27; its text was made short afterwards (361).

## 1.2.1, missing details (2026-12-27): built while the user was away, by the agreed plan (359)

- On `main`, decisions 362 to 370: worlds in `.mcworld` and `.zip` files (`crates/project/src/world_file/`, `crates/gui/src/file_list.rs`, `app/file_screen.rs`), time and folder for worlds of the same name (`wall/tile.rs`), shields, tridents and maps in hands (`crates/java/src/special/held.rs`, `crates/bedrock/src/details/held.rs`), the shine (`crates/blocks/src/glint.rs`, `shine.rs` in both editions), smoke (`crates/project/src/smoke.rs`), clouds up to Y 1,024.
- Not as the plan said: maps in hands and on shelves show their picture only in Bedrock; the Java game shows the small map item there (365).
- The full test is done on the state of the tag (only documents changed after it): 1,710 tests in 73 programs, none failed, 15 marked `ignore`; the one that failed at first expected the old help text and was corrected. Format, clippy, dependencies and licences are clean, all 19 world manifests right, no private words in the commits since 1.2.0. Compared with 1.2.0, 10 of 17 Bedrock pictures and three of four Java maps are the same to the byte; in the others only smoke, the shine and a shield are new.
- One crash is not explained (370).
- The first run of the tag stopped before the draft (371). With the user's word the tag was moved to `fa8a1c5` and pushed once more; GitHub built the draft from it. The draft is checked: checksums, update signature (another version and a changed byte are refused), no private paths, Defender finds nothing, the window works in both editions. One of 70 scanners marks the command line by a guess (Trapmine, `suspicious.low.ml.score`); window and installer are clean. The release files built here from that state open worlds of both editions, also out of a `.zip`.
- After the tag, on `main` only: a test that fails when the list of licences is out of date (372).
- Published by the user on 2026-12-27; the public installer and text pass the check of the self-update.
- Next: 1.2.2 (373); the plan is private (303).

## 1.2.2, see it and find it (begun 2026-12-27)

- On `main`, decisions 372 to 381, all built, reviewed and tried by the user in five builds: finding blocks, biomes and signs (`crates/project/src/find/`, `crates/gui/src/find/`, `lumlith find`), groups of blocks that stand close together (`find/groups.rs`), the flight to a find (`gui/src/view/flight.rs`), saved places with pins and their switch (`project/src/saved_places.rs`, `gui/src/pins/`), pins in screenshots and copied pictures (`gui/src/picture_layer.rs`), a render that shows itself while it runs and can be finished early, 16-bit PNG and EXR from the window (`gui/src/large_view.rs`, `file_row.rs`), Ctrl+C, plants beside the middle of their block in Bedrock (`blocks::nudge`, `bedrock/src/plant_moves.rs`), old flower names.
- Not proved with a real world: the old flower names (375). A Java world in a `.zip` that keeps its player in a file of its own has no "Your last position".
- Tests: all 73 programs on the state before the groups (1,784 tests, none failed), then all of `project`, `gui`, `cli` and `xtask` again on the last state (760, none failed; one crash, 381). Format, clippy, dependencies and licences are clean, all 19 world manifests right, no private words in the commits since 1.2.1. Compared with 1.2.1, 9 of 17 Bedrock pictures are the same to the byte, all maps among them; the others differ at plants and in the noise beside them.
- Published on 2026-12-27. The text of a tag needs its headings (`## New`, `## Fixed`, see `docs/release.md`); they were missing here and were added in the draft.
- Next: 1.3.0; the plan is private (303).

## 1.3.0, begun 2026-12-27

- Part 1 is built: tabs "Scene" and "Render" in the column of 3D (382), the row "Look" with "Preview" and "Path tracing" in 3D and on Isometric, "Show in 3D view" (383), scene files of version 2 only where needed (384), sample pictures (385). `gui`: `preview_tabs.rs`, `look_row.rs`, `look_sample.rs`, `iso_screen/room.rs`; `project`: `SceneMode::Preview`, `Mode::Preview`; `gpu`: `render_quick_linear`.
- Checked: tests of `project`, `gui` and `cli` (761, none failed), format, clippy; a render of each look from the window equals the command line; pictures of path tracing and Isometric equal 1.2.2 to the byte. The full test waits for the end of the version (359).
- The user approved the first build, and handed over the rest up to a build for a test, without a push (386).
- Parts 2 to 5 are built, decisions 387 to 397: "Fancy" (`trace/src/levels.rs`, `gpu/src/fancy.rs`, `project/src/fancy.rs`, on Isometric `project/src/iso_levels.rs`), "Blur", "Sharp here" and 360 (`Lens::Panorama`), "Views" (`gui/src/views.rs`), the whole Isometric map (`project/src/iso_save.rs`, `gui/src/iso_screen/save.rs`, `lumlith iso --whole`), stained glass and "Sunbeams" (`trace/src/path.rs`, `gpu/src/shaders/path.wgsl`).
- Part 6, "Vibrant" (398): `gpu/src/shaders/vibrant.wgsl` behind the override `VIBRANT`, `PathSettings::vibrant`, the mood in `trace/src/vibrant.rs`; on Isometric too.
- The full test is done on `127e3b3` (only documents changed after it): 1,897 tests in 75 programs, none failed, 18 marked `ignore`; format, clippy, dependencies and licences are clean, all 19 world manifests right, no private words in the commits since 1.2.2. Compared with 1.2.2, 13 of 17 Bedrock pictures are the same to the byte; the others differ at bamboo, at coloured glass and in the noise beside them.
- After it only "Brightness" was changed on the user's wish: it shows "0" in the middle (`2e4025d`; the tests of `gui` pass, 541). The user tried the build on this machine and approved it on 2026-12-28. What "Vibrant" still lacks beside the game is noted in the private plan (303).
- After the first tag the user found that the whole Isometric map in "Fancy" could not be saved at times ("the tables do not fit"). Cured in `5022e47` (400); that draft was thrown away and the tag moved, with the user's word. Since then: the tests of `gpu`, `project`, `gui` and `cli`; 12 of 12 saves with the setting that failed 3 of 3 times before, and one from the window, all the same to the byte.
- Known: the time beside a size of the whole Isometric map can be twice the true one; a denser Nether than those tried may show edges between tiles where a tile had to be drawn in quarters.
- The tag `v1.3.0` stands on `a9ea4af`; GitHub built the draft from it. The draft is checked: checksums, update signature (another version and a changed byte are refused), no private paths, Defender finds nothing in the files marked as downloaded, its window saves the whole Isometric map in "Fancy". One scanner each marks the window (Microsoft, a guess, 314) and the command line (Trapmine, as before); the installer is clean.
- Published by the user on 2026-12-28; the public installer and text pass the check of the self-update.
- Next: 1.3.1. Its plan is not confirmed and waits for the user's idea; the plan is private (303).

## Local Linux packaging trial (2027-01-01)

- The owner approved separate GUI and CLI AppImages for local tests only (401). See docs/appimage.md. The existing release and its version stay in place.
- Built the existing GUI and CLI with the locked dependencies in an isolated Ubuntu 24.04 environment. `crates/xtask/appimage.sh` packaged the stripped executables separately in `out/appimage/`. Run `(cd out/appimage && sha256sum -c SHA256SUMS)` on the build machine to verify them.
- The CLI printed the expected demo summary on Arch and in the Ubuntu environment. Its Vulkan image matched the CPU on a GTX 1650. The GUI produced identical first-page screenshots on virtual X11 and Wayland displays on Arch. Both packages ran from paths with spaces and passed normal and extract-and-run startup checks.
- The owner reported normal behavior on the Arch desktop when resizing and maximizing the window, opening and cancelling the "Open scene" file dialog, and checking the layout, fonts and responsiveness. The desktop session type was not recorded.
- Follow-up on Arch: the packaged GUI opened maps from a Bedrock folder, a nested Bedrock ZIP and a Java Anvil save on virtual X11. The CLI read all dimensions of the ZIP. GPU path renders of selected Overworld areas had no missing atlas images or fallback cells. Bedrock used local Android game assets, Java used a client jar. The original ZIP matched its initial SHA-256 after the test.
- The local trial is complete. The GUI on an Ubuntu desktop remains unverified. The local test report is in `out/linux-prototype/delivery.md`. No push, tag, upload or publication.

## Linux Bedrock discovery (2027-01-01)

- The owner approved finding mcpelauncher automatically after the local AppImage trial. Decision 402 and docs/appimage.md describe the folders and precedence.
- Implemented Linux world and game discovery in the shared Bedrock defaults. Existing explicit and chosen folder precedence is unchanged. The Linux window now describes Bedrock resources when the game is missing.
- The Bedrock library tests, project folder tests, formatting and Clippy passed. Both AppImages were rebuilt and verified. On virtual X11 the world appeared without setup. Dropping a ZIP produced the same map as giving the packs folder explicitly. The CLI found worlds under a custom XDG path and used a snapshot and the installed textures in a simulated Flatpak layout.
- This local task is complete. Evidence and the earlier build are in `out/linux-prototype/discovery/`. The current files are in `out/appimage/`. No push or release.

## Linux desktop file drops (2027-01-01)

- The owner reported that dragging a file to the world list did nothing. The scripted ZIP trial exercised the app after desktop input. Decision 403 covers the missing Wayland input.
- The Linux GUI now forwards local paths from the Wayland data device to the usual hover and drop handling. The listener uses the first Wayland seat and requests copy only. X11 still uses winit. Script input and the CLI keep their existing behavior.
- Formatting, GUI Clippy and the Wayland path tests passed. On isolated KDE Wayland and X11 desktops, dragging a Bedrock ZIP from Dolphin onto the dashed strip opened the map in the GUI AppImage. The name included Thai and spaces. On Wayland, Escape cleared the hover without opening the world. The original ZIP and test world hashes matched after testing. Temporary copies were removed.
- Both local AppImages in `out/appimage/` passed their checksums. The previous pair and desktop test evidence are in `out/linux-prototype/dnd/`. No push or release.

## Build Linux AppImages from a checkout (2027-01-01)

- The owner requested Linux instructions in the README and an AppImage builder for a possible upstream contribution. Decision 404 and docs/appimage.md describe a local build. Publication and Windows packaging are outside this change.
- `bash crates/xtask/appimage.sh` builds both programs, verifies the cached or downloaded tools and packages each program with Linux notices generated by xtask. It rejects an existing destination. The Windows licence list and release workflow are unchanged.
- Built from tracked files on Arch Linux and in an isolated Ubuntu 24.04 build root. The CLI demo matched the integration test in each environment. Both GUI packages opened on virtual X11 on Arch. Checked the package contents, checksums, handling of a bad tool hash, ShellCheck, formatting, xtask Clippy and licence tests. The full Windows suite was not run locally.
- The tested Ubuntu pair is in `out/appimage/`. Build evidence, the Arch pair, the previous local pair and a draft PR description are under `out/linux-prototype/pr/`. No push, pull request, tag or release.
