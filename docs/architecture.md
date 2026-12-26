# Architecture

How the code is meant to fit together. This file is updated as each crate lands, so it always describes the code as it is. Built so far: `java` (1.2.0: Java Edition's worlds and game files), `world` (M0 T1), `cli` (M0 T2 onward; its check commands use the lower crates directly), `project` (M6 T4: finding and opening worlds and packs, loaded scenes, render jobs and map jobs with progress and cancel, scene files; M6 T11 and T12: `Preview`, one box held on the GPU and drawn without a read-back, and `RenderQueue`, renders one after the other on a thread of its own), `gui` (M6 T8 to T13: the window), `iso` (M7: which bricks can be seen from four sides at an angle, region files; `iso-scan`, `iso-check`), and for the isometric view `gpu::RegionScene` (many regions on the GPU), `project::IsoTiles` (the tile maker), `project::IsoPlane` (the plane its tiles lie on), `bedrock` (M1; pack stack and block textures in M2), `blocks` (M2: face texture types, models of boxes and quads, materials, families, registry keyed by cell and neighbour context, model sheet, texture atlas), `scene` (M3 T1: the voxel bricks of a render box, built through caller-supplied edition rules; `bedrock::scene_cells` holds the Bedrock rules), `trace` (M3: pinhole and orthographic cameras, brick and cell walk, albedo and path modes, biome tint per column, top-down icons; `blocks::surface` holds the face texture and tint rules shared with the model sheet and the map), `map` (M4: column scan through the scene's cell rules, region cache, flat, textured and shaded drawing, biome tint per column, `map-check` against the tracer; the Bedrock side of its `MapModels` trait is `project::map_models`).

## Data flow

```text
world source (bedrock, java, synthetic)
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
| `bedrock` | Snapshot copy, read-only database reader, chunk decoding (both block layers), NBT, `level.dat`, world discovery, the game's pack stack and block data, the Bedrock cell rules for `scene` | `world`, `blocks`, `scene` |
| `java` | The same for Java Edition: region files and NBT, finding worlds and installed versions, the game's files (models, pictures, colours, names, letters), shapes the files do not hold, what stands in frames, on signs and on stands, the Java cell rules for `scene` | `world`, `blocks`, `scene` |
| `blocks` | Models (boxes and quads), materials with per-part flags, shape families, registry of states, texture atlas | `world` |
| `stream` | Region scheduler, parallel scan, caches | `world` |
| `scene` | 3D voxel bricks (8 x 8 x 8) of cell model ids for a render box (top grid, brick pool, model table, checksum), emitter list later | `world`, `blocks` (`stream` later) |
| `trace` | CPU reference tracer: camera, brick and cell walk, albedo mode (path mode later), PNG output, the check commands | `scene`, `blocks` |
| `map` | Column scan (up to 8 see-through layers and a floor per column, biome id), region cache (`out/mapcache/<world>/<dim>/r.<x>.<z>.map`, zlib), CPU map (flat, textured 1 to 16 pixels per block, shaded), biome tint per column, start rules (top, under the nether roof, height cut), `map-check` | `world`, `blocks`, `scene` (cell rules), `trace` (icons) |
| `iso` | Surface scan and mesh (M7) | `stream`, `blocks` |
| `gpu` | `wgpu` device, path tracer (`PathSession`: samples added in short batches of rows, sums kept on the GPU), map (`MapPainter`: regions painted into tiles) and isometric pipelines | `scene`, `map`, `iso` |
| `project` | What the command line and the window share: folders, opening a world (a snapshot copy when it lies in a worlds folder) and the packs, errors without option names; `LoadedScene` (a box ready for tracers), `RenderJob`, `MapJob` and `JobState` (stage, progress, cancel), jobs on a device that is already open, world pictures and dates, the Bedrock map models, `MapTiles` (map tiles made step by step, cache of 256), a map cache folder for each world, a scene for a box and the folder scenes are saved in, `SceneFile` (a saved view as JSON), `settings` (what the window remembers), the size and the emptying of the map caches | `world`, `bedrock`, `java`, `blocks`, `scene`, `trace`, `map`, `gpu` |
| `cli` | The `lumlith` command, its option texts and its check commands | `project`, and the lower crates for the check commands |
| `gui` | The window, program `lumlith-app` (`eframe` on `wgpu`): `layout` (the wall, a pure function), `wall`, `pictures` and `scan` (workers), `opening` (states and worker), `opened` (the top bar of an open world), `view` (the arithmetic of the map view), `map_worker` (makes the tiles on a thread), `shelf` (the tiles and column heights the window holds), `map_screen` (draws and moves the map), `column` (dimension and height scale), `status` (position, length bar, zoom), `iso_screen`, `iso_worker` and `iso_pick` (the isometric tab, its tiles and the block under the pointer), `render_box` and `box_view` (the box: arithmetic and drawing), `save` (scene files), `box_settings` (camera, time, size and samples of a box), `fly` (the arithmetic of the preview's camera), `preview_worker` and `preview_screen`, `time_strip`, `output_fields`, `renders`, `queue_view` and `queue_host` (the render queue), `card` (trouble with the graphics card: the window opens again with what `app/carry` holds), `focus` (keyboard), `text` and `pixels` (where letters and lines stand), `script` (drives the window from a file and saves screenshots), `about` (the first screen's top bar and the panel under the name), `newer` (asks for the newest release at the start), `source` (the address of the source, given by the build and in no file), `scene_open` (opens scene files), `saving`, `folder_field` and `ask_path` (where files go, the system's window for choosing), `fonts` (the system's font), `theme` (colours and sizes of `design.md`) | `project`, `gpu` |
| `xtask` | Not part of the programs: writes the list of library licences, builds the two programs of a release without paths of this computer in them, and the installer, a Windows Installer package written with the crates `msi` and `cab` | — |

The renderers never see the types of an edition: everything crosses through `world` and `blocks`. Which edition a world and its game files belong to is known in one place, `project::edition`; everything above it asks there.

## Conventions

- Coordinates: x east, y up, z south. Chunk = 16 x 16 columns; region = 32 x 32 chunks (floor division, so chunk -1 is in region -1).
- Block index in a section: `(y << 8) | (z << 4) | x`; biome index in a chunk: `(z << 4) | x` (decision 22).
- Scene bricks: 8 x 8 x 8 cells starting at the box minimum, cell index `(y << 6) | (z << 3) | x` in a brick, top grid ordered x fastest, then z, then y; scene id 0 is air.
- Every cache file starts with a format version; a changed format bumps it and old files are rebuilt.
- Every check command prints counts and a checksum.
- Renders, dumps and reports go to `out/`.
- Tests that need real data read the test data folder from the environment variable `LUMLITH_DATA` (decision 18) and skip with a message when it is unset.

## How to verify a change

Planned: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace`, `cargo deny check`, plus the milestone's check command.
