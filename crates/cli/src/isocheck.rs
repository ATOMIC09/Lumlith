//! `chunkray iso-check`: draws an area with all its bricks and with the hidden ones covered, from
//! the four sides of the isometric view, and counts the pixels that differ.
//!
//! The hidden bricks are found around the area, or taken from region cache files.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use bedrock::atlas;
use bedrock::biome_names::biome_name;
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::surface::ColumnTints;
use blocks::{ModelId, Registry};
use iso::Region;
use map::BiomeSource;
use project::OpenWorld;
use rayon::prelude::*;
use scene::{BRICK, Brick, RenderBox, Scene};
use trace::{Camera, Image, Settings, Tracer};
use world::{Dimension, RegionPos};

use crate::isoscan::{self, Job};

/// The pitch of the isometric view, in degrees.
pub const PITCH: f64 = 30.0;
/// The yaws of its four sides.
pub const YAWS: [f64; 4] = [45.0, 135.0, 225.0, 315.0];

/// What to check.
pub struct Request {
    pub dim: Dimension,
    /// The block area (x0, z0, x1, z1), max exclusive.
    pub area: [i32; 4],
    /// Blocks read around the area for the pass, a multiple of 8.
    pub margin: i32,
    pub pixels_per_block: usize,
    pub gpu: bool,
    /// The folder for the pictures.
    pub out: Option<PathBuf>,
    pub threads: Option<usize>,
    /// The highest block that is there.
    pub top: Option<i32>,
    /// The region files to draw from.
    pub cache_dir: Option<PathBuf>,
    /// Check one side only: regions scanned for this yaw, drawn from this yaw.
    pub side: Option<f64>,
}

/// Where the ray of a pixel meets the area.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// Nothing outside the area is in its way: what it shows of the area is what the view shows.
    Clear,
    /// A block of the margin is in front: in the view of the world this pixel shows that block.
    Blocked,
    /// It passes the box of the area by.
    Miss,
}

/// True when the ray meets the box `min` to `max`.
fn meets(origin: [f64; 3], dir: [f64; 3], min: [f64; 3], max: [f64; 3]) -> bool {
    let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
    for a in 0..3 {
        let (p, q) = ((min[a] - origin[a]) / dir[a], (max[a] - origin[a]) / dir[a]);
        near = near.max(p.min(q));
        far = far.min(p.max(q));
    }
    near < far
}

/// How the ray sees the box of the area, going by the blocks of the area and of its margin.
pub fn sight(
    around: &Tracer<'_>,
    origin: [f64; 3],
    dir: [f64; 3],
    min: [f64; 3],
    max: [f64; 3],
) -> Sight {
    if !meets(origin, dir, min, max) {
        return Sight::Miss;
    }
    let Some(hit) = around.trace(origin, dir) else {
        return Sight::Clear;
    };
    // A little past the surface, so that a side of the area counts as the area.
    let inside = [0, 2].iter().all(|&a| {
        let p = origin[a] + dir[a] * (hit.t + 1e-6);
        p >= min[a] && p < max[a]
    });
    if inside { Sight::Clear } else { Sight::Blocked }
}

/// The height just above the highest brick that is not empty.
pub fn content_top(scene: &Scene) -> i32 {
    let [gx, gy, gz] = scene.grid();
    let used = (0..gy)
        .rev()
        .find(|&y| (0..gz).any(|z| (0..gx).any(|x| scene.brick(x, y, z) != Brick::Empty)))
        .map_or(1, |y| y + 1);
    let bbox = scene.bbox();
    (bbox.min[1] + (used * BRICK) as i32).min(bbox.max[1])
}

/// The camera with parallel rays that shows the whole box `min` to `max` from `yaw`.
pub fn camera(min: [f64; 3], max: [f64; 3], yaw: f64, pixels_per_block: f64) -> Camera {
    let mut camera = Camera {
        eye: [0.0; 3],
        yaw,
        pitch: PITCH,
        fov: 90.0,
        horizontal_fov: false,
        width: 1,
        height: 1,
        ortho: Some(1.0),
    };
    let centre: [f64; 3] = std::array::from_fn(|a| (min[a] + max[a]) / 2.0);
    let dot = |v: [f64; 3], w: [f64; 3]| v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
    let (right, up, forward) = (camera.right(), camera.up(), camera.forward());
    let (mut wide, mut high) = (0.0f64, 0.0f64);
    for corner in 0..8 {
        let p: [f64; 3] = std::array::from_fn(|a| {
            (if corner >> a & 1 == 0 { min[a] } else { max[a] }) - centre[a]
        });
        wide = wide.max(dot(p, right).abs());
        high = high.max(dot(p, up).abs());
    }
    camera.width = (2.0 * wide * pixels_per_block).ceil() as u32;
    camera.height = (2.0 * high * pixels_per_block).ceil() as u32;
    camera.ortho = Some(f64::from(camera.height) / pixels_per_block);
    // Far enough back that the whole box lies ahead.
    let back = (0..3).map(|a| max[a] - min[a]).sum::<f64>();
    camera.eye = std::array::from_fn(|a| centre[a] - forward[a] * back);
    camera
}

/// Draws one scene, on the CPU or on the GPU.
enum Painter<'a> {
    Cpu(Box<Tracer<'a>>, Settings),
    /// The scene and the height its rays start at.
    Gpu(Box<gpu::GpuScene>, i32),
}

impl Painter<'_> {
    fn draw(&self, camera: &Camera) -> Result<Vec<u8>, String> {
        match self {
            Painter::Cpu(tracer, settings) => {
                Ok(trace::render(tracer, camera, settings)?.image.rgb)
            }
            Painter::Gpu(scene, top) => {
                let params = gpu::CameraParams::on_plane(camera, scene.box_min(), *top)?;
                Ok(gpu::render_albedo(&**scene, &params)?.rgb)
            }
        }
    }
}

/// The regions that touch the area, loaded from the files; missing ones are scanned first.
pub fn cached_regions(
    opened: &OpenWorld,
    stack: &PackStack,
    request: &Request,
    dir: &std::path::Path,
) -> Result<(Vec<Region>, usize), String> {
    let biomes = opened.biomes();
    let job = Job {
        side: None,
        source: &opened.view_source(stack),
        stack,
        biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
        dim: request.dim,
        cut: request.top,
        margin: request.margin,
        threads: request.threads,
    };
    let cache = job.cache(dir)?;
    let at = isoscan::positions(job.source, job.dim, Some(request.area))?;
    let scanned = isoscan::gather(&job, Some(&cache), &at, |got| usize::from(!got.loaded))?;
    // Every region is read from its file, the freshly written ones too.
    let load = |&pos: &RegionPos| {
        let found = cache.load(request.dim, pos);
        found
            .map(|f| f.0)
            .ok_or_else(|| format!("region {} {} does not load", pos.x, pos.z))
    };
    Ok((
        at.iter().map(load).collect::<Result<_, _>>()?,
        scanned.iter().sum(),
    ))
}

/// The regions that touch the area, scanned for one side; such regions have no file.
fn side_regions(
    opened: &OpenWorld,
    stack: &PackStack,
    request: &Request,
    yaw: f64,
) -> Result<(Vec<Region>, usize), String> {
    let biomes = opened.biomes();
    let job = Job {
        source: &opened.view_source(stack),
        stack,
        biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
        dim: request.dim,
        cut: request.top,
        margin: request.margin,
        threads: request.threads,
        side: iso::Direction::of_yaw(yaw),
    };
    let at = isoscan::positions(job.source, job.dim, Some(request.area))?;
    let regions = isoscan::gather(&job, None, &at, |got| got.region)?;
    let scanned = regions.len();
    Ok((regions, scanned))
}

/// The box that holds everything the passes of the regions knew of, at least `area` with its margin.
fn known_area(regions: &[Region], area: [i32; 4], margin: i32) -> [i32; 4] {
    let mut out = [area[0], area[1], area[2], area[3]];
    for r in regions {
        let b = r.bbox();
        out = [
            out[0].min(b.min[0]),
            out[1].min(b.min[2]),
            out[2].max(b.max[0]),
            out[3].max(b.max[2]),
        ];
    }
    [
        out[0] - margin,
        out[1] - margin,
        out[2] + margin,
        out[3] + margin,
    ]
}

/// The bricks of `scene` that are not wholly of the model `cover`.
fn uncovered(scene: &Scene, cover: ModelId) -> usize {
    let [gx, gy, gz] = scene.grid();
    let covered = (0..gy)
        .flat_map(|y| (0..gz).flat_map(move |z| (0..gx).map(move |x| (x, y, z))))
        .filter(|&(x, y, z)| {
            matches!(scene.brick(x, y, z), Brick::Uniform(id) if scene.model_id(id) == Some(cover))
        })
        .count();
    gx * gy * gz - covered
}

/// The columns whose tints differ.
fn differing_columns(a: &ColumnTints, b: &ColumnTints) -> usize {
    a.columns
        .iter()
        .zip(&b.columns)
        .filter(|(a, b)| a != b)
        .count()
}

/// Checks the area of `request` and returns the report text.
pub fn run(
    opened: &OpenWorld,
    stack: &PackStack,
    biome_tints: &BiomeTints,
    request: &Request,
) -> Result<String, String> {
    let source: &dyn world::WorldSource = &opened.view_source(stack);
    // Without region files both pictures take the same tints, so the biome does not matter.
    let tints = biome_tints.colours("plains")?;
    let [x0, z0, x1, z1] = request.area;
    if x1 <= x0 || z1 <= z0 {
        return Err("--area must have x1 > x0 and z1 > z0".to_string());
    }
    let bounds = source
        .bounds(request.dim)
        .map_err(|e| e.to_string())?
        .ok_or("the dimension has no chunks")?;
    let m = request.margin;
    let max_y = request
        .top
        .map_or(bounds.max_y, |y| bounds.max_y.min(y.saturating_add(1)));
    let boxed = |[x0, z0, x1, z1]: [i32; 4]| {
        RenderBox::new(request.dim, [x0, bounds.min_y, z0], [x1, max_y, z1])
            .map_err(|e| e.to_string())
    };
    let started = Instant::now();
    let from_regions = request.cache_dir.is_some() || request.side.is_some();
    if from_regions && request.area.iter().any(|v| v % BRICK as i32 != 0) {
        return Err(format!(
            "--from-cache and --side need --area on multiples of {BRICK}"
        ));
    }
    let cached = match (request.side, request.cache_dir.as_deref()) {
        (Some(yaw), _) => Some(side_regions(opened, stack, request, yaw)?),
        (None, Some(dir)) => Some(cached_regions(opened, stack, request, dir)?),
        (None, None) => None,
    };
    let around_area = match &cached {
        Some((regions, _)) => known_area(regions, request.area, m),
        None => [x0 - m, z0 - m, x1 + m, z1 + m],
    };
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut registry);
    let (around, _) =
        scene::build(source, boxed(around_area)?, &mut cells).map_err(|e| e.to_string())?;
    let (full, _) =
        scene::build(source, boxed(request.area)?, &mut cells).map_err(|e| e.to_string())?;

    let cover = iso::cover_model(&mut registry);
    let (hidden, kept) = match &cached {
        Some((regions, _)) => {
            let mut cells = BedrockCells::new(stack, &mut registry);
            let hidden = iso::scene_of(regions, *full.bbox(), &mut cells, cover)?;
            let kept = uncovered(&hidden, cover);
            (hidden, kept)
        }
        None => {
            // The bricks are found as a region would find them, with the margin around the area.
            let first = m as usize / BRICK;
            let keep = iso::visible_bricks(&around, &iso::occluding_ids(&around, &registry))
                .crop([first, 0, first], full.grid());
            let hidden = iso::hide_bricks(&full, &keep, cover).map_err(|e| e.to_string())?;
            (hidden, keep.count())
        }
    };
    let atlas = atlas::build_atlas(stack, &atlas::model_image_keys(&registry));
    // With region files the tints come from the world for one picture and from the files for
    // the other.
    let columns = match (&cached, opened.bedrock()) {
        (Some((regions, _)), Some(world)) => {
            let (from_world, _) = project::column_tints(world, &full, biome_tints, &tints)?;
            let colours =
                |id: u16| biome_name(i32::from(id)).and_then(|name| biome_tints.colours(name).ok());
            let from_files = iso::column_tints(regions, *full.bbox(), colours, &tints);
            Some([from_world, from_files])
        }
        _ => None,
    };

    let settings = Settings {
        threads: request.threads,
        ..Settings::default()
    };
    let device = request.gpu.then(|| gpu::Gpu::open(None)).transpose()?;
    let painter = |scene, side: usize| -> Result<Painter<'_>, String> {
        let mut tracer = Tracer::new(scene, &registry, &atlas.atlas, &tints);
        if let Some(columns) = &columns {
            tracer = tracer.with_column_tints(columns[side].clone());
        }
        match &device {
            Some(device) => Ok(Painter::Gpu(
                Box::new(gpu::GpuScene::new(device, &tracer.pack()?)?),
                content_top(&full),
            )),
            None => Ok(Painter::Cpu(Box::new(tracer), settings)),
        }
    };
    let painters = [painter(&full, 0)?, painter(&hidden, 1)?];
    let around = Tracer::new(&around, &registry, &atlas.atlas, &tints);

    let top = content_top(&full);
    let min = [f64::from(x0), f64::from(bounds.min_y), f64::from(z0)];
    let max = [f64::from(x1), f64::from(top), f64::from(z1)];
    let [gx, gy, gz] = full.grid();
    let mut differing = 0u64;
    // How far back the rays of the sight test start: past everything that is known.
    let reach = match &cached {
        Some(_) => f64::from((around_area[2] - around_area[0]) + (around_area[3] - around_area[1])),
        None => 0.0,
    };
    let mut text = String::new();
    writeln!(
        text,
        "area {x0} {z0} {x1} {z1}  margin {m}  pixels_per_block {}  drawn_by {}  top {top}",
        request.pixels_per_block,
        if request.gpu { "gpu" } else { "cpu" },
    )
    .unwrap();
    writeln!(
        text,
        "bricks {}  kept {}  stored_bytes_full {}  stored_bytes_kept {}",
        gx * gy * gz,
        kept,
        full.pool().len() * 2,
        hidden.pool().len() * 2,
    )
    .unwrap();
    if let (Some((regions, scanned)), Some([a, b])) = (&cached, &columns) {
        writeln!(
            text,
            "from_cache  regions {}  scanned_now {scanned}  tint_columns {}  different {}",
            regions.len(),
            a.columns.len(),
            differing_columns(a, b),
        )
        .unwrap();
        differing += differing_columns(a, b) as u64;
    }
    writeln!(
        text,
        "{:>4} {:>11} {:>11} {:>9} {:>11} {:>9}",
        "yaw", "size", "pixels", "different", "left_out", "left_diff"
    )
    .unwrap();
    for yaw in YAWS
        .into_iter()
        .filter(|&y| request.side.is_none_or(|s| s == y))
    {
        let camera = camera(min, max, yaw, request.pixels_per_block as f64);
        let [a, b] = [painters[0].draw(&camera)?, painters[1].draw(&camera)?];
        let (width, height) = (camera.width, camera.height);
        let mut marked = a.clone();
        let sights: Vec<Sight> = (0..height)
            .into_par_iter()
            .flat_map_iter(|y| {
                let (camera, around) = (&camera, &around);
                (0..width).map(move |x| {
                    let (origin, dir) = camera.ray_from(f64::from(x) + 0.5, f64::from(y) + 0.5);
                    let origin: [f64; 3] = std::array::from_fn(|a| origin[a] - dir[a] * reach);
                    sight(around, origin, dir, min, max)
                })
            })
            .collect();
        // Pixels and differing pixels, of the clear rays and of the blocked ones.
        let (mut clear, mut blocked) = ([0u64; 2], [0u64; 2]);
        for (i, (p, q)) in a
            .as_chunks::<3>()
            .0
            .iter()
            .zip(b.as_chunks::<3>().0)
            .enumerate()
        {
            let (tally, mark) = match sights[i] {
                Sight::Clear => (&mut clear, [255, 0, 255]),
                Sight::Blocked => (&mut blocked, [255, 255, 0]),
                Sight::Miss => continue,
            };
            tally[0] += 1;
            if p != q {
                tally[1] += 1;
                marked[i * 3..i * 3 + 3].copy_from_slice(&mark);
            }
        }
        differing += clear[1];
        writeln!(
            text,
            "{yaw:>4} {:>11} {:>11} {:>9} {:>11} {:>9}",
            format!("{width}x{height}"),
            clear[0],
            clear[1],
            blocked[0],
            blocked[1],
        )
        .unwrap();
        if let Some(dir) = &request.out {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for (kind, rgb) in [("full", a), ("hidden", b), ("diff", marked)] {
                let name = format!(
                    "iso_{x0}_{z0}_{x1}_{z1}_ppb{}_yaw{yaw}_{kind}.png",
                    request.pixels_per_block
                );
                trace::write_png(&dir.join(name), &Image { width, height, rgb })?;
            }
        }
    }
    writeln!(text, "seconds  {:.1}", started.elapsed().as_secs_f64()).unwrap();
    writeln!(text, "equal {}", differing == 0).unwrap();
    Ok(text)
}
