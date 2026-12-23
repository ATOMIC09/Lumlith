//! `chunkray iso-scan`: per region, how many bricks the isometric view has to keep, and the
//! region cache files.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use bedrock::packs::PackStack;
use bedrock::scene_cells::{BedrockCells, BedrockRules};
use blocks::Registry;
use iso::{Counts, DIRECTIONS, Direction, IsoCache, Region, ScanParams, ScanTimes, Seen};
use map::{BiomeSource, REGION_BLOCKS};
use scene::CellModels;
use world::{Dimension, RegionPos, WorldSource};

/// The most regions held in memory at once.
const MAX_JOBS: usize = 8;

/// How to get the regions.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub source: &'a dyn WorldSource,
    pub stack: &'a PackStack,
    pub biomes: Option<&'a dyn BiomeSource>,
    pub dim: Dimension,
    pub cut: Option<i32>,
    /// Blocks read around each region, a multiple of 8.
    pub margin: i32,
    pub threads: Option<usize>,
    /// Scan for this direction only; `None` for all four.
    pub side: Option<Direction>,
}

impl Job<'_> {
    fn threads(&self) -> usize {
        self.threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
    }

    /// The cache in `dir`, which needs a world that can say when it changes.
    pub fn cache(&self, dir: &std::path::Path) -> Result<IsoCache, String> {
        let stamp = self
            .source
            .stamp()
            .ok_or("this world has no stamp, so it cannot be cached")?;
        Ok(IsoCache::new(dir, stamp, self.cut, self.margin))
    }
}

/// One region and where it came from.
pub struct Got {
    pub region: Region,
    pub loaded: bool,
    /// Zero for a loaded region.
    pub times: ScanTimes,
    /// The size of the cache file, with a cache.
    pub file: Option<u64>,
}

/// The region from the cache, or scanned and then stored.
fn region(job: &Job<'_>, cache: Option<&IsoCache>, pos: RegionPos) -> Result<Got, String> {
    if let Some((region, size)) = cache.and_then(|c| c.load(job.dim, pos)) {
        return Ok(Got {
            region,
            loaded: true,
            times: ScanTimes::default(),
            file: Some(size),
        });
    }
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(job.stack, &mut registry);
    let mut look = |layer0: &_, layer1: Option<&_>, ctx| {
        let model = cells.model(layer0, layer1, ctx).id;
        Seen {
            model,
            occluding: iso::is_occluding(cells.registry().get(model)),
        }
    };
    let params = ScanParams {
        dim: job.dim,
        region: pos,
        cut: job.cut,
        margin: job.margin,
    };
    let directions = job.side.map_or(DIRECTIONS.to_vec(), |d| vec![d]);
    let (region, times) = iso::scan_region_while(
        job.source,
        &BedrockRules,
        &mut look,
        job.biomes,
        params,
        &directions,
        &|| true,
    )?;
    let file = cache
        .map(|c| c.store(&region))
        .transpose()
        .map_err(|e| format!("cannot write the cache: {e}"))?;
    Ok(Got {
        region,
        loaded: false,
        times,
        file,
    })
}

/// The regions with chunks that touch `area` (x0, z0, x1, z1), or all of them, each with its
/// number of chunks.
pub fn positions(
    source: &dyn WorldSource,
    dim: Dimension,
    area: Option<[i32; 4]>,
) -> Result<Vec<RegionPos>, String> {
    let mut chunks: BTreeMap<RegionPos, u64> = BTreeMap::new();
    for c in source.chunks(dim).map_err(|e| e.to_string())? {
        *chunks.entry(c.region()).or_default() += 1;
    }
    let side = REGION_BLOCKS as i32;
    if let Some([x0, z0, x1, z1]) = area {
        chunks.retain(|r, _| {
            r.x * side < x1 && (r.x + 1) * side > x0 && r.z * side < z1 && (r.z + 1) * side > z0
        });
    }
    Ok(chunks.into_keys().collect())
}

/// Loads or scans the regions at `at`, several at once, and returns `each` of them in order.
pub fn gather<T: Send>(
    job: &Job<'_>,
    cache: Option<&IsoCache>,
    at: &[RegionPos],
    each: impl Fn(Got) -> T + Sync,
) -> Result<Vec<T>, String> {
    let threads = job.threads();
    let jobs = threads.min(MAX_JOBS).min(at.len());
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Option<T>>> = Mutex::new(at.iter().map(|_| None).collect());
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
                        let Some(&pos) = at.get(i) else {
                            return Ok(());
                        };
                        let got = pool.install(|| region(job, cache, pos))?;
                        let how = if got.loaded { "loaded" } else { "scanned" };
                        let value = each(got);
                        done.lock().map_err(|e| e.to_string())?[i] = Some(value);
                        eprintln!("region {} {} {how}", pos.x, pos.z);
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .try_for_each(|w| w.join().map_err(|_| "a worker failed".to_string())?)
    })?;
    let done = done.into_inner().map_err(|e| e.to_string())?;
    Ok(done.into_iter().flatten().collect())
}

/// What the table says of one region.
struct Row {
    pos: RegionPos,
    counts: Counts,
    loaded: bool,
    times: ScanTimes,
    file: Option<u64>,
}

/// A stored brick is 512 ids of two bytes.
fn bytes(counts: &Counts) -> u64 {
    counts.kept * 1024
}

fn line(name: &str, from: &str, c: &Counts, times: ScanTimes, file: Option<u64>) -> String {
    format!(
        "{name:<12} {from:<7} {:>7} {:>10} {:>10} {:>9} {:>10} {:>13} {:>10} {:>8.2} {:>7.2}",
        c.chunks,
        c.stored,
        c.kept,
        c.uniform,
        c.hidden,
        bytes(c),
        file.map_or("-".to_string(), |f| f.to_string()),
        times.build.as_secs_f64(),
        times.pass.as_secs_f64(),
    )
}

/// The median of `values`, which are sorted.
fn median(values: &[u64]) -> u64 {
    let n = values.len();
    (values[(n - 1) / 2] + values[n / 2]) / 2
}

/// Scans the regions of `job` that touch `area` and returns the report text.
pub fn run(
    job: &Job<'_>,
    area: Option<[i32; 4]>,
    cache_dir: Option<PathBuf>,
) -> Result<String, String> {
    let started = Instant::now();
    let cache = cache_dir.map(|d| job.cache(&d)).transpose()?;
    let at = positions(job.source, job.dim, area)?;
    if at.is_empty() {
        return Err("no region has chunks here".to_string());
    }
    let rows = gather(job, cache.as_ref(), &at, |got| Row {
        pos: got.region.pos(),
        counts: got.region.counts(),
        loaded: got.loaded,
        times: got.times,
        file: got.file,
    })?;
    let wall = started.elapsed();

    let (min_y, max_y) = iso::heights(job.dim, job.cut)?;
    let threads = job.threads();
    let mut text = String::new();
    writeln!(
        text,
        "margin {}  y {min_y}..{max_y}  threads {threads}  regions at once {}",
        job.margin,
        threads.min(MAX_JOBS).min(at.len()),
    )
    .unwrap();
    writeln!(
        text,
        "{:<12} {:<7} {:>7} {:>10} {:>10} {:>9} {:>10} {:>13} {:>10} {:>8} {:>7}",
        "region",
        "from",
        "chunks",
        "stored",
        "kept",
        "uniform",
        "hidden",
        "bytes",
        "file",
        "build_s",
        "pass_s"
    )
    .unwrap();
    let mut total = Counts::default();
    let mut times = ScanTimes::default();
    for row in &rows {
        let c = row.counts;
        let from = if row.loaded { "cache" } else { "scan" };
        let name = format!("{},{}", row.pos.x, row.pos.z);
        writeln!(text, "{}", line(&name, from, &c, row.times, row.file)).unwrap();
        total.chunks += c.chunks;
        total.stored += c.stored;
        total.kept += c.kept;
        total.uniform += c.uniform;
        total.hidden += c.hidden;
        times.build += row.times.build;
        times.read += row.times.read;
        times.pass += row.times.pass;
    }
    let loaded = rows.iter().filter(|r| r.loaded).count();
    let file_total = cache
        .is_some()
        .then(|| rows.iter().filter_map(|r| r.file).sum());
    writeln!(text, "{}", line("total", "", &total, times, file_total)).unwrap();
    writeln!(
        text,
        "regions {}  loaded {loaded}  scanned {}",
        rows.len(),
        rows.len() - loaded
    )
    .unwrap();
    let mut by_bytes: Vec<(u64, RegionPos)> =
        rows.iter().map(|r| (bytes(&r.counts), r.pos)).collect();
    by_bytes.sort_unstable();
    if let Some(&(size, pos)) = by_bytes.last() {
        writeln!(text, "largest  {},{}  {size} bytes", pos.x, pos.z).unwrap();
    }
    let sizes: Vec<u64> = by_bytes.iter().map(|b| b.0).collect();
    writeln!(text, "median  {} bytes", median(&sizes)).unwrap();
    writeln!(text, "bytes_before  {}", total.stored * 1024).unwrap();
    let mut files: Vec<u64> = rows.iter().filter_map(|r| r.file).collect();
    files.sort_unstable();
    if let Some(&largest) = files.last() {
        writeln!(
            text,
            "files  total {}  median {}  largest {largest}",
            files.iter().sum::<u64>(),
            median(&files)
        )
        .unwrap();
    }
    let steps = [
        ("read", times.read),
        ("cells", times.build.saturating_sub(times.read)),
        ("pass", times.pass),
    ];
    let all: f64 = steps.iter().map(|s| s.1.as_secs_f64()).sum();
    if let Some((name, t)) = steps.iter().max_by_key(|s| s.1).filter(|_| all > 0.0) {
        let shares: Vec<String> = steps
            .iter()
            .map(|(n, t)| format!("{n} {:.2} s", t.as_secs_f64()))
            .collect();
        writeln!(text, "steps  {}", shares.join("  ")).unwrap();
        let share = 100.0 * t.as_secs_f64() / all;
        writeln!(text, "slowest_step  {name} {share:.0}%").unwrap();
    }
    writeln!(text, "wall_s  {:.2}", wall.as_secs_f64()).unwrap();
    Ok(text)
}
