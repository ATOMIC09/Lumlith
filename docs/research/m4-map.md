# M4 research: the 2D map

Written 2026-12-17 by the main session, after M3 was accepted (decision 85). Sources: the trial's `docs/lessons.md`, `docs/research/2d-map.md`, `2d-map-renderer.md` and its decisions 68 to 149 (read for facts and lessons only), ChunkRay's own code and decisions, the game's files. No code is taken from anywhere.

## What the trial proved (facts and lessons)

Its first idea, drawing the map with the path tracer through an orthographic camera, failed on a big world: 75 KB and 56 ms per chunk to load, 3.7 GB for the whole overworld. Its second design worked and was accepted by the user:

| Part | What it did | Numbers on big-town (older save, 48,946 chunks) |
| --- | --- | --- |
| Column scan | Per column, top down: the first non-base block (overlay), the first full opaque block (base), their heights, the biome | 0.95 ms per chunk on 20 threads, 48 s for the overworld, 1.86 sub-chunks read per chunk |
| Region cache | One compressed file per 32 x 32 chunks with a world stamp and a format version | 492 bytes per chunk, 24 MB for 179 regions; a run from the cache 0.8 s |
| Icons | A 16 x 16 top-down picture of each model, traced by the CPU tracer on one cell, with mips down to 1 pixel (the block's mean colour) | 1,111 icons in 0.5 s |
| Shading | Slope from the heights of neighbouring columns; shadow by stepping towards the sun in the height field | Whole overworld at 4 blocks per pixel: 6.6 s shaded, 275 MB of memory |
| Check | `map-check`: the same area drawn by the map and by the 3D tracer straight down in albedo, columns compared | Whole overworld 8,304 of 12.3 million columns off (0.07%), later 25,531 after the waterlogged fixes |

Lessons that cost time there:

- **The stored height map is not the top of the blocks.** A scan that starts from it must start 2 sub-chunks higher (margins 0 and 1 gave different columns).
- **Edge-on models vanish from straight above.** Flowers, wheat and other cross plants are hit by no straight-down ray; drawn that way about 5,000 pixels of spawn were holes. The trial drew those icons with slightly tilted rays, and kept such a block only when the block under it is a base (so hanging vines show the ground, a vine over leaves shows the leaves).
- **Neighbour-derived shapes matter from above** (fence connections, water slopes, stair corners). The trial's first icons used the raw state and disagreed with the 3D view.
- **Most remaining differences were water over waterlogged plants**: the trial's reader saw only block layer 0 until late (decisions 139 to 149). ChunkRay reads both layers from the start and its scene already resolves waterlogged cells, so this class should not appear.
- **Biome tint per column**, blended over the 5 x 5 columns around, needs 2 columns from the neighbouring regions; the scene, the map and the isometric view must read the biome at the same place (the column's highest block, decision 144 there).
- **The user's verdicts on the look** (facts about what was accepted, not code): the shaded map was "good enough to be a map"; slope `clamp(1 + 0.6 (dot(n, s) / s.y - 1), 0.75, 1.25)` from one-sided height steps, a step above one block counting as 0; a fully shadowed column times 0.55, shadows stepped at most 32 blocks; sun azimuth 135, altitude 55. Water darkened by depth looked better far out, the lake bed showing through looked better close up.
- **Nether**: start each column at the first air below the roof; a column solid to the bottom is empty.

## What ChunkRay already has

- **A much faster reader.** The census streams every sub-chunk of big-town's overworld in 1.8 s (decision 35); a 512 x 512 scene around spawn (1,024 chunks, full height) builds in 0.6 s (M3 T1). Reading whole chunks for the whole overworld would take about 30 s on 20 threads; reading only the top sub-chunks of each chunk should take a few seconds. To be measured in T3.
- **Edition rules behind an interface.** `scene::CellRules` turns a cell's two layers and its neighbours (one block around) into a model context; `bedrock::BedrockRules` implements it, including water corners and waterlogging. If the map resolves its cells with the same rules, a map column and the 3D scene name the same model by construction.
- **The reference tracer** (`trace`): part intersection, atlas texel lookup, coverage of see-through texels, same-medium faces skipped, albedo and path modes. No orthographic camera yet.
- **Biomes**: numeric ids per cell (`bedrock::biomes`), and per biome name the grass, foliage, dry foliage and water colours from the game's files (`bedrock::tints`). Every render is tinted with one biome (`--biome`, default plains).
- **`flate2`** 1.1.11 (MIT OR Apache-2.0) is already in `Cargo.lock` through `png`; it can compress the cache with no new crate in the tree.

## The biome id table (open, the user's decision)

The map needs, for each numeric biome id in a world, the biome's name, because the game's files give colours by name. Checked again on 2026-12-17:

- No file of the installed game holds the numbers: not the behaviour or resource packs, not `data/definitions` (only feature rules), not `biomes_client.json`.
- The world's own `BiomeData` record holds ids with a snow value, no names (trial decision 134).
- Mojang publishes no numeric list; a web search finds only community lists (a wiki under a non-commercial licence, other projects' data files).

Options:

| | How | Cost | Risk |
| --- | --- | --- | --- |
| A | Our own small data file of id and name (about 90 lines), typed from the public lists as facts; checked by program: every id in big-town has a name, and the ids in `BiomeData` carry the game's own snow value of the biome of that name | One small task | Decision 2 says no data from other projects; a list of numbers and names is facts, but this is the user's call |
| B | Ids found in-game: the user stands in each biome (`/locate biome`), ChunkRay reads the id there | The user's time: 58 ids in big-town alone | None |
| C | No names: keep one biome for the whole map as in M3 | None | Savanna, swamp, desert and snow colours wrong on the map and in 3D |

Recommended: A, with B for a few spot checks if the user wants them. The per-column tint task (T8) is last in the plan so the question does not block the rest.

## Design

### Principle: the map is what a straight-down ray of the reference tracer sees

The map is a cheap form of one 3D picture: the scene seen from straight above through a parallel camera, in albedo. Everything the map draws is checked against that picture, column by column (`map-check`, T6). Shading is the map's own rule, checked by eye against the same view in path mode.

### Crate `map` (edition-neutral)

Depends on `world`, `blocks`, `scene` (for `CellRules` and the cell type) and `trace` (icons). The Bedrock part stays the rules already in `bedrock`.

- **Column scan.** For one chunk, cells are visited from the top of the column down. Each cell's model is resolved with the scene's `CellRules`, so contexts (fences, stairs, water corners, waterlogging) match the scene. A cell becomes a **layer** when its model's top-down icon is not empty; a cell of the same medium as the layer above it (water under water) is skipped, as the tracer skips same-medium faces. The scan stops at the first layer whose icon covers every texel fully (the **floor**), or after 4 layers (counted). Each layer keeps the cell key (layer states plus context, so the cache does not depend on registry order) and its y. The column keeps its biome id at the top layer's y.
- **Reading less.** First version: whole chunks through `WorldSource::read_chunk`, measured. Only if that is too slow, a partial read (top sub-chunks first, starting 2 sub-chunks above the stored height map) is a separate task.
- **Edge-on models.** A layer whose straight-down icon is empty is dropped (it is not seen from above, in the map or the reference). Whether to show plants anyway with a tilted icon, as the trial did, is decided after T5 on the picture: it would make flowers visible but break exact agreement with the reference, so `map-check` would count them apart.
- **Regions and cache.** A region is 32 x 32 chunks. One file per region, `out/mapcache/<world>/<dim>/r.<x>.<z>.map`: format version, world stamp (database `CURRENT` and manifest name), a palette of cell keys, then per column the layer count, layers and biome id; compressed with `flate2`; checksum printed. A region is scanned whole or not at all.

### Icons from the tracer

`trace` gets a function that traces one cell's model from straight above with a parallel ray per texel (16 x 16, one ray through each texel centre), using the same intersection, texel lookup and coverage as the walk: an RGBA icon in linear colour with coverage as alpha, the tint left out and kept as a tint kind per texel (so biome tint can be applied per column). Mips by 2 x 2 means weighted by coverage, down to 1 pixel, the block's mean colour. An orthographic camera in `trace` makes the reference picture; at 16 pixels per block its rays pass through the same texel centres as the icons, so a single-cell scene seen from above must give the icon's bytes exactly.

### Drawing (CPU reference)

At p pixels per block (1, 2, 4, 8 or 16; mip level chosen by p): per pixel, the column's layers are composited front to back over their icons, tinted, then shaded. A zoom below 1 pixel per block averages columns. The trial's water-by-depth rule is kept as an option, because the reference albedo shows the lake bed with one water layer.

### Shading

Per column a solid height (the top of the first layer covering at least half its icon) and the floor height. Slope and shadow rules start from the user-accepted trial values above; the sun from `--sun-azimuth` and `--sun-altitude` as in `render`. Checked by eye beside the orthographic path-traced view of the same area (the shadows should fall the same way and have the same lengths).

### Commands

- `chunkray render ... --ortho <blocks across the image height>` (T1).
- `chunkray icons <world> --box ... [--out]` writes an icon sheet (T2).
- `chunkray columns <world> [--dim] [--region rx rz]` prints chunks, columns, layer counts, time, checksum (T3).
- `chunkray map <world> [--dim] [--area x0 z0 x1 z1] [--ppb p] [--shade] [--out]` draws from the cache, scanning missing regions; prints time, cache size, regions scanned and loaded, checksum (T4 on).
- `chunkray map-check <world> --area ...` prints columns compared and off, and the worst columns (T6).

### Not in M4

The GPU map (M5), the window and the dragged box (M6), the isometric view (M7). The nether's under-roof start and a Y-cutoff are in T9; the End is drawn from the top like the overworld.

## Open questions

1. The biome id table (above).
2. Plants from above: invisible as in the reference, or tilted icons (after T5).
3. Whether the whole-chunk read is fast enough (T3 measures; the goal is the whole overworld scanned in under 30 s).
