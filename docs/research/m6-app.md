# M6 research: the app

Checked 2026-12-22 at `e86fc86`, release build, RTX 3070, 20 CPU threads. "Bar" and "estimate" mark numbers that are not measured.

## What the trial proved (facts and lessons)

- A map window drew its frames in 0.8 to 2.3 ms with at most 256 regions on the GPU and a worker loading the nearest first.
- Controls that worked: wheel to zoom, right drag to pan, left drag for the box.
- A window with a scripted mode (run N frames, save a screenshot, exit) can be reviewed without a person.

## Libraries

| Crate | Version | Licence | Note |
| --- | --- | --- | --- |
| `eframe`, `egui`, `egui-wgpu`, `egui-winit` | 0.38.1 | MIT OR Apache-2.0 | needs `wgpu` 30 and Rust 1.95 (here 1.99.1) |
| `winit` | 0.30.13 | Apache-2.0 | comes with `eframe` |
| `wgpu` | 30.0.2 | MIT OR Apache-2.0 | `gpu` is on 31.0.1 today |

- **`wgpu` 30 against 31:** one field has to go from `gpu`'s code. Five images are byte-identical (albedo b, path b, night, whole overworld map, spawn at 16 pixels per block) and view b runs at the same speed. The `gpu` test suite has not been run on 30.
- **Sharing the device:** `egui-wgpu` lets the app choose the adapter (`native_adapter_selector`, given the window's surface) and the device's limits. Our own rule can then pick a card that can also show the window, and `gpu` uses that device.
- **Fonts:** egui's default fonts fail `cargo deny` (OFL-1.1 and Ubuntu-font-1.0 are not allowed). Without default features, with `wgpu`, `wayland` and `x11`, the check passes. The app then has no font of its own. Choices: (A) load the system's interface font at start; (B) ship an open font. B is a file from another project, which decision 2 excludes unless the user allows it. **The user chose A (decision 120).**
- **Not needed:** a file dialog crate. A world folder outside the default place can be dropped on the window or given on the command line. `serde_json`, already used, serves scene files.

## Measurements

**Opening a world:** listing 165 ms; snapshot plus open of big-town (275 MB) 1.2 to 1.3 s.

**Map tiles** of 512 x 512 pixels, shaded, big-town, from the disk caches:

| Zoom | Regions | Upload | Draw |
| --- | --- | --- | --- |
| 16 px per block | 1 | 26 ms | 2.1 ms |
| 4 px per block | 1 | 10 ms | 1.5 ms |
| 1 px per block | 1 | 10 ms | 1.4 ms |
| 4 blocks per px | 13 | 22 ms | 21 ms |
| 16 blocks per px | 103 | 99 ms | 101 ms |

A cached region loads in about 0.02 s; an uncached one took about 0.16 s.

**3D start-up**, 1280 x 720, whole command: 256 box 2.5 s, 512 box 3.9 s, 1024 box 9.1 s. Of that the scene build is 44 / 178 / 683 ms and the GPU upload 20 / 36 / 139 ms.

**3D speed in big-town** is far below the figure of decision 115. Box 512 x 384 x 512, 1280 x 720, 46,264 emitter cells, million samples per second:

| View | GPU | CPU | Ratio |
| --- | --- | --- | --- |
| A: eye 0 120 0, yaw 180, pitch 30 | 9.2 | 5.9 | 1.6 |
| A without aimed rays | 10.4 | 6.4 | 1.6 |
| B: eye 0 75 0, yaw 90, pitch 10 | 6.6 | 4.9 | 1.3 |
| B without aimed rays | 8.2 | 5.8 | 1.4 |

The 7.5 times of decision 115 holds for view b of 4-chunks, a small box. What the sweep of view A shows (GPU, no aimed rays):

- by bounce depth: 0 gives 64, 1 gives 24.8, 2 gives 16.8, 5 gives 10.4;
- by box: 128 gives 34, 256 gives 13.5, 512 gives 10.4; from y 50 up 15.1, and 39 when looking up;
- the card is fully busy (99%, 1995 MHz, 85 W), so it is not waiting for the CPU;
- albedo takes 14.3 ms for the 512 box.

So the time goes into bounce rays and grows with the box. The cause is **not proven**. Candidates: scattered memory reads in the pool, long walks through bricks, and rays of uneven length held together in one loop. M6 T3 measures it before anything is changed.

## Design

- **Crate `project`.** `cli/src/main.rs` (2,695 lines) holds the steps from a world to an image. They move to `project`, used by both the command and the window, so both give the same bytes.
- **Window layout first.** Mockups come before any window code, because they settle the layout as well as the colours.
- **Map = tiles kept on the GPU.** 512 x 512 pixel tiles, drawn by the same shader as `chunkray map` into textures; panning only moves them.
  - Zoom moves in whole levels, 16 pixels per block to 16 blocks per pixel (nine), so texels are always sharp and equal the command's. Until a level's tiles arrive, the old level is shown scaled.
  - A 1920 x 1080 view needs at most 20 tiles, 1 MiB each. The cache holds 256 and drops the least recently used.
  - A worker loads regions, nearest first; tiles that have left the view are cancelled.
- **Preview = albedo while moving, path when still.** Albedo costs 14 ms in the town, so camera moves need no lower resolution. When the camera rests, path samples add up and are shown after each batch.
- **One queue, short batches.** The window and the renderers share one GPU queue, so a long batch delays the next frame. One path sample of the town takes 100 to 140 ms, so a batch must be able to cover only some rows. Bar: 20 ms per batch while the window is open.
- **Render queue.** One job at a time, in the app's process, with progress in samples and a cancel button. The preview pauses while a job runs.
- **Scene file.** JSON with a format version: world, dimension, box, camera, time, biome, water and output settings. `chunkray render --scene <file>` gives the same bytes as the app.
- **Scripted mode.** `--script <file> --screenshot <png>` plays clicks and drags without a person; every window task is reviewed with it. Its screenshots show game textures, so they stay in `out/`.

## Risks

- The preview in a big town stays noisy for seconds if T3 finds no large gain: at 120 ms per sample, 64 samples take about 8 s.
- A batch limited by rows must give the same sums as whole images; T6 checks this byte for byte.
- Worlds are read with the game closed. How to detect a running game is not known yet; M6 T8 has to find out, or the picker has to say it in one line.
- Only Windows with this RTX 3070 (and compute on the Intel UHD 770) has been tried. Linux and macOS windows stay unproven in M6, and the default worlds folder is known only on Windows.
