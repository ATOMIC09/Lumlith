# Why the big town is slow (M6 T3)

Measured 2026-12-22 at `156afb2`, RTX 3070 (Vulkan), `render --mode path --gpu --bench counts|times|variants`. Views: **town** is view A of [m6-app.md](m6-app.md) (box 512 x 384 x 512, field of view 70, 1280 x 720); **small** is view b of 4-chunks (1280 x 618). Depth 5, aimed rays on.

## Result

**Most of the time is the run-time loop counter that `wgpu` adds to every loop of a shader.** Without it the light sums are the same bit for bit and the town takes 0.37 to 0.42 of the time (2.4 to 2.7 times faster), the small view 0.62 to 0.73. The town suffers more because it tests 4.3 times as many block parts per pixel, and that test is a nest of short loops.

## Work per pixel and sample

| | Town | Small | Ratio |
| --- | --- | --- | --- |
| Rays walked | 3.44 | 3.56 | 1.0 |
| Brick steps | 103 | 27 | 3.8 |
| Cell steps | 39 | 47 | 0.8 |
| Cells with a model tested | 8.6 | 2.3 | 3.8 |
| Parts tested | 15.2 | 3.6 | 4.3 |
| Same-material checks across a face (mostly water) | 5.6 | 0.12 | 48 |
| Emitter list entries | 25 | 0.8 | 32 |
| Lane use, bounce by bounce (tiles of 8 x 4) | 27% | 27% | 1.0 |

## Time of each variant, as a share of the unchanged shader

The range of the median ratios over all runs (town 3 or 4, small 2 or 3). "Same" means equal light sums.

| Variant | Sums | Town | Small |
| --- | --- | --- | --- |
| **No loop counter** | same | **0.37 to 0.42** | **0.62 to 0.73** |
| No index checks | same | 0.88 to 1.22 (no effect found) | 0.96 to 1.01 |
| Neither | same | 0.34 to 0.39 | 0.60 to 0.70 |
| Every block a plain cube | other | 0.10 to 0.17 | 0.38 to 0.46 |
| Part tests done twice | same | 1.76 to 2.10 | 1.69 to 1.74 |
| Brick steps done twice | same | 0.70 to 1.30 (not resolved) | 1.10 to 1.13 |
| One more scattered memory read per cell step | same | 0.73 to 1.32 (not resolved) | 1.12 to 1.24 |
| Same-material checks done twice | same | 0.91 to 1.26 (not resolved) | 1.00 to 1.03 |
| Bounce and shadow rays end after 64 blocks | other | 0.83 to 0.97 | 0.88 to 0.90 |
| Pixels in shuffled order | same | 0.95 to 1.82 (not resolved) | 1.48 to 1.96 |
| Same random numbers per tile | other | 0.45 to 0.63 | 0.26 to 0.30 |
| Same ray per tile | other | 0.10 to 0.13 | 0.15 to 0.16 |

Without the checks, as a share of the shader without checks: plain cubes 0.20 to 0.34 (town) and 0.49 to 0.55 (small); part tests twice 1.56 to 1.92 and 1.27 to 1.31; same ray per tile 0.11 to 0.18 and 0.18 to 0.21; a walk step without variable vector indexing 0.79 to 1.21 and 0.81 to 0.85.

## The candidates of the plan

- **Scattered memory reads:** not the main cause. The card's memory was 1% busy in both views, and it drew 90 to 105 of 220 W.
- **Long walks:** not the main cause. Capping bounce rays at 64 blocks saves 3 to 17%.
- **Rays of uneven length held together:** a large cost in both views (lane use 27%), so it does not explain the gap, but it is the largest remaining one after the loop counter and the part tests.
- **New: run-time checks and part tests:** the main cause, see above.

## Limits of these numbers

- The card's absolute speed drifts between runs with the same work: the unchanged town took 62 to 166 ms per sample. The cause was not found (full clocks, no other program busy on the card). Only ratios inside one run are used here.
- A step done twice also makes the shader larger, so those ratios are upper bounds and do not add up.
- One card and one driver.

## Fixes

1. **T3b, done (decision 128; real town renders 1.9 to 2.0 times faster): leave out the loop counter** in the path and albedo shaders (`create_shader_module_trusted`, only `force_loop_bounding` off; index checks stay on). One `unsafe` call. Without the counter a loop that never ends would hang the card until the driver resets it, so every loop must have an end we can point to. Reviewed: each loop of `walk.wgsl` and `path.wgsl` has a fixed cap or a count from our own tables, or halves its range. The images stay byte-identical.
2. **Later, if the preview needs it:** a short path for full cubes in `hit_cell` (same image), then sorting rays between bounces (larger work).
