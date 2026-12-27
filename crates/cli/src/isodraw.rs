//! `lumlith iso`: a picture of the isometric view, drawn on the GPU from regions.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use iso::{Region, RegionBrick};
use map::BiomeSource;
use project::{IsoLibrary, IsoPlane, IsoPrepared, OpenWorld, Packs, Tints};
use trace::{Camera, Image, PathSettings};
use world::{Dimension, RegionPos};

use crate::isocheck::{PITCH, camera};
use crate::isoscan::{self, Job};

/// What the picture shows.
#[derive(Clone, Copy)]
pub enum Framing {
    /// The whole of a block area (x0, z0, x1, z1).
    Area([i32; 4]),
    /// An image of a size around a block column.
    Centre {
        x: i32,
        z: i32,
        width: u32,
        height: u32,
    },
}

/// What to draw.
pub struct Request {
    pub dim: Dimension,
    pub framing: Framing,
    pub yaw: f64,
    pub pixels_per_block: f64,
    /// 0 draws the albedo.
    pub samples: u32,
    /// Quick light instead of albedo or samples.
    pub quick: bool,
    /// The rays per pixel of quick light.
    pub rays: u32,
    /// Flat light in place of the sun of `time`.
    pub flat: bool,
    /// The degrees the sun of `time` is turned.
    pub sun_turn: u16,
    /// The time of day in ticks.
    pub time: f64,
    pub margin: i32,
    pub cache_dir: Option<PathBuf>,
    pub out: PathBuf,
    pub threads: Option<usize>,
}

/// The height the middle of a `--center` picture shows.
const CENTRE_Y: f64 = 64.0;

/// The camera around a column, far enough back that it does not matter where its rays start.
pub fn centre_camera(request: &Request, x: i32, z: i32, width: u32, height: u32) -> Camera {
    let mut camera = Camera {
        eye: [0.0; 3],
        yaw: request.yaw,
        pitch: PITCH,
        fov: 90.0,
        horizontal_fov: false,
        width,
        height,
        ortho: Some(f64::from(height) / request.pixels_per_block),
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let forward = camera.forward();
    let centre = [f64::from(x), CENTRE_Y, f64::from(z)];
    camera.eye = std::array::from_fn(|a| centre[a] - forward[a] * 2000.0);
    camera
}

/// The camera that shows the whole of a block area up to height `top`.
pub fn area_camera(request: &Request, area: [i32; 4], top: i32) -> Result<Camera, String> {
    let (min_y, _) = iso::heights(request.dim, None)?;
    let [x0, z0, x1, z1] = area;
    let min = [f64::from(x0), f64::from(min_y), f64::from(z0)];
    let max = [f64::from(x1), f64::from(top), f64::from(z1)];
    Ok(camera(min, max, request.yaw, request.pixels_per_block))
}

/// The block y just above the highest brick of a region that a ray can see.
pub fn region_top(region: &Region) -> i32 {
    let [gx, gy, gz] = region.grid();
    let seen = |y| {
        (0..gz).any(|z| {
            (0..gx).any(|x| match region.brick(x, y, z) {
                RegionBrick::Empty | RegionBrick::Hidden => false,
                RegionBrick::Uniform(c) => c != 0,
                RegionBrick::Stored(_) => true,
            })
        })
    };
    let used = (0..gy).rev().find(|&y| seen(y)).map_or(0, |y| y + 1);
    region.bbox().min[1] + (used * scene::BRICK) as i32
}

/// True when the box of the region can show in the image of `camera`.
fn shows(camera: &Camera, pixels_per_block: f64, pos: RegionPos, heights: (i32, i32)) -> bool {
    let dot = |v: [f64; 3], w: [f64; 3]| v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
    let side = f64::from(iso::REGION_SIDE);
    let half = [camera.width, camera.height].map(|s| f64::from(s) / pixels_per_block / 2.0);
    let axes = [camera.right(), camera.up()];
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for corner in 0..8 {
        let p = [
            (f64::from(pos.x) + f64::from(corner & 1)) * side,
            f64::from(if corner & 2 == 0 {
                heights.0
            } else {
                heights.1
            }),
            (f64::from(pos.z) + f64::from(corner >> 2)) * side,
        ];
        let from_eye = std::array::from_fn(|a| p[a] - camera.eye[a]);
        for k in 0..2 {
            let v = dot(from_eye, axes[k]);
            low[k] = low[k].min(v);
            high[k] = high[k].max(v);
        }
    }
    (0..2).all(|k| low[k] < half[k] && high[k] > -half[k])
}

/// The median and the longest of some seconds, in milliseconds.
fn milliseconds(mut seconds: Vec<f64>) -> String {
    seconds.sort_by(f64::total_cmp);
    let n = seconds.len();
    let median = (seconds[(n - 1) / 2] + seconds[n / 2]) / 2.0;
    format!(
        "median {:.1} ms, longest {:.1} ms",
        median * 1000.0,
        seconds[n - 1] * 1000.0
    )
}

/// Draws the picture of `request` and returns the report text.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    let (min_y, max_y) = iso::heights(request.dim, None)?;
    let biomes = opened.biomes();
    let view = opened.view_source(packs);
    let job = Job {
        source: &*view,
        packs,
        biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
        dim: request.dim,
        cut: None,
        margin: request.margin,
        threads: request.threads,
        side: None,
    };
    let cache = request
        .cache_dir
        .as_deref()
        .map(|d| job.cache(d))
        .transpose()?;
    let at = match request.framing {
        Framing::Area(area) => isoscan::positions(job.source, job.dim, Some(area))?,
        Framing::Centre {
            x,
            z,
            width,
            height,
        } => {
            let camera = centre_camera(request, x, z, width, height);
            let mut at = isoscan::positions(job.source, job.dim, None)?;
            at.retain(|&r| shows(&camera, request.pixels_per_block, r, (min_y, max_y)));
            at
        }
    };
    if at.is_empty() {
        return Err("no region has chunks here".to_string());
    }
    let regions: Vec<Region> = isoscan::gather(&job, cache.as_ref(), &at, |got| got.region)?;
    let loaded_seconds = started.elapsed().as_secs_f64();

    let mut library = IsoLibrary::new(packs, biome_tints)?;
    let mut prepare_times = Vec::new();
    let mut prepared: Vec<IsoPrepared> = Vec::new();
    for region in &regions {
        let start = Instant::now();
        prepared.push(library.prepare(region)?);
        prepare_times.push(start.elapsed().as_secs_f64());
    }
    drop(regions);

    let brick_bytes: u64 = prepared.iter().map(|p| p.region.brick_bytes()).sum();
    let word_bytes: u64 = prepared.iter().map(|p| p.region.word_bytes()).sum();
    let device = gpu::Gpu::open(None)?;
    let mut scene = gpu::RegionScene::new(&device, min_y, max_y, brick_bytes.max(1024))?;
    let origin = [
        at.iter().map(|r| r.x).min().unwrap_or(0),
        at.iter().map(|r| r.z).min().unwrap_or(0),
    ];
    if at
        .iter()
        .any(|r| r.x - origin[0] >= 32 || r.z - origin[1] >= 32)
    {
        return Err("the picture needs regions more than 32 apart".to_string());
    }
    scene.set_origin(origin);
    scene.wait()?;
    let mut add_times = Vec::new();
    for p in &prepared {
        let start = Instant::now();
        scene.add_models(&p.models, &p.images)?;
        scene.add(&p.region)?;
        scene.wait()?;
        add_times.push(start.elapsed().as_secs_f64());
    }
    let stats = scene.stats();

    let top = scene.top();
    let camera = match request.framing {
        Framing::Area(area) => area_camera(request, area, top)?,
        Framing::Centre {
            x,
            z,
            width,
            height,
        } => centre_camera(request, x, z, width, height),
    };
    // On the pixels of the view's tiles, a move of less than a pixel.
    let (camera, _) = IsoPlane::new(request.yaw).on_grid(&camera, request.pixels_per_block);
    let params = gpu::CameraParams::on_plane(&camera, scene.corner(), top)?;

    let mut text = String::new();
    let (width, height) = (camera.width, camera.height);
    writeln!(
        text,
        "image {width}x{height}  yaw {}  pixels_per_block {}  samples {}  rays_start_at_y {top}",
        request.yaw, request.pixels_per_block, request.samples
    )
    .unwrap();
    writeln!(
        text,
        "regions {}  loaded_or_scanned_s {loaded_seconds:.1}  bricks_bytes {brick_bytes}  words_bytes {word_bytes}",
        stats.regions
    )
    .unwrap();
    writeln!(
        text,
        "card  pages_bytes {}  word_buffer_bytes {} (in use {})  atlas {}x{}  models {}  images {}",
        stats.page_bytes,
        stats.word_buffer_bytes,
        stats.word_bytes,
        stats.atlas[0],
        stats.atlas[1],
        stats.models,
        stats.images
    )
    .unwrap();
    writeln!(
        text,
        "grown  word_buffer {}  table_moves {}  atlas {}",
        stats.buffer_grows, stats.table_moves, stats.atlas_grows
    )
    .unwrap();
    writeln!(text, "prepare  {}", milliseconds(prepare_times)).unwrap();
    writeln!(text, "add  {}", milliseconds(add_times)).unwrap();
    writeln!(
        text,
        "lamps {}  lists_bytes {}  lists_longest_ms {:.2}",
        stats.lamps,
        stats.lamp_bytes,
        stats.lamps_longest.as_secs_f64() * 1000.0
    )
    .unwrap();

    // The fastest of five, after one that is not counted.
    let mut albedo = f64::INFINITY;
    for i in 0..6 {
        let seconds = gpu::time_albedo(&scene, &params)?;
        if i > 0 {
            albedo = albedo.min(seconds);
        }
    }
    writeln!(text, "draw_albedo_ms {:.2}", albedo * 1000.0).unwrap();

    let path = PathSettings {
        sun: project::turn_sun(trace::sun_at_time(request.time), request.sun_turn),
        place: project::place_of(request.dim),
        ..PathSettings::default()
    };
    let rgb = if request.flat {
        let started = Instant::now();
        let rgb = gpu::render_flat_rays(&scene, &params, request.rays)?;
        let took = started.elapsed().as_secs_f64() * 1000.0;
        writeln!(text, "rays {}  time_ms {took:.2}", request.rays).unwrap();
        rgb
    } else if request.quick {
        // The first draw builds the shader; then the fastest of five.
        let mut image = gpu::ViewImage::new(&scene, [width, height])?;
        image.draw_quick(&scene, &params, &path)?;
        let mut quick = f64::INFINITY;
        for _ in 0..5 {
            quick = quick.min(image.draw_quick(&scene, &params, &path)?);
        }
        writeln!(text, "draw_quick_ms {:.2}", quick * 1000.0).unwrap();
        let started = Instant::now();
        let rgb = gpu::render_quick_rays(&scene, &params, &path, request.rays)?;
        let took = started.elapsed().as_secs_f64() * 1000.0;
        writeln!(text, "rays {}  time_ms {took:.2}", request.rays).unwrap();
        rgb
    } else if request.samples == 0 {
        gpu::render_albedo(&scene, &params)?.rgb
    } else {
        // The first sample is timed with the pipeline already built.
        let mut session = gpu::PathSession::new(&scene, &params, &path, 0)?;
        session.add(height, 1)?;
        let mut one = f64::INFINITY;
        for _ in 0..5 {
            one = one.min(session.add(height, 1)?.seconds);
        }
        writeln!(text, "draw_one_sample_ms {:.2}", one * 1000.0).unwrap();
        let settings = trace::Settings {
            samples: request.samples,
            ..trace::Settings::default()
        };
        let start = Instant::now();
        let sums = gpu::render_path(&scene, &params, &settings, &path)?;
        writeln!(text, "draw_path_s {:.2}", start.elapsed().as_secs_f64()).unwrap();
        trace::finish_path(width, height, &sums.sums, sums.samples, &path)?
            .image
            .rgb
    };
    if let Some(dir) = request.out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    trace::write_png(&request.out, &Image { width, height, rgb })?;

    let mut remove_times = Vec::new();
    for p in &prepared {
        let start = Instant::now();
        scene.remove(p.region.pos());
        scene.wait()?;
        remove_times.push(start.elapsed().as_secs_f64());
    }
    writeln!(text, "remove  {}", milliseconds(remove_times)).unwrap();
    writeln!(
        text,
        "lists_longest_ms_with_removes {:.2}",
        scene.stats().lamps_longest.as_secs_f64() * 1000.0
    )
    .unwrap();
    writeln!(text, "written {}", request.out.display()).unwrap();
    writeln!(text, "wall_s {:.1}", started.elapsed().as_secs_f64()).unwrap();
    Ok(text)
}
