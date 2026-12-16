//! `chunkray columns`: scans regions into map columns and measures it.

use std::fmt::Write;
use std::time::Instant;

use bedrock::packs::PackStack;
use blocks::Registry;
use blocks::surface::TintColours;
use map::{BiomeSource, ClassTable, REGION_BLOCKS, RegionColumns, ScanStats};
use world::{Dimension, RegionPos, WorldSource};

use crate::map_models::BedrockMap;

/// What to scan.
pub struct Request {
    pub dim: Dimension,
    /// One region, or every region of the dimension.
    pub region: Option<[i32; 2]>,
    /// Block columns (x, z) to print.
    pub probes: Vec<[i32; 2]>,
    /// Where each column scan starts.
    pub start: map::ScanStart,
    pub threads: Option<usize>,
}

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Scans the regions of `request` and returns the report text.
pub fn run(
    source: &dyn WorldSource,
    stack: &PackStack,
    tints: TintColours,
    biomes: Option<&dyn BiomeSource>,
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    let regions: Vec<RegionPos> = match request.region {
        Some([x, z]) => vec![RegionPos { x, z }],
        None => map::regions_of(source, request.dim).map_err(|e| e.to_string())?,
    };
    let dim = request.dim;
    let probes = &request.probes;
    let (stats, checksum, kept, table_counts) = map::with_threads(request.threads, || {
        let mut registry = Registry::new();
        let mut models = BedrockMap::new(stack, &mut registry, tints, biomes);
        let mut table = ClassTable::new();
        let mut total = ScanStats::default();
        let mut checksum = 0xcbf2_9ce4_8422_2325u64;
        let mut kept: Vec<RegionColumns> = Vec::new();
        for r in &regions {
            let columns = map::scan_region(
                source,
                dim,
                request.start,
                r.x,
                r.z,
                &mut models,
                &mut table,
            )
            .map_err(|e| e.to_string())?;
            total.add(&columns.stats);
            checksum = fnv(checksum, &columns.checksum().to_le_bytes());
            if probes.iter().any(|p| {
                p[0].div_euclid(REGION_BLOCKS as i32) == r.x
                    && p[1].div_euclid(REGION_BLOCKS as i32) == r.z
            }) {
                kept.push(columns);
            }
        }
        Ok::<_, String>((total, checksum, kept, (table.keys(), table.models())))
    })??;
    let total_time = started.elapsed();

    let mut text = String::new();
    let secs = |d: std::time::Duration| d.as_secs_f64();
    writeln!(text, "regions  {}", regions.len()).unwrap();
    writeln!(text, "chunks  {}", stats.chunks).unwrap();
    writeln!(text, "columns  {}", stats.columns).unwrap();
    for (n, c) in stats.layer_counts.iter().enumerate() {
        writeln!(text, "layers_{n}  {c}").unwrap();
    }
    writeln!(text, "capped  {}", stats.capped).unwrap();
    writeln!(text, "bottomless  {}", stats.bottomless).unwrap();
    writeln!(text, "tilted_kept  {}", stats.tilted_kept).unwrap();
    writeln!(text, "tilted_dropped  {}", stats.tilted_dropped).unwrap();
    writeln!(text, "distinct_keys  {}", table_counts.0).unwrap();
    writeln!(text, "models  {}", table_counts.1).unwrap();
    writeln!(text, "rounds  {}", stats.rounds).unwrap();
    writeln!(text, "read_s  {:.2}", secs(stats.read)).unwrap();
    writeln!(text, "scan_s  {:.2}", secs(stats.scan)).unwrap();
    writeln!(text, "resolve_s  {:.2}", secs(stats.resolve)).unwrap();
    writeln!(text, "icons_s  {:.2}", secs(stats.icons)).unwrap();
    writeln!(text, "total_s  {:.2}", secs(total_time)).unwrap();
    writeln!(
        text,
        "columns_per_second  {:.0}",
        stats.columns as f64 / secs(total_time).max(1e-9)
    )
    .unwrap();
    writeln!(text, "checksum  {checksum:016x}").unwrap();

    for p in probes {
        let region = RegionPos {
            x: p[0].div_euclid(REGION_BLOCKS as i32),
            z: p[1].div_euclid(REGION_BLOCKS as i32),
        };
        let label = format!("probe {} {}", p[0], p[1]);
        let Some(r) = kept.iter().find(|r| r.region == region) else {
            writeln!(text, "{label}  its region was not scanned").unwrap();
            continue;
        };
        let (x, z) = (
            p[0].rem_euclid(REGION_BLOCKS as i32) as usize,
            p[1].rem_euclid(REGION_BLOCKS as i32) as usize,
        );
        if r.is_missing(x, z) {
            writeln!(text, "{label}  no chunk").unwrap();
            continue;
        }
        match r.biome(x, z) {
            Some(id) => writeln!(
                text,
                "  biome {id}  {}",
                bedrock::biome_names::biome_name(i32::from(id)).unwrap_or("unknown")
            )
            .unwrap(),
            None => writeln!(text, "  biome none").unwrap(),
        }
        let layers = r.column(x, z);
        writeln!(text, "{label}  {} layers", layers.len()).unwrap();
        for l in layers {
            let e = &r.palette[l.palette as usize];
            writeln!(
                text,
                "  y {}  {}  {}  {:?}",
                l.y,
                e.layer0.name,
                e.layer1.as_ref().map_or("-", |s| s.name.as_str()),
                e.class
            )
            .unwrap();
        }
    }
    Ok(text)
}
