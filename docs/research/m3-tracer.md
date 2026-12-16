# M3 research: the CPU reference tracer

Research for M3, done 2026-12-07: facts and lessons from the trial (read only, no code taken), the screenshots that a render can be matched against, the checks M2 left open, and the design. Screenshots show game textures and stay outside the repository; only facts about them are written here.

## What the trial's tracer proved (facts and lessons)

- **Shape.** One CPU reference tracer is the truth; a GPU twin is checked against it by statistics (whole-image mean per channel within 0.5%, and at most 1% of 8 x 8 blocks off by more than 4 of 255 after tone mapping, at 256 samples). Every renderer counts magenta pixels itself instead of a person judging by eye.
- **Scene.** Bricks of 8 x 8 x 8 voxels in a sparse pool; the whole 4-chunks world (368 x 384 x 480 cells, 394,024 non-air) needed 1,593 of 132,480 bricks, 2.2 MB, built in milliseconds. On big-town a 512 x 512 box held 74,692 stored bricks, 75 KB per chunk, and loading (not tracing) was the slow part.
- **Colour.** Textures are converted from sRGB to linear, lighting is done in linear floats, output goes back to sRGB.
- **Camera.** The game's convention: yaw 0 looks south (+z), yaw 90 west, positive pitch looks down, eye 1.62 above the feet, field of view vertical. Framing against the game's FOV 90 "differs a little": not settled.
- **Sun and sky.** An analytic gradient (horizon to zenith) plus a sun disc of 1 degree radius; sun irradiance on a facing surface 3 times the sky's on an upward surface. Defaults azimuth 135, altitude 55; depth 5; no Russian roulette.
- **Determinism.** A counter-based random number from (pixel, sample, seed) makes images identical across runs and thread counts; a feature that draws extra random numbers from its own salted hash keeps older views byte-identical.
- **Plants.** Upright quads (plants, torch planes, fire) lit by their real horizontal normal looked far darker than the game; lighting them with an upward normal (as the ground under them) matched the screenshots.
- **Emitters.** Emission on hit alone is correct but very noisy for small emitters. An extra ray aimed at one emitter near the hit, with bounce hits on those candidates not counted again, fixed most of it. Two numbers were needed per emitter: how bright it looks and how much light it casts (a torch must light the ground near it about as brightly as day; flames and lamps look like their plain texture). The light cast was a near-white of the texel's luminance, not the texel's colour (coloured light turned the ground orange). Night views need thousands of samples: a denoiser is planned for later.
- **Water and glass.** Coverage first: a translucent texel stops a ray with probability equal to its alpha (water 0.65, the game's `water_surface_transparency`); faces between cells of the same medium are skipped. Then Fresnel (Schlick) reflection at every crossing, refraction by Snell's law in water, glass as a thin sheet (no bend). Indices: water 1.33, glass 1.5, ice 1.31. Shadow rays pass water and glass dimmed by coverage only (no caustics). Not done there: absorption with depth, glass exit faces, a checked water corner-height rule.
- **What went wrong.** No tone mapping: bright emitters clipped to white, and bright specks surrounded every torch by day. Emission was per model, not per part (the torch stick glowed like the flame). Water corner heights used another edition's rule, never checked. The lit furnace did not emit.
- **Speed (same machine, 20 threads).** Benchmark view of 4-chunks (1280 x 618, FOV 90, eye 33.5 -56.38 208.5, yaw 180, pitch 45, depth 5): CPU 5.2 million samples per second; the test world at 960 x 540: 16.6 million.

### Block facts from the trial's state pairing (data, not code)

The trial paired every block of its test worlds with a converted copy of another edition and counted the pairs. Facts useful here:
- Door `minecraft:cardinal_direction` east, north, south, west pair with that edition's `facing` north, west, east, south. In that edition a door's slab lies on the side opposite its `facing`, so Bedrock east sits on the south edge: the same as our M2 rule (decision 48, "clockwise from the direction").
- Rails `rail_direction` 6 south-east, 7 south-west, 8 north-west, 9 north-east.
- Piston `facing_direction` 0 down, 1 up, 2 south, 3 north, 4 east, 5 west; dispenser, dropper, hopper, command block 0 down, 1 up, 2 north, 3 south, 4 west, 5 east; observer `minecraft:facing_direction` names its face directly.
- Repeater, comparator, chest, campfire, fence gate `minecraft:cardinal_direction` pair with the same name; bed `direction` 0 south, 3 east; standing sign `ground_sign_direction` 0 to 15 is the rotation in sixteenths.
- Lever `south`/`west` is a wall lever; `up_north_south` and `up_east_west` floor levers. Redstone torch `torch_facing_direction` is the opposite of the facing (our M2 rule: the side that holds it).

These are expectations; each one is still checked against a screenshot in M3.

## Reference screenshots

In the trial's `ref_screenshot/` (109 files). Six name their camera: `4chunk_vanilla_pos<x>,<y>,<z>_fov90_north_noon2886000_<blocks>.png`, world 4-chunks, game FOV 90, facing north (yaw 180), time 2,886,000 = day 120 at tick 6,000 (noon, sun overhead). The position is the feet's block; the eye is at +0.5, +1.62, +0.5. The pitch is not in the name: the trial fitted it by eye with a vertical FOV of 90 (values below). M3 T2 found that the game's FOV 90 matches our vertical FOV 104 when the screenshot is aligned on its crosshair; refitted pitches: b 57, d 26, f 45 (decision 54). Views a and c were fitted by a search over eye, yaw and pitch (decision 55): the eye can sit anywhere in the named block, a flying player's eye up to 1 block higher, and the yaw is only roughly north; e is still to fit, and b, d, f keep the block-centre eye. About 2,559 x 1,230 pixels, each cropped a little differently: align on the crosshair, which marks the view's centre. Every one shows the hand, a position text and sometimes clouds, mobs or a minecart: these areas are left out of any comparison.

| View | Eye (x, y, z) | Pitch | Blocks shown |
| --- | --- | --- | --- |
| a | 51.7, -56.48, 77.1 (fit; yaw 175.25) | 19.75 (fit) | iron and gold blocks, pistons and sticky pistons (several facings, arms), observers (up, sideways), hopper, lit redstone lamp with a wall lever, redstone wire, repeater; grass |
| b | 33.5, -56.38, 208.5 | 45 | repeaters, redstone wire, floor lever, observer, sticky pistons, dispenser; glass tower edge; grass (also the speed benchmark view) |
| c | 18.3, -51.53, 209.1 (fit; yaw 180.5) | 40.5 (fit) | diamond blocks, redstone block, redstone lamps (off), pistons (left and right), sticky piston down, observer, dispenser facing the camera, comparator, repeaters, wire, dirt; far: the pool, dark oak trees |
| d | -1.5, -58.38, 102.5 | 12 | powered rails in a line to the north, cherry standing sign, standing redstone torch (lit); far: builds, piston towers |
| e | 105.5, -58.38, 174.5 | about 15 (fit) | short grass, poppy, oxeye daisy, a tree (log and leaves), far builds; clouds |
| f | 37.5, -26.38, 228.5 | 40 | overview: every build, the pool (still and flowing water), trees, the glass tower with a water column, the grass plain to the render distance |

Other screenshots, camera not named (fitted by eye if used): six of the 4-chunks pool (`4chunk pool *.png`, the trial's pool camera was eye 69.5 -54 190.5, yaw 180, pitch 35, FOV 70); three of test-world (`testworld_vanilla_front_pos5,-60,-3`, `back_pos5,-60,4`, `side_pos_10,-60,-1`: chest, stairs, sign); test-blocks rows (`ironbar,glasspane,fench,wall,door,8sign.png`: doors far and small; `rail.png`: straight, sloped and curved rails; `otherrail,lamp.png`); night views (`overall night glowing.png`, `jack o'lantern (night).png`, `lamp (night).png`, `campfire,torch,redstone_torch (night).png` and others), shot with the classic look (face shading, no shadows), so a path tracer will not match their light exactly.

Which world holds what (census, overworld): 4-chunks has flowing water at depths 1 to 7, wall and standing redstone torches, wall and floor levers, one lit redstone lamp, repeaters and comparators; it has no doors, no curved rails and no furnace or pumpkin. test-blocks to test-blocks5 have doors in four directions, rails 0 to 9, torches on every side and campfires; test-blocks5 adds carved and lit pumpkins and blast furnaces in four directions, glowstone, sea lantern, froglights, shroomlight, lava and water at every depth.

### What 4-chunks still lacks for 0 magenta

`chunkray blocks` on 4-chunks: 61 fallback states, 601 blocks (0.15% of non-air), all visible in views a to d: pistons and sticky pistons with their arms (all six facings), observers, dispensers, hoppers, repeaters and comparators (lit and unlit), beds and the cherry standing sign. test-world: one chest and one standing sign. These shapes come first in M3, before any comparison that counts magenta pixels.

## Open M2 checks as M3 acceptance checks

| Check | Screenshot | How it is judged |
| --- | --- | --- |
| Biome tint: grass | views a to f (top faces near the camera) | Number: in albedo mode the mean colour of a grass-top patch near the camera is within 6 of 255 per channel of the same patch in the screenshot (the game draws top faces at full brightness by day). 4-chunks is all plains |
| Biome tint: leaves | view e, f (tree) | By eye first, then the same patch number on a leaf face seen from above if one is large enough |
| Biome tint: water | view f, pool screenshots | By eye; water colour from the game's `biomes_client.json` |
| Liquid heights | pool screenshots (side and inside) | By eye: steps of flowing water beside the side screenshot, render with the trial's pool camera |
| Closed door side | test-blocks door row | By eye (doors are small there). Expected: the trial's pairing fact above |
| Curved rail turns | `rail.png`, test-blocks | By eye: each curve turns the same way as in the screenshot |
| `cardinal_direction` | views a to c (repeaters, comparators), test-blocks5 pumpkins and blast furnaces, test-world chest | By eye: repeater torches and comparator front, pumpkin face and furnace front on the same side as in the game |
| Torch and lever tilt | views a, b, d (wall and standing redstone torches, wall and floor levers) | By eye: wall torches lean out from the wall, lever handles tilt |
| Emission | view a (lit lamp), d (redstone torch), night screenshots | Which blocks glow: by eye against the night views; numbers: emitter count per world |

Shapes are compared by eye; colours by the patch number; magenta, determinism and speed by counts.

## Design

### `scene`: voxel bricks for a render box

- **Box**: dimension, x and z inclusive ranges, y range with max exclusive (the `Bounds` convention). Chunks in the box are read in parallel through `WorldSource`; one extra cell around the box is read for neighbour contexts.
- **Cells**: each cell becomes one model id of the M2 registry (`Registry::cell_in`: layer 0, layer 1 and neighbour context). The edition-specific part (context rules) stays in `bedrock`; `scene` receives a function from (cell, neighbours) to model id, so it never sees Bedrock types.
- **Bricks**: the box is cut into 8 x 8 x 8 bricks. A top grid holds one `u32` per brick: 0 empty, a flag plus a model id for a brick of one model (stone underground), else an index into a pool of bricks of 512 `u16` model ids (1 KiB each). More than 65,535 cell models is an error. Expected on 4-chunks: 1,593 non-empty bricks at most, fewer stored thanks to uniform bricks.
- **Extras built with the scene**: per column biome tint colours (when biomes exist), the emitter list (cells whose model has an emitting part), counts and a checksum of the grid and pool for repeatable builds.

### `trace`: the CPU reference tracer

- **Camera**: the game's convention above, perspective, vertical FOV. Whether the game's FOV 90 is vertical is settled in T2 by landmark positions in two renders (vertical and horizontal FOV 90) against view b.
- **Walk**: clip the ray to the box, step through bricks (3D digital differential analyser), skip empty bricks, step through cells inside a brick, intersect the cell model's parts (boxes and double-sided quads) in cell coordinates, nearest hit wins. Texel lookup in the M2 atlas at level 0, nearest texel; cut-out parts discard texels with alpha below one half.
- **Modes**: `albedo` (first hit's texel times tint, no light), `path` (sun, sky, emitters), later `normal` and `depth` if a check needs them.
- **Determinism**: one pixel is computed by one thread with its samples in order; random numbers come from a counter-based hash of (seed, pixel, sample, bounce, use). Same settings give the same bytes for any thread count.
- **Path**: diffuse surfaces, cosine-weighted bounces, the sun sampled directly (a cone over its disc) with a shadow ray, sky gradient on escape, the sun disc seen only by camera and mirror rays, depth 5 by default. Upright quads use an upward shading normal. Sun from `--time <ticks>` (6,000 = noon, overhead) or `--sun-azimuth`, `--sun-altitude`.
- **Emitters**: `Material::emission` per part, from our own table of emitting blocks with the game's light levels (facts). Two numbers as in the lesson: seen brightness and cast light; cast light is a near-white times the texel luminance. First emission on hit, then one aimed ray per hit at an emitter chosen from the cells near the hit, bounce hits on those candidates not counted again.
- **Water and glass**: coverage by texel alpha times the part's opacity (water from `biomes_client.json`), same-medium faces skipped, then Fresnel (Schlick) mirror and Snell refraction in water, thin glass; own salted random numbers so views without them stay byte-identical. Water corner heights get our own rule from neighbours, checked against the pool screenshots.
- **Tone mapping and exposure**: linear radiance times `2^exposure`, then a filmic curve on each channel (a published closed-form fit, our own code), then sRGB. `--tone none` keeps clamp only (for checks).
- **Output**: 8-bit sRGB PNG; 16-bit PNG (the same tone-mapped image at 16 bits, through the `png` crate already in the tree); EXR with linear radiance before exposure (32-bit float RGB).
- **Counts printed by every render**: size, samples, time, samples per second, magenta pixels (pixels whose first hit is a fallback part, counted from the hit, not the colour), checksum of the image bytes.

### Biomes and tint

- Bedrock stores 3D biomes in the `Data3D` chunk record (to be checked on the test data in the task: a 512-byte height map, then per sub-chunk from the bottom a palettised 16 x 16 x 16 grid of numeric ids, with a marker meaning "same as the section below"). M1 left biomes as a placeholder.
- Numeric id to name: no game file holds the numbers. A small table typed from public Bedrock documentation as facts (the trial did the same; 87 ids) is the only source found (no official file holds the numbers). Deferred to M4 (decision 51): M3 tints a render with one biome chosen by name, default plains, which covers every M3 test world.
- Climate per biome from the game's behaviour pack `biomes.brarchive` (71 files, `minecraft:climate` temperature and downfall, `minecraft:map_tints` for swamp-like overrides); grass and foliage colours from the colour maps by temperature and downfall; water colours and transparency from `biomes_client.json`. All read at run time.
- Blend (M4): mean over the 5 x 5 columns around (the trial's choice, a first guess; the game's blend radius is checked later on a biome border in big-town).

### New dependencies

- `exr` 1.74.3, BSD-3-Clause (on the allow list), default features off, for EXR output. Its dependencies are checked by `cargo deny` in the task.
- Nothing else: `png` (16-bit) and `rayon` are already in the tree.

## Open questions

1. The numeric biome id table: deferred to M4 (decision 51). Choices then: the community wiki's table, or ids found in-game with `/locate biome` and read back by ChunkRay.
2. Extra screenshots would make the weak checks strong: the door row, the curved rails and a wall torch close up, with the camera in the file name as for 4-chunks. Optional.
3. Sign text and the minecart, cow and sheep in views a to d are not drawn in M3; their areas are left out of comparisons.
