# M7 design: the isometric view

Written 2026-12-23 (M7 T1, decision 155). The whole world seen from above at an angle, live in the window.

## What the user gets

Parallel rays looking down at 30 degrees, from four sides (yaw 45, 135, 225, 315), at the map's zoom levels: 16 pixels per block down to 4 blocks per pixel. The same blocks, water, glass, shadows and lamps as in a finished render, because the same tracer draws it. Quick light while the view moves, path samples when it rests.

## Route: trace the bricks that can be seen

| Route | Kept or dropped |
| --- | --- |
| Trace the visible bricks with the GPU tracer we have | **Chosen.** One renderer for the preview, the final render and this view; water, glass, tints and light come for free; no mesh, no sorting; the picture can be checked pixel by pixel |
| A mesh of the visible faces, rasterised | Dropped. A second renderer with its own light, water and glass, always a little different; tens of millions of faces for the town |
| Trace full regions | Dropped. About 65 MB per town region, most of it caves no ray from above reaches |
| A height field from the map's data | Only for worlds larger than the graphics memory, later: it repeats the roof's colour on walls |

## Which bricks are seen (T1a, `crates/iso`)

One pass per direction, layer by layer from the top, over a bitmap of 4 x 4 sub-cells per column: a bit is a ray still alive. In a layer the bits move by 4.899 sub-cells along x and z (whole steps, rounded so that rays stay straight), mark the cells they are in and die in full opaque cubes. A brick with a marked cell, or within one cell of one, is kept whole; every other brick becomes one uniform black cube. Work on 64-bit words; about 1.2 s per region on one thread. A margin of 32 blocks from the neighbours stands for the rays coming in over the sides; more margin saves little (64: 3% less).

Measured on the town world (machine with 20 threads):

| | Bricks before | Kept | Time |
| --- | --- | --- | --- |
| 16 regions of the town | 732 MB | 155 MB (21%) | 5 s |
| Whole overworld, 179 regions | 3448 MB | 1147 MB (33%) | 38 s |
| Median and largest region | | 6.3 and 15.9 MB | |

**Check:** `chunkray iso-check` draws an area from the full scene and from the kept bricks: 0 pixels different in all four directions at 1, 2 and 4 pixels per block on six areas (4-chunks, town, forest hills, cliffs, two more of the town). Pixels whose ray would first meet a block outside the area are left out and counted.

**Found on the way:** the GPU walk lets a parallel ray that starts more than 1000 blocks away slip through an edge now and then (`f32`; 1 pixel of 5.4 million). Rays must start near the blocks: at the plane of the highest loaded block.

## Parts

1. **Cache per region** (`crates/iso`): the kept bricks with a palette of cells (states and neighbour context, so that no world is needed to make the models), the biome of each column with the blend's margin, the world's stamp and the format as in the map's cache. 512 x 512 blocks, the map's regions.
2. **Many regions on the GPU** (`crates/gpu`): a table of regions; each region has its own top grid, column tints and emitters (candidates of an aimed ray lie within 32 blocks, so a region with its margin has all it needs); the bricks of all regions share the pages of one pool with a free list; models, parts, faces and atlas grow as new blocks appear. The walk, the hit and the light stay the shader code there is; only the few functions that find a brick, a column's tint and a region's emitters get a second form. Column tints as an index per column into a table of colours (1 MB per region in place of 5).
3. **Light:** path samples as in the preview. While moving: sun with one shadow ray, sky by the face's direction, no noise. The preview of M6 can use this too: today it shows flat colours while moving.
4. **Tiles, as on the map** (`crates/project`). With parallel rays a move of the view only shifts the picture, so the view is cut into tiles of 512 x 512 pixels that stay right while the user pans: a tile belongs to dimension, height cut, side (yaw), zoom level and time of day. The plane of the tiles has its axes along the picture's right and down; a point P lies at (P . right, -P . up) blocks on it. A tile is drawn first with the quick light as soon as its regions are loaded, then with path samples, the tiles nearest to the middle first; finished tiles are kept like the map's. Regions are loaded for the tiles at hand and the farthest are dropped when the budget of graphics memory is used up, so that the size of the world does not matter.
5. **Window** (`crates/gui`): tab "Isometric" beside "Map", on the map's screen: the same zoom levels, pan, status bar, dimension and height scale, with buttons to turn by a quarter and the time of day strip; the place is shared with the map.

A tile at 1 pixel per block needs about 6 regions, at 4 blocks per pixel about 40 (300 MB). At 8 and 16 blocks per pixel a tile is made from the four tiles of the level before.

## Tasks

| Task | What | Acceptance |
| --- | --- | --- |
| T1 (done) | the pass, `iso-scan`, `iso-check`; larger brick pages (M6 T11e) | above |
| T2, T3 (done) | region files; `iso-check` from the cache, across region borders | whole overworld 74 MB, loaded in 0.56 s, the same bytes twice; 0 pixels different |
| T4 (done) | regions on the GPU: add, remove, draw albedo and path samples; `chunkray iso` | 0 pixels different from the one-box scene; 33 regions at 1920 x 1080 in 15 ms, 74 regions in 14 ms; a region is prepared in 40 ms and added in 3 ms |
| T5 (done) | a fault in the GPU walk, found by T4's check against the CPU (decision 160) | from 1.3% to 0.02% of the pixels |
| T6 (done) | lamps in region scenes (aimed rays); quick light: one picture without noise from sun, one shadow ray, sky and glow | equal to the one-box scene; next to 256 samples, looked at; time |
| T7 (done) | the tile maker | tiles joined equal `chunkray iso`; first picture and full picture, cold and warm; memory stays below the budget |
| T8 (done) | tab in the window | frames 16 ms (95%) while panning; screenshots |
| T9 | proof: the town from four sides (done, decision 165), then the user tries it | against the CPU tracer |

## Open

- The Nether: lava does not stop rays, so a lava sea keeps everything below it; its roof hides all. It needs the height cut first (as the map does it).
- Where a region file is made while the user waits (1.7 s of one thread), the tile shows nothing until then; the map's colours could stand in.
