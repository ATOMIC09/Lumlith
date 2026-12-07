# Architecture

How the code is meant to fit together. This file is updated as each crate lands, so it always describes the code as it is. Built so far: `world` (M0 T1), `cli` (M0 T2 onward; depends on `world` and `bedrock` until `project` exists), `bedrock` (M1; pack stack and block textures in M2), `blocks` (M2: face texture types, models of boxes and quads, materials, families, registry keyed by cell and neighbour context, model sheet, texture atlas).

## Data flow

```text
world source (bedrock, synthetic)
  -> region stream (32 x 32 chunks, parallel, nearest first)
  -> per-region data: map columns | isometric surface | 3D voxel bricks for a box
  -> region cache (format version, checksum)
  -> renderer: CPU reference (truth) | GPU (checked against it)
  -> out/ (images) or the window
```

## Crates

| Crate | Job | Depends on |
| --- | --- | --- |
| `world` | Edition-neutral types (block state, chunk, region, dimension, biome), the `WorldSource` trait, the synthetic world | — |
| `bedrock` | Snapshot copy, read-only database reader, chunk decoding (both block layers), NBT, `level.dat`, world discovery, the game's pack stack and block data | `world`, `blocks` |
| `blocks` | Models (boxes and quads), materials with per-part flags, shape families, registry of states, texture atlas | `world` |
| `stream` | Region scheduler, parallel scan, caches | `world` |
| `scene` | 3D voxel bricks (8 x 8 x 8) for a render box, emitter list | `world`, `blocks`, `stream` |
| `trace` | CPU reference path tracer and the check commands | `scene`, `blocks` |
| `map` | Column scan, CPU reference map, shading and shadow rules | `stream`, `blocks`, `trace` (icons) |
| `iso` | Surface scan and mesh (M7) | `stream`, `blocks` |
| `gpu` | `wgpu` device, path tracer, map and isometric pipelines | `scene`, `map`, `iso` |
| `project` | Scene files, render queue, settings | the renderers |
| `cli` | The `chunkray` command | `project` |
| `gui` | The window (egui on `wgpu`) | `project`, `gpu` |

The renderers never see Bedrock types: everything crosses through `world` and `blocks`, so another edition needs only its own reader crate.

## Conventions

- Coordinates: x east, y up, z south. Chunk = 16 x 16 columns; region = 32 x 32 chunks (floor division, so chunk -1 is in region -1).
- Block index in a section: `(y << 8) | (z << 4) | x`; biome index in a chunk: `(z << 4) | x` (decision 22).
- Every cache file starts with a format version; a changed format bumps it and old files are rebuilt.
- Every check command prints counts and a checksum.
- Renders, dumps and reports go to `out/`.
- Tests that need real data read the test data folder from the environment variable `CHUNKRAY_DATA` (decision 18) and skip with a message when it is unset.

## How to verify a change

Planned: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace`, `cargo deny check`, plus the milestone's check command.
