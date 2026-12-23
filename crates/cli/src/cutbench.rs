//! `chunkray columns --bench cuts`: measures what a new height cut costs when a region is kept
//! in memory, and checks that the kept region gives the columns of a scan.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bedrock::BedrockWorld;
use bedrock::biomes::{BiomeSection, read_chunk_biomes};
use bedrock::packs::PackStack;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::TintColours;
use map::{
    BiomeSource, ClassTable, CutRuns, CutStore, HeightGrid, Look, MapLevel, MapModels,
    REGION_BLOCKS, RegionColumns, ScanStart, TileKey,
};
use project::{BedrockMap, MapShade};
use rayon::prelude::*;
use scene::CellModels;
use world::{Dimension, RegionPos, WorldSource};

/// The regions measured.
const REGIONS: usize = 12;
/// How often each timing is taken.
const REPEATS: usize = 3;
/// The heights asked for.
const HEIGHTS: [i32; 6] = [200, 100, 70, 62, 40, 0];
/// The view painted, in pixels.
const VIEW: (i32, i32) = (1280, 914);

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The best and the median of some timings, in milliseconds.
fn spread(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!("{:.1} / {:.1}", times[0], times[times.len() / 2])
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let started = Instant::now();
    let value = f();
    (value, ms(started.elapsed()))
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Mean and largest of the sizes, in MB.
fn sizes(bytes: &[usize]) -> String {
    format!(
        "{:.1} MB mean, {:.1} MB largest",
        mb(bytes.iter().sum::<usize>() / bytes.len()),
        mb(*bytes.iter().max().expect("a region"))
    )
}

/// The bytes of the biome records of a region, which the kept chunk tables need beside them.
fn biome_bytes(world: &BedrockWorld, dim: Dimension, r: RegionPos) -> Result<usize, String> {
    let mut total = 0;
    for i in 0..32 * 32 {
        let pos = world::ChunkPos {
            x: r.x * 32 + i % 32,
            z: r.z * 32 + i / 32,
        };
        let Some(b) = read_chunk_biomes(world, dim, pos).map_err(|e| e.to_string())? else {
            continue;
        };
        total += b.heights.len() * 2 + b.sections.len() * size_of::<BiomeSection>();
        for s in &b.sections {
            if let BiomeSection::Palette { palette, indices } = s {
                total += palette.len() * 4 + indices.len() * 2;
            }
        }
    }
    Ok(total)
}

/// The columns of `got` that differ from `want`: layers with their palette entries, biome and
/// whether the chunk is there.
fn differing(want: &RegionColumns, got: &RegionColumns) -> u64 {
    let side = REGION_BLOCKS;
    (0..side * side)
        .into_par_iter()
        .filter(|&i| {
            let (x, z) = (i % side, i / side);
            let (a, b) = (want.column(x, z), got.column(x, z));
            a.len() != b.len()
                || a.iter().zip(b).any(|(a, b)| {
                    a.y != b.y
                        || want.palette[a.palette as usize] != got.palette[b.palette as usize]
                })
                || want.biome(x, z) != got.biome(x, z)
                || want.is_missing(x, z) != got.is_missing(x, z)
        })
        .count() as u64
}

/// The colours of a biome as the GPU scene takes them.
fn colours(t: &TintColours) -> gpu::BiomeColours {
    gpu::BiomeColours {
        grass: t.grass,
        foliage: t.foliage,
        dry_foliage: t.dry_foliage,
        water: t.water,
        water_coverage: t.water_coverage,
    }
}

/// The stages from a new height to the painted tiles, in milliseconds.
const STAGES: [&str; 7] = [
    "cut (12 regions, all threads)",
    "looks",
    "heights for shading",
    "pack for the GPU",
    "upload",
    "paint, 1 block per pixel",
    "paint, 4 blocks per pixel",
];

/// One run of the chain from a new height to tiles, shaded and tinted by biome.
struct Chain<'a> {
    painter: &'a gpu::MapPainter,
    kept: &'a [CutRuns],
}

impl Chain<'_> {
    /// The times of the stages, and the tile paints at 1 and 4 blocks per pixel.
    fn run(
        &self,
        cut: i32,
        models: &mut dyn MapModels,
        classes: &mut ClassTable,
    ) -> Result<([f64; 7], [usize; 2]), String> {
        let mut t = [0.0; 7];
        let (columns, time) = timed(|| {
            self.kept
                .par_iter()
                .map(|k| k.columns(cut))
                .collect::<Vec<_>>()
        });
        t[0] = time;
        let (looks, time) = timed(|| {
            columns
                .iter()
                .map(|c| map::palette_looks(classes, models, &c.palette, &mut Default::default()))
                .collect::<Result<Vec<Vec<Arc<Look>>>, _>>()
        });
        let looks = looks.map_err(|e| e.to_string())?;
        t[1] = time;
        let (heights, time) = timed(|| {
            columns
                .iter()
                .zip(&looks)
                .map(|(c, l)| (c.region, map::region_heights(c, l)))
                .collect::<BTreeMap<_, _>>()
        });
        t[2] = time;
        let biome_ids: BTreeMap<RegionPos, Vec<u16>> = columns
            .iter()
            .map(|c| (c.region, c.biomes.clone()))
            .collect();
        let level = MapLevel::new(1, 1)?;
        let mut uploaded = Vec::new();
        for (c, l) in columns.iter().zip(&looks) {
            let (scene, time) = timed(|| {
                let grid = HeightGrid::around(c.region, &heights);
                let ids = map::region_biome_ids(c.region, &biome_ids);
                let of = |id: u16| models.biome_colours(id).map(|c| colours(&c));
                let mut scene = gpu::MapScene::new();
                scene.set_default_colours(colours(&models.default_colours()));
                let tint = gpu::TintInput {
                    ids: &ids,
                    colours: &of,
                };
                scene
                    .add_tinted_region(c, l, Some(&grid), &tint)
                    .map(|()| scene)
            });
            t[3] += time;
            let (region, time) = timed(|| self.painter.upload(&scene?, level));
            t[4] += time;
            uploaded.push(region?);
        }
        let mut paints = [0; 2];
        for (which, n) in [1, 4].into_iter().enumerate() {
            let level = MapLevel::new(n, 1)?;
            let (w, h) = (VIEW.0 * n as i32, VIEW.1 * n as i32);
            let keys = TileKey::touching(level, [-w / 2, -h / 2, w / 2, h / 2]);
            let started = Instant::now();
            for key in keys {
                let mut tile = None;
                for region in &uploaded {
                    let (x, z) = region.position();
                    if key.regions().iter().any(|r| (r.x, r.z) == (x, z)) {
                        let tile = tile.get_or_insert_with(|| self.painter.new_tile());
                        self.painter.paint(region, key, tile)?;
                        paints[which] += 1;
                    }
                }
            }
            t[5 + which] = ms(started.elapsed());
        }
        Ok((t, paints))
    }
}

/// Measures the overworld regions of `world` nearest to block (0, 0) and returns the report.
pub fn run(
    source: &dyn WorldSource,
    world: Option<&BedrockWorld>,
    stack: &PackStack,
    biome_tints: &BiomeTints,
    biomes: Option<&dyn BiomeSource>,
    dim: Dimension,
) -> Result<String, String> {
    let started = Instant::now();
    let text = |e: world::WorldError| e.to_string();
    let mut regions = map::regions_of(source, dim).map_err(text)?;
    // The distance of the region's centre from block (0, 0), in half regions.
    let far = |r: &RegionPos| {
        let (x, z) = (i64::from(2 * r.x + 1), i64::from(2 * r.z + 1));
        (x * x + z * z, *r)
    };
    regions.sort_by_key(far);
    regions.truncate(REGIONS);
    if regions.is_empty() {
        return Err("the dimension has no chunks".to_string());
    }
    let tints = biome_tints.colours("plains")?;
    let mut registry = Registry::new();
    let mut models =
        BedrockMap::new(stack, &mut registry, tints, biomes).with_biome_tints(biome_tints);
    let mut classes = ClassTable::with_split(true);
    let mut out = String::new();

    // Each region: today's scan, the chunk tables, the runs.
    let (mut stores, mut runs) = (Vec::new(), Vec::new());
    let (mut scan_ms, mut read_ms, mut cold_ms, mut build_ms) = (vec![], vec![], vec![], vec![]);
    for &r in &regions {
        let (scanned, time) = timed(|| {
            map::scan_region(
                source,
                dim,
                ScanStart::Top,
                r.x,
                r.z,
                &mut models,
                &mut classes,
            )
        });
        scanned.map_err(text)?;
        scan_ms.push(time);
        let (store, time) =
            timed(|| CutStore::read(source, dim, (r.x, r.z), &models, &mut classes));
        let store = store.map_err(text)?;
        read_ms.push(time);
        let (first, time) = timed(|| CutRuns::build(&store, &mut models, &mut classes));
        let mut built = first.map_err(text)?;
        cold_ms.push(time);
        let mut times = Vec::new();
        for _ in 0..REPEATS {
            let (again, time) = timed(|| CutRuns::build(&store, &mut models, &mut classes));
            built = again.map_err(text)?;
            times.push(time);
        }
        build_ms.push(times);
        stores.push(store);
        runs.push(built);
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    // The mean over the regions of each repeat.
    let by_repeat: Vec<f64> = (0..REPEATS)
        .map(|k| mean(&build_ms.iter().map(|t| t[k]).collect::<Vec<_>>()))
        .collect();

    let a_bytes: Vec<usize> = stores.iter().map(CutStore::bytes).collect();
    let b_bytes: Vec<usize> = runs.iter().map(CutRuns::bytes).collect();
    writeln!(out, "regions  {}", regions.len()).unwrap();
    writeln!(out, "threads  {}", rayon::current_num_threads()).unwrap();
    writeln!(
        out,
        "scan_today_ms per region (mean)  {:.0}",
        mean(&scan_ms)
    )
    .unwrap();
    writeln!(
        out,
        "read_chunks_ms per region (mean)  {:.0}",
        mean(&read_ms)
    )
    .unwrap();
    writeln!(out, "\nA: chunk tables kept").unwrap();
    writeln!(out, "bytes per region  {}", sizes(&a_bytes)).unwrap();
    if let Some(world) = world {
        let biome: Vec<usize> = regions
            .iter()
            .map(|&r| biome_bytes(world, dim, r))
            .collect::<Result<_, _>>()?;
        writeln!(out, "biome records kept with them  {}", sizes(&biome)).unwrap();
    }
    writeln!(out, "time to make  0 (the scan already reads them)").unwrap();
    writeln!(out, "\nB: runs").unwrap();
    writeln!(out, "bytes per region  {}", sizes(&b_bytes)).unwrap();
    let largest = |f: fn((usize, usize)) -> usize| runs.iter().map(|r| f(r.sizes())).max();
    writeln!(
        out,
        "largest run count  {}, largest palette  {}",
        largest(|s| s.0).unwrap_or(0),
        largest(|s| s.1).unwrap_or(0)
    )
    .unwrap();
    writeln!(
        out,
        "first build, with new models and icons, ms per region (mean, largest)  {:.0}, {:.0}",
        mean(&cold_ms),
        cold_ms.iter().fold(0.0f64, |a, &b| a.max(b))
    )
    .unwrap();
    writeln!(
        out,
        "build again, ms per region (best / median)  {}",
        spread(by_repeat)
    )
    .unwrap();

    // The queries, in milliseconds as best / median of the repeats.
    let single = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .map_err(|e| e.to_string())?;
    writeln!(out, "\nnew height, ms (best / median of {REPEATS})").unwrap();
    writeln!(
        out,
        "height\tA 1 region 1 thread\tA {REGIONS} all threads\tB 1 region 1 thread\tB {REGIONS} all threads"
    )
    .unwrap();
    let lost = || "a cell key is not resolved".to_string();
    for cut in HEIGHTS {
        let mut row = [vec![], vec![], vec![], vec![]];
        for _ in 0..REPEATS {
            let mut one = [0.0; 2];
            for (store, built) in stores.iter().zip(&runs) {
                // CutStore is measured through the same table of classes as the scan.
                let (a, time) =
                    single.install(|| timed(|| store.columns(cut, models.rules(), &classes)));
                a.map_err(text)?.ok_or_else(lost)?;
                one[0] += time;
                one[1] += single.install(|| timed(|| built.columns(cut))).1;
            }
            row[0].push(one[0] / regions.len() as f64);
            row[2].push(one[1] / regions.len() as f64);
            let rules = models.rules();
            let (all, time) = timed(|| {
                stores
                    .par_iter()
                    .map(|s| s.columns(cut, rules, &classes))
                    .collect::<Result<Vec<_>, _>>()
            });
            all.map_err(text)?;
            row[1].push(time);
            row[3].push(timed(|| runs.par_iter().map(|r| r.columns(cut)).collect::<Vec<_>>()).1);
        }
        let [a, b, c, d] = row.map(spread);
        writeln!(out, "{cut}\t{a}\t{b}\t{c}\t{d}").unwrap();
    }

    // The check: every region and height against a scan of the world.
    writeln!(out, "\ncheck against scan_region, columns that differ").unwrap();
    writeln!(out, "height\tA\tB\tscan today ms per region").unwrap();
    let mut total = 0;
    for cut in HEIGHTS {
        let (mut a, mut b, mut time) = (0, 0, 0.0);
        for ((&r, store), built) in regions.iter().zip(&stores).zip(&runs) {
            let (want, t) = timed(|| {
                map::scan_region(
                    source,
                    dim,
                    ScanStart::Cut(cut),
                    r.x,
                    r.z,
                    &mut models,
                    &mut classes,
                )
            });
            let want = want.map_err(text)?;
            time += t;
            let kept = store.columns(cut, models.rules(), &classes).map_err(text)?;
            a += differing(&want, &kept.ok_or_else(lost)?);
            b += differing(&want, &built.columns(cut));
        }
        total += a + b;
        writeln!(out, "{cut}\t{a}\t{b}\t{:.0}", time / regions.len() as f64).unwrap();
    }
    writeln!(out, "columns_different  {total}").unwrap();

    // From a new height to the picture.
    let device = gpu::Gpu::open(None)?;
    let shade = MapShade::default();
    let painter = gpu::MapPainter::new(
        &device,
        Some(map::ShadeOptions {
            sun: trace::sun_at_angles(shade.azimuth, shade.altitude),
            water_depth: shade.water_depth,
        }),
        Default::default(),
    );
    let chain = Chain {
        painter: &painter,
        kept: &runs,
    };
    // Once unmeasured, to build the pipelines and buffers.
    chain.run(HEIGHTS[0], &mut models, &mut classes)?;
    writeln!(
        out,
        "\nnew height to tiles, B, {REGIONS} regions, shaded and tinted, {} x {} view, ms (best / median)",
        VIEW.0, VIEW.1
    )
    .unwrap();
    writeln!(out, "gpu  {}", device.adapter.get_info().name).unwrap();
    let mut table: Vec<Vec<String>> = STAGES.iter().map(|s| vec![s.to_string()]).collect();
    let mut totals = [
        vec!["total, 1 bpp".to_string()],
        vec!["total, 4 bpp".to_string()],
    ];
    let mut paints = [0; 2];
    for cut in HEIGHTS {
        let mut times = Vec::new();
        for _ in 0..REPEATS {
            let (t, p) = chain.run(cut, &mut models, &mut classes)?;
            times.push(t);
            paints = p;
        }
        for (i, row) in table.iter_mut().enumerate() {
            row.push(spread(times.iter().map(|t| t[i]).collect()));
        }
        for (i, row) in totals.iter_mut().enumerate() {
            row.push(spread(
                times
                    .iter()
                    .map(|t| t[..5].iter().sum::<f64>() + t[5 + i])
                    .collect(),
            ));
        }
    }
    let heads: Vec<String> = HEIGHTS.iter().map(i32::to_string).collect();
    writeln!(out, "stage\t{}", heads.join("\t")).unwrap();
    for row in table.iter().chain(&totals) {
        writeln!(out, "{}", row.join("\t")).unwrap();
    }
    writeln!(
        out,
        "tile paints  {} at 1 block per pixel, {} at 4",
        paints[0], paints[1]
    )
    .unwrap();
    writeln!(out, "run_s  {:.0}", started.elapsed().as_secs_f64()).unwrap();
    Ok(out)
}
