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
4. **Loading by view** (`crates/project`): the regions the view touches, nearest first, on a worker; a budget of graphics memory (a quarter of the card's, at most 2 GB); the farthest are dropped first; a region that does not exist is empty.
5. **Window** (`crates/gui`): tab "Isometric" beside "Map": pan, zoom at the pointer, turn by quarter turns, dimension, height cut, time of day; the place is shared with the map.

At 4 blocks per pixel a window of 1280 x 914 touches about 150 regions (1 to 1.5 GB). Where the budget ends, zooming out ends; a coarser level is a later step.

## Tasks

| Task | What | Acceptance |
| --- | --- | --- |
| T1a (done) | the pass, `iso-scan`, `iso-check` | above |
| T1b = M6 T11e | larger brick pages, so that more than 512 MB of bricks fit | a box of 2048 x 384 x 2048 renders |
| T2 | cache files | whole overworld: time, size, the same bytes twice; a loaded region equals a fresh one |
| T3 | `iso-check` from the cache, across region borders | 0 pixels different |
| T4 | regions on the GPU: add, remove, draw albedo and path samples | equal to the one-box scene, 0 pixels; frame times |
| T5 | command `chunkray iso`: a PNG of an area from a direction | town picture, time |
| T6 | quick light while moving | next to 256 samples, looked at; frame time |
| T7 | loading by view with a budget | town view cold and warm; memory stays below the budget |
| T8 | tab in the window | frames 16 ms (95%) while panning; screenshots |
| T9 | proof: the town from four sides, then the user tries it | 0 pixels against the CPU tracer |

## Open

- The Nether: lava does not stop rays, so a lava sea keeps everything below it; its roof hides all. It needs the height cut first (as the map does it).
- Worlds larger than the budget at the farthest zoom: a coarser level.
