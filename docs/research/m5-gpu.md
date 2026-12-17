# M5 research: the GPU tracer and the GPU map

Written 2026-12-17 by the main session, before M4's acceptance, on the user's go for research only (decision 102). Sources: the trial's `docs/lessons.md`, `docs/architecture.md` section 8 and its decisions 34 to 36, 87, 88 and 140 (read for facts and lessons only), ChunkRay's own code and decisions, and measurements on the test data. No code is taken from anywhere.

The user's answers before the research (decision 102): no GPU code during the research (the first task prints the adapter and limits as its proof); tune and test on this machine's GPU while staying inside `wgpu`'s default limits so other GPUs work; the trial's comparison bar.

## What the trial proved (facts and lessons)

| Part | What it did | Numbers |
| --- | --- | --- |
| Adapter | Chosen by rule: discrete first, NVIDIA first, Vulkan before DX12, never the integrated or software adapter; opened with the adapter's own limits | The RTX 3070 shows under Vulkan, DX12 twice and GL; also Intel UHD 770 and the Microsoft basic driver |
| Tracer | WGSL compute twin of the CPU tracer, built mode by mode, each step compared with the CPU (`gpu-render --compare`) | Albedo: a handful of pixels off (f32 against f64). Path at 256 samples: mean ratio 0.99998 to 1.00003, 0 of 8 x 8 blocks off; 9 to 16 times the CPU, 47 to 250 million samples per second |
| Random numbers | Own 32-bit counter-based hash per pixel, sample and seed; no 64-bit integers in WGSL | Compared by statistics, not pixels (decision 36 there) |
| Batches | Samples added in batches of about 0.2 s; the CPU waits for each before the next | No driver reset on Windows; the image does not depend on the batch size |
| Tables | The GPU uploads the CPU tracer's own tables, so both read the same numbers | Lesson: a second table builder drifts |
| Map | Icon atlas (64 per row, 5 mip levels, `textureLoad`), per-region column textures, height texture with a 33-block halo, tint textures | Unshaded 0 pixels off; shaded at most 535 of 4.2 million pixels off by 1 of 255; 2048 x 2048 in 0.03 to 0.08 s against 1.8 s on the CPU |

Lessons that cost time there:

- **Speed varied 29 to 41 million samples per second between runs** of one view, cause unknown. Report the median of three runs.
- **Several tests creating a GPU device at once stalled.** GPU tests need one shared lock.
- **Per-region tint textures of 4 MiB** made the GPU map heavy (1 GiB for 256 regions).
- **Each feature was slower on the GPU than expected** (liquid parts 11%, reflection 5%), never isolated. Measure speed after every task.
- **Shaders cannot print.** Every step must be small and compared exactly where it can be.

## What ChunkRay has now (measured 2026-12-17, release build, 20 threads)

| Measure | Value |
| --- | --- |
| Machine | NVIDIA GeForce RTX 3070 (8 GB), Intel UHD 770, a virtual display adapter; 20 CPU threads |
| CPU path, benchmark view b (4-chunks, 1280 x 618, depth 5, 16 samples) | 9.9 million samples per second (1.28 s); 1 thread 0.82 million; same checksum `478ba1584ff0cf7b` |
| CPU albedo, view b | 24 to 28 ms (28 to 33 million rays per second) |
| CPU path at 256 samples, view b | about 20 s (the reference for each comparison) |
| Scene, big-town 512 x 384 x 512 box | 72.5 MB, 70,005 stored bricks, 6,405 models, 46,264 emitter cells, built in 0.5 s |
| Scene, big-town 1024 x 384 x 1024 box | 267 MB, 257,855 stored bricks, 12,641 models, 278,614 emitter cells, built in 1.9 s |
| Map, whole overworld, 4 blocks per pixel, shaded and tinted, from the cache | 8.2 s: icons 4.43 s, draw 2.50 s, load 0.27 s; image `7438a2f6090993b5` |
| Map, spawn 512 x 512 blocks at 16 pixels per block, shaded | 5.8 s: icons 0.65 s, draw 2.0 s, the rest mostly writing the 8192 x 8192 PNG |

Facts from the code:

- **The scene is GPU-shaped already**: top grid of `u32` (uniform bit 31), brick pool of `u16` scene ids, model table. WGSL has no 16-bit storage, so the pool is read as `u32` words, two cells each.
- **The CPU walk uses f64** for the brick and cell steps across the box, f32 inside a cell (`walk.rs`). WGSL has f32 only. Coordinates are already relative to the box minimum, so f32 keeps about 1/16,000 of a block at 1024 blocks. Albedo images will differ from the CPU only at edges, where a ray grazes between two surfaces.
- **Random numbers** are a 64-bit mix of (seed, pixel, sample, bounce, use) with fixed use numbers (0 to 3, 16 + crossing, 32 + crossing). The GPU keeps the same uses with its own 32-bit hash.
- **Finishing a pixel** (mean, exposure, tone curve, sRGB, 8 and 16 bits, EXR) is CPU code in `trace::path` and `colour`. The GPU should return linear sums and reuse that code, so that differences can only come from tracing.
- **Aimed emitter rays are weighted against bounce hits** (decision 71). A tracer without aimed rays that counts every emitter hit fully has the same mean, only more noise. So the GPU can be built in two steps and compared at each.
- **The map draws from the cache** with icons from the CPU tracer. Icons cost more than half of a warm whole-world run and are remade every run.

## Limits: what has to fit

`wgpu`'s default limits (to be confirmed by T1's `gpu-info`): 8 storage buffers per shader stage, 128 MiB per storage binding, 256 MiB per buffer, 2D textures up to 8192, 4 bind groups, 256 invocations per workgroup.

- **The 1024 box's pool (267 MB) does not fit one binding.** The pool is split into pages of at most 128 MiB (2^26 cells), at most 4 pages (512 MiB, about a 2000 x 384 x 2000 box of this town). The top grid entry names the page by its brick index.
- **Storage buffers**: one "scene words" buffer (top grid, models, parts, faces, emitters, aim index, column tints), up to 4 pool pages, one sum buffer: 6 of 8. The atlas is a texture.
- **Bigger boxes** need the adapter's own limits (2 GiB per binding on the RTX 3070) or streaming. That is left for M6, when the window asks for it.
- **Map data**: the whole overworld's columns do not fit at once under these limits. The GPU map draws a batch of regions at a time; the M6 window keeps only the regions it shows.

## Design

**One new crate `gpu`** (as in `architecture.md`): device and adapter, uploads, the WGSL shaders, the path session, the map drawing. It depends on `trace`, `scene`, `blocks` and `map`, never on `bedrock`. New dependencies, all permissive: `wgpu` 31.0.1 (MIT OR Apache-2.0), `pollster` 1.0.3 (MIT OR Apache-2.0), `bytemuck` 1.25.2 (Zlib OR Apache-2.0 OR MIT). `cargo deny` checks what they pull in; any new licence is logged.

**Adapter rule for any GPU**: high performance first, discrete before integrated, never a software adapter unless asked; `--adapter <text>` picks by name. The device opens with the default limits; the run stops with a clear message if a buffer would not fit.

**One source of tables.** `trace` packs its compiled models, the scene and the column tints into `u32` words (`trace::pack`, CPU code with unit tests that unpack every model back). The GPU only uploads those words. This is the trial's lesson against a second table builder.

**The twin rule.** Every GPU step has a CPU original named in the shader's header comment. `render --gpu --compare` renders both and prints:
- albedo: pixels differing by more than 2 of 255, plus a diff image;
- path: the whole-image mean ratio per channel and the 8 x 8 blocks off by more than 4 of 255 after tone mapping, at 256 samples.

**Bars** (the user's choice, trial bar):
- **Path**: mean within 0.5% per channel; at most 1% of 8 x 8 blocks off.
- **Albedo**: the trial was exact except a handful of edge pixels. Proposed: at most 0.05% of pixels off by more than 2, every one on an edge in the diff image (open for the user).
- **Map**: unshaded 0 pixels off; shaded and tinted pixels off by at most 1 of 255.
- **Repeatability**: a second GPU run gives the same bytes.

**Path session.** A sum buffer of linear RGB per pixel. Samples are added in batches sized to about 0.1 to 0.2 s, the CPU waiting for each, so a long render never trips the Windows driver reset (about 2 s). The batch size must not change the image. The CPU reads the sums back and finishes them with the tracer's own code.

**GPU map.** A compute shader draws an area into an RGBA8 image from per-region column buffers (layers: look id and y; floor) and an icon atlas holding every level from 16 to 1. Shading reads a height buffer with the 33-block halo; tint reads the split icon terms and a tint grid with its halo. Headless, the CPU map is already fast and the PNG writing dominates at large sizes, so **the GPU map's real job is the M6 window**. Its M5 proof is exactness and draw time, not a faster PNG.

**Speed items moved from M4 (decision 101).**
- Caching the icons on disk would remove about 4.4 s of the 8.2 s warm run.
- Reading each region once saves at most the 0.27 s of loads. It is folded into the icon task, with its gain measured, not assumed.

## Risks

- f32 edge pixels in albedo may exceed the proposed bar on thin quads (rails, wire). If so, the cause is found per pixel first, as in M4's map-check.
- Speed noise on the GPU (trial: a quarter between runs): median of 3 runs.
- Driver reset on long dispatches: batch size control from the first path task.
- Scenes bigger than 512 MiB of pool: refused with a message in M5.

## Proposed tasks

In `plan.md`, section "M5 tasks". The 3D part goes first, since M6's progressive preview needs it. The map part follows, ending with the twin that M6's window will draw with.
