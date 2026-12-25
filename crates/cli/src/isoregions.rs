//! `lumlith iso-check --gpu-regions`: the regions held one by one on the GPU against one box made
//! of the same regions, and against the CPU tracer.

use std::fmt::Write;
use std::path::Path;
use std::time::Instant;

use bedrock::atlas;
use bedrock::biome_names::biome_name;
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use iso::Region;
use project::{IsoLibrary, IsoPrepared, OpenWorld};
use rayon::prelude::*;
use scene::RenderBox;
use trace::{Camera, PathSettings, Settings, Tracer};
use world::{Dimension, RegionPos};

use crate::isocheck::{Request, Sight, YAWS, cached_regions, camera, content_top, sight};
use crate::isoscan;

/// Samples of the path comparison.
const SAMPLES: u32 = 16;
/// How far (in blocks) a ray is moved to see whether a pixel lies on a border.
const NUDGE: f64 = 1e-3;

/// True when a CPU ray moved by [`NUDGE`] right, left, up or down meets the colour `rgb`: the
/// pixel's ray then runs along a border of texels or faces, where `f32` and `f64` may round apart.
fn on_a_border(
    tracer: &Tracer<'_>,
    camera: &Camera,
    origin: [f64; 3],
    dir: [f64; 3],
    rgb: &[u8],
) -> bool {
    let (right, up) = (camera.right(), camera.up());
    let moves = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
    moves.iter().any(|&(x, y)| {
        let at = std::array::from_fn(|a| origin[a] + (right[a] * x + up[a] * y) * NUDGE);
        tracer.trace(at, dir).is_some_and(|h| h.rgb == rgb)
    })
}

/// The times of day of the path comparison: noon and midnight.
const TIMES: [f64; 2] = [6000.0, 18000.0];

/// The pixels of the albedo, path (at each of [`TIMES`]) and quick light pictures that differ.
struct Differing {
    albedo: u64,
    path: [u64; 2],
    quick: u64,
}

/// Draws `camera` on both scenes, rays from the plane at `top`.
fn compare(
    one: &gpu::GpuScene,
    many: &gpu::RegionScene,
    camera: &Camera,
    (top, dim): (i32, Dimension),
) -> Result<Differing, String> {
    let params = gpu::CameraParams::on_plane(camera, many.corner(), top)?;
    if one.box_min() != many.corner() {
        return Err("the two scenes have different corners".to_string());
    }
    let a = gpu::render_albedo(one, &params)?;
    let b = gpu::render_albedo(many, &params)?;
    let albedo = a
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.rgb.as_chunks::<3>().0)
        .zip(a.see_through.iter().zip(&b.see_through))
        .filter(|((p, q), (s, t))| p != q || s != t)
        .count() as u64;
    let settings = Settings {
        samples: SAMPLES,
        ..Settings::default()
    };
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut path = [0; 2];
    for (differing, time) in path.iter_mut().zip(TIMES) {
        let light = PathSettings {
            sun: trace::sun_at_time(time),
            place: project::place_of(dim),
            ..PathSettings::default()
        };
        let a = gpu::render_path(one, &params, &settings, &light)?;
        let b = gpu::render_path(many, &params, &settings, &light)?;
        let (sa, sb) = (bits(&a.sums), bits(&b.sums));
        *differing = (0..a.fallback.len())
            .filter(|&i| {
                sa[i * 3..i * 3 + 3] != sb[i * 3..i * 3 + 3]
                    || a.fallback[i] != b.fallback[i]
                    || a.see_through[i] != b.see_through[i]
            })
            .count() as u64;
    }
    let light = project::light_in(PathSettings::default(), dim);
    let a = gpu::render_quick(one, &params, &light)?;
    let b = gpu::render_quick(many, &params, &light)?;
    let pairs = a.as_chunks::<3>().0.iter().zip(b.as_chunks::<3>().0);
    let quick = pairs.filter(|(p, q)| p != q).count() as u64;
    Ok(Differing {
        albedo,
        path,
        quick,
    })
}

/// The regions of the world next to those at `at`, up to four.
fn neighbours(
    opened: &OpenWorld,
    request: &Request,
    at: &[[i32; 2]],
) -> Result<Vec<RegionPos>, String> {
    let all = isoscan::positions(opened.source(), request.dim, None)?;
    let near = |r: &RegionPos| {
        !at.contains(&[r.x, r.z])
            && at
                .iter()
                .any(|p| (p[0] - r.x).abs() <= 1 && (p[1] - r.z).abs() <= 1)
    };
    Ok(all.into_iter().filter(near).take(4).collect())
}

/// Checks the regions of `request` and returns the report text.
pub fn run(
    opened: &OpenWorld,
    stack: &PackStack,
    biome_tints: &BiomeTints,
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    let dir: &Path = request
        .cache_dir
        .as_deref()
        .ok_or("--gpu-regions needs --cache-dir")?;
    let [x0, z0, x1, z1] = request.area;
    let (regions, _) = cached_regions(opened, stack, request, dir)?;
    if regions.is_empty() {
        return Err("no region has chunks here".to_string());
    }
    let at: Vec<[i32; 2]> = regions.iter().map(|r| [r.pos().x, r.pos().z]).collect();
    // The box that holds the regions.
    let mut min = regions[0].bbox().min;
    let mut max = regions[0].bbox().max;
    for r in &regions {
        for a in 0..3 {
            min[a] = min[a].min(r.bbox().min[a]);
            max[a] = max[a].max(r.bbox().max[a]);
        }
    }
    let whole = RenderBox::new(request.dim, min, max).map_err(|e| e.to_string())?;
    let tints = biome_tints.colours("plains")?;
    let mut registry = Registry::new();
    let cover = iso::cover_model(&mut registry);
    let mut cells = BedrockCells::new(stack, &mut registry);
    let boxed = iso::scene_of(&regions, whole, &mut cells, cover)?;
    let box_atlas = atlas::build_atlas(stack, &atlas::model_image_keys(&registry));
    let colours =
        |id: u16| biome_name(i32::from(id)).and_then(|name| biome_tints.colours(name).ok());
    let columns = iso::column_tints(&regions, whole, colours, &tints);
    let tracer =
        Tracer::new(&boxed, &registry, &box_atlas.atlas, &tints).with_column_tints(columns);
    let device = gpu::Gpu::open(None)?;
    // Aimed rays are on in both: the box of the regions' own bricks knows the same lamps.
    let one = gpu::GpuScene::new(&device, &tracer.pack()?)?;

    // The regions one by one, and four neighbours to take their places for a while.
    let cache = isoscan::Job {
        source: &opened.view_source(stack),
        stack,
        biomes: None,
        dim: request.dim,
        cut: request.top,
        margin: request.margin,
        threads: request.threads,
        side: None,
    }
    .cache(dir)?;
    let others: Vec<Region> = neighbours(opened, request, &at)?
        .into_iter()
        .filter_map(|pos| cache.load(request.dim, pos).map(|f| f.0))
        .collect();
    let mut library = IsoLibrary::new(stack, biome_tints)?;
    let first: Vec<IsoPrepared> = regions
        .iter()
        .map(|r| library.prepare(r))
        .collect::<Result<_, _>>()?;
    let second: Vec<IsoPrepared> = others
        .iter()
        .map(|r| library.prepare(r))
        .collect::<Result<_, _>>()?;
    let budget: u64 = first
        .iter()
        .chain(&second)
        .map(|p| p.region.brick_bytes())
        .sum();
    let mut many = gpu::RegionScene::new(&device, min[1], max[1], budget.max(1024))?;
    let origin = [min[0] / iso::REGION_SIDE, min[2] / iso::REGION_SIDE];
    many.set_origin(origin);
    for p in &first {
        many.add_models(&p.models, &p.images)?;
        many.add(&p.region)?;
    }

    // What the CPU tracer sees of the area, with all its bricks.
    let source: &dyn world::WorldSource = &opened.view_source(stack);
    let world = opened.bedrock().ok_or("this check needs a Bedrock world")?;
    let area = RenderBox::new(request.dim, [x0, min[1], z0], [x1, max[1], z1])
        .map_err(|e| e.to_string())?;
    let mut full_registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut full_registry);
    // All blocks of the regions and of the margin around them, to know whether something outside
    // the area is in front.
    let m = request.margin;
    let wide = RenderBox::new(
        request.dim,
        [min[0] - m, min[1], min[2] - m],
        [max[0] + m, max[1], max[2] + m],
    )
    .map_err(|e| e.to_string())?;
    let (around_scene, _) = scene::build(source, wide, &mut cells).map_err(|e| e.to_string())?;
    let (full_scene, _) = scene::build(source, area, &mut cells).map_err(|e| e.to_string())?;
    let (every, _) = scene::build(source, whole, &mut cells).map_err(|e| e.to_string())?;
    let full_atlas = atlas::build_atlas(stack, &atlas::model_image_keys(&full_registry));
    let (from_world, _) = project::column_tints(world, &full_scene, biome_tints, &tints)?;
    let full = Tracer::new(&full_scene, &full_registry, &full_atlas.atlas, &tints)
        .with_column_tints(from_world);
    let around = Tracer::new(&around_scene, &full_registry, &full_atlas.atlas, &tints);
    // The GPU with all bricks of the same box as the regions, so from the same corner: it tells
    // what is the GPU's own difference from the CPU.
    let every_atlas = atlas::build_atlas(stack, &atlas::model_image_keys(&full_registry));
    let (every_tints, _) = project::column_tints(world, &every, biome_tints, &tints)?;
    let every = Tracer::new(&every, &full_registry, &every_atlas.atlas, &tints)
        .with_column_tints(every_tints);
    let all_bricks = gpu::GpuScene::new(&device, &every.pack()?)?;

    let top = many.top();
    let area_min = [f64::from(x0), f64::from(min[1]), f64::from(z0)];
    let area_max = [
        f64::from(x1),
        f64::from(content_top(&full_scene)),
        f64::from(z1),
    ];
    let cameras: Vec<(f64, Camera)> = YAWS
        .iter()
        .map(|&yaw| {
            let ppb = request.pixels_per_block as f64;
            (yaw, camera(area_min, area_max, yaw, ppb))
        })
        .collect();

    let mut text = String::new();
    let mut differing = 0;
    writeln!(
        text,
        "area {x0} {z0} {x1} {z1}  pixels_per_block {}  regions {}  others {}  samples {SAMPLES}  rays_start_at_y {top}",
        request.pixels_per_block,
        first.len(),
        second.len()
    )
    .unwrap();
    let mut table = |text: &mut String, many: &gpu::RegionScene, stage: &str| {
        let s = many.stats();
        writeln!(
            text,
            "{stage}: regions {}  models {}  images {}  lamps {}  grown: word_buffer {} table_moves {} atlas {}",
            s.regions, s.models, s.images, s.lamps, s.buffer_grows, s.table_moves, s.atlas_grows
        )
        .unwrap();
        for (yaw, camera) in &cameras {
            let d = compare(&one, many, camera, (top, request.dim))?;
            writeln!(
                text,
                "  yaw {yaw:>3}  {}x{}  different: albedo {}  path_noon {}  path_midnight {}  quick {}",
                camera.width, camera.height, d.albedo, d.path[0], d.path[1], d.quick
            )
            .unwrap();
            differing += d.albedo + d.path[0] + d.path[1] + d.quick;
        }
        Ok::<_, String>(())
    };
    table(&mut text, &many, "added")?;

    // Half of the first out, the others in, the rest of the first out, half of the others out,
    // the first back in the other order, the others out.
    let gone = |scene: &mut gpu::RegionScene, list: &[IsoPrepared], from: usize| {
        for p in list.iter().skip(from).step_by(2) {
            scene.remove(p.region.pos());
        }
    };
    gone(&mut many, &first, 0);
    for p in &second {
        many.add_models(&p.models, &p.images)?;
        many.add(&p.region)?;
    }
    gone(&mut many, &first, 1);
    gone(&mut many, &second, 0);
    for p in first.iter().rev() {
        many.add(&p.region)?;
    }
    gone(&mut many, &second, 1);
    table(
        &mut text,
        &many,
        "removed, others added, first ones added back",
    )?;

    // The CPU tracer against the regions, for the pixels that show the area with nothing of the
    // regions in front.
    writeln!(text, "against the CPU tracer with all bricks of the area:").unwrap();
    let reach = f64::from((max[0] - min[0]) + (max[2] - min[2]) + 2 * m);
    let mut cpu_differing = 0;
    for (yaw, camera) in &cameras {
        let settings = Settings {
            threads: request.threads,
            ..Settings::default()
        };
        let cpu = trace::render(&full, camera, &settings)?.image.rgb;
        let params = gpu::CameraParams::on_plane(camera, many.corner(), top)?;
        let drawn = gpu::render_albedo(&many, &params)?;
        let params = gpu::CameraParams::on_plane(camera, all_bricks.box_min(), top)?;
        let reference = gpu::render_albedo(&all_bricks, &params)?;
        let (width, height) = (camera.width, camera.height);
        // Compared: nothing of the margin is in front, and the ray meets a block of the area.
        // Pixels, different ones, those of them that are neither on a border nor see-through,
        // and the pixels that differ from the GPU with all bricks.
        let counts: [u64; 4] = (0..height)
            .into_par_iter()
            .map(|y| {
                let mut row = [0u64; 4];
                for x in 0..width {
                    let (origin, dir) = camera.ray_from(f64::from(x) + 0.5, f64::from(y) + 0.5);
                    let back = std::array::from_fn(|a| origin[a] - dir[a] * reach);
                    let clear = sight(&around, back, dir, area_min, area_max) == Sight::Clear;
                    if clear && full.trace(origin, dir).is_some() {
                        let n = (y * width + x) as usize;
                        let (p, q) = (&cpu[n * 3..n * 3 + 3], &drawn.rgb[n * 3..n * 3 + 3]);
                        row[0] += 1;
                        row[3] += u64::from(reference.rgb[n * 3..n * 3 + 3] != *q);
                        if p != q {
                            row[1] += 1;
                            let explained =
                                drawn.see_through[n] || on_a_border(&full, camera, origin, dir, q);
                            row[2] += u64::from(!explained);
                        }
                    }
                }
                row
            })
            .reduce(|| [0; 4], |a, b| std::array::from_fn(|k| a[k] + b[k]));
        let [pixels, different, other, from_gpu] = counts;
        writeln!(
            text,
            "  yaw {yaw:>3}  pixels {pixels}  different {different}  neither_on_a_border_nor_see_through {other}  different_from_gpu_with_all_bricks {from_gpu}"
        )
        .unwrap();
        cpu_differing += different;
    }
    writeln!(text, "different_from_cpu {cpu_differing}").unwrap();
    writeln!(text, "seconds  {:.1}", started.elapsed().as_secs_f64()).unwrap();
    writeln!(text, "equal {}", differing == 0).unwrap();
    Ok(text)
}
