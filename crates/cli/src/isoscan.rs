//! `chunkray iso-scan`: per region, how many bricks the isometric view has to keep.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use blocks::Registry;
use map::REGION_BLOCKS;
use scene::{BRICK, Brick, RenderBox};
use world::{Dimension, RegionPos, WorldSource};

/// The most regions held in memory at once.
const MAX_JOBS: usize = 8;

/// What to scan.
pub struct Request {
    pub dim: Dimension,
    /// Only the regions that touch this block area (x0, z0, x1, z1); `None` for all.
    pub area: Option<[i32; 4]>,
    /// Blocks read around each region, a multiple of 8.
    pub margin: i32,
    pub threads: Option<usize>,
}

/// The counts of one region.
#[derive(Clone, Copy, Default)]
struct Counts {
    chunks: u64,
    stored_before: u64,
    stored_after: u64,
    uniform: u64,
    hidden: u64,
    build: Duration,
    pass: Duration,
}

impl Counts {
    /// A stored brick is 512 ids of two bytes.
    fn bytes(&self) -> u64 {
        self.stored_after * 1024
    }

    fn add(&mut self, other: &Counts) {
        self.chunks += other.chunks;
        self.stored_before += other.stored_before;
        self.stored_after += other.stored_after;
        self.uniform += other.uniform;
        self.hidden += other.hidden;
        self.build += other.build;
        self.pass += other.pass;
    }

    fn row(&self, name: &str) -> String {
        format!(
            "{name:<12} {:>7} {:>10} {:>10} {:>9} {:>10} {:>13} {:>8.2} {:>7.2}",
            self.chunks,
            self.stored_before,
            self.stored_after,
            self.uniform,
            self.hidden,
            self.bytes(),
            self.build.as_secs_f64(),
            self.pass.as_secs_f64(),
        )
    }
}

/// Reads, builds and scans one region.
fn scan_region(
    source: &dyn WorldSource,
    stack: &PackStack,
    request: &Request,
    (min_y, max_y): (i32, i32),
    region: RegionPos,
) -> Result<Counts, String> {
    let side = REGION_BLOCKS as i32;
    let m = request.margin;
    let bbox = RenderBox::new(
        request.dim,
        [region.x * side - m, min_y, region.z * side - m],
        [(region.x + 1) * side + m, max_y, (region.z + 1) * side + m],
    )
    .map_err(|e| e.to_string())?;
    let started = Instant::now();
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut registry);
    let (scene, _) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;
    let build = started.elapsed();

    let started = Instant::now();
    let keep = iso::visible_bricks(&scene, &iso::occluding_ids(&scene, &registry));
    let pass = started.elapsed();

    let mut counts = Counts {
        build,
        pass,
        ..Counts::default()
    };
    // Only the bricks of the region itself count, not those of the margin.
    let first = m as usize / BRICK;
    let span = first..first + REGION_BLOCKS / BRICK;
    for by in 0..scene.grid()[1] {
        for bz in span.clone() {
            for bx in span.clone() {
                let brick = scene.brick(bx, by, bz);
                let stored = matches!(brick, Brick::Stored(_));
                counts.stored_before += u64::from(stored);
                if !keep.get(bx, by, bz) {
                    counts.hidden += 1;
                } else if stored {
                    counts.stored_after += 1;
                } else if matches!(brick, Brick::Uniform(_)) {
                    counts.uniform += 1;
                }
            }
        }
    }
    Ok(counts)
}

/// Scans the regions of `request` and returns the report text.
pub fn run(
    source: &dyn WorldSource,
    stack: &PackStack,
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    let bounds = source
        .bounds(request.dim)
        .map_err(|e| e.to_string())?
        .ok_or("the dimension has no chunks")?;
    let mut chunks: BTreeMap<RegionPos, u64> = BTreeMap::new();
    for c in source.chunks(request.dim).map_err(|e| e.to_string())? {
        *chunks.entry(c.region()).or_default() += 1;
    }
    let side = REGION_BLOCKS as i32;
    if let Some([x0, z0, x1, z1]) = request.area {
        chunks.retain(|r, _| {
            r.x * side < x1 && (r.x + 1) * side > x0 && r.z * side < z1 && (r.z + 1) * side > z0
        });
    }
    let regions: Vec<(RegionPos, u64)> = chunks.into_iter().collect();
    if regions.is_empty() {
        return Err("no region has chunks here".to_string());
    }

    let threads = match request.threads {
        Some(n) => n,
        None => std::thread::available_parallelism().map_or(1, |n| n.get()),
    };
    let jobs = threads.min(MAX_JOBS).min(regions.len());
    let next = AtomicUsize::new(0);
    let done = Mutex::new(vec![None; regions.len()]);
    let y_range = (bounds.min_y, bounds.max_y);
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..jobs)
            .map(|_| {
                s.spawn(|| -> Result<(), String> {
                    // A pool of its own, so that no region's time includes another's work.
                    let pool = rayon::ThreadPoolBuilder::new()
                        .num_threads((threads / jobs).max(1))
                        .build()
                        .map_err(|e| e.to_string())?;
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(region, chunks)) = regions.get(i) else {
                            return Ok(());
                        };
                        let mut counts =
                            pool.install(|| scan_region(source, stack, request, y_range, region))?;
                        counts.chunks = chunks;
                        done.lock().map_err(|e| e.to_string())?[i] = Some(counts);
                        eprintln!("region {} {} done", region.x, region.z);
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .try_for_each(|w| w.join().map_err(|_| "a worker failed".to_string())?)
    })?;
    let wall = started.elapsed();
    let done: Vec<Counts> = done
        .into_inner()
        .map_err(|e| e.to_string())?
        .into_iter()
        .flatten()
        .collect();

    let mut text = String::new();
    writeln!(
        text,
        "margin {}  y {}..{}  threads {threads}  regions at once {jobs}",
        request.margin, y_range.0, y_range.1
    )
    .unwrap();
    writeln!(
        text,
        "{:<12} {:>7} {:>10} {:>10} {:>9} {:>10} {:>13} {:>8} {:>7}",
        "region", "chunks", "stored", "kept", "uniform", "hidden", "bytes", "build_s", "pass_s"
    )
    .unwrap();
    let mut total = Counts::default();
    for (&(region, _), counts) in regions.iter().zip(&done) {
        writeln!(
            text,
            "{}",
            counts.row(&format!("{},{}", region.x, region.z))
        )
        .unwrap();
        total.add(counts);
    }
    writeln!(text, "{}", total.row("total")).unwrap();
    let mut by_bytes: Vec<(u64, RegionPos)> = regions
        .iter()
        .zip(&done)
        .map(|(&(region, _), c)| (c.bytes(), region))
        .collect();
    by_bytes.sort_unstable();
    if let Some(&(bytes, region)) = by_bytes.last() {
        writeln!(text, "largest  {},{}  {bytes} bytes", region.x, region.z).unwrap();
    }
    let n = by_bytes.len();
    let median = (by_bytes[(n - 1) / 2].0 + by_bytes[n / 2].0) / 2;
    writeln!(text, "median  {median} bytes").unwrap();
    writeln!(text, "bytes_before  {}", total.stored_before * 1024).unwrap();
    writeln!(text, "wall_s  {:.2}", wall.as_secs_f64()).unwrap();
    Ok(text)
}
