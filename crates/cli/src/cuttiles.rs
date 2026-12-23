//! The second part of `chunkray columns --bench cuts`: the map's tiles following a height cut
//! that is dragged, around the spawn point, and their check against tiles made for one height.

use std::fmt::Write;
use std::time::{Duration, Instant};

use bedrock::tints::BiomeTints;
use map::{Empty, MapLevel, TileKey};
use project::{
    Error, MapShade, MapTiles, OpenWorld, Packs, Tile, TileSettings, scan_start, with_map_tiles,
};
use world::Dimension;

/// The view, in pixels.
const VIEW: (i32, i32) = (1280, 914);
/// The blocks per pixel of the views.
const ZOOMS: [usize; 2] = [1, 4];
/// The most bytes of runs held.
const RUN_LIMIT: usize = 1 << 30;
/// Of the dragged heights, every this many is checked: 6 in all.
const CHECK_EVERY: usize = 5;
/// A painting time that does not stop a step.
const ALL: Duration = Duration::MAX;

/// The heights of the drag, one after another.
fn heights() -> Vec<i32> {
    (0..30).map(|i| 120 - 3 * i).collect()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The tiles of the view around `centre`, the nearest to it first.
fn view(blocks_per_pixel: usize, [x, z]: [i32; 2]) -> Result<Vec<TileKey>, Error> {
    let level = MapLevel::new(blocks_per_pixel, 1).map_err(Error::Other)?;
    let n = blocks_per_pixel as i32;
    let (w, h) = (VIEW.0 * n / 2, VIEW.1 * n / 2);
    let mut keys = TileKey::touching(level, [x - w, z - h, x + w, z + h]);
    keys.sort_by_key(|k| {
        let [x0, z0, x1, z1] = k.area();
        let dx = i64::from(x0 + x1) / 2 - i64::from(x);
        let dz = i64::from(z0 + z1) / 2 - i64::from(z);
        dx * dx + dz * dz
    });
    Ok(keys)
}

/// Steps until the tiles are finished.
fn finish(tiles: &mut MapTiles<'_>, keys: &[TileKey]) -> Result<(), Error> {
    let mut steps = 0;
    while tiles.step(keys, ALL)?.missing > 0 {
        steps += 1;
        if steps > 10_000 {
            return Err(Error::Other("the tiles do not finish".to_string()));
        }
    }
    Ok(())
}

/// The bytes of the finished tiles; `None` for a tile without regions.
fn read(tiles: &MapTiles<'_>, keys: &[TileKey]) -> Result<Vec<Option<Vec<u8>>>, Error> {
    keys.iter()
        .map(|&k| match tiles.tile(k) {
            Tile::Finished(tile) => tile.map(|t| tiles.read_tile(&t)).transpose(),
            _ => Err(Error::Other("a tile is not finished".to_string())),
        })
        .collect()
}

/// What the kept maker gives: the report so far, and the tiles of the checked heights.
type Dragged = (String, Vec<(i32, Vec<Option<Vec<u8>>>)>);

/// Builds the runs, drags the height and finishes the tiles of the heights to check.
fn drag(tiles: &mut MapTiles<'_>, keys: &[TileKey]) -> Result<Dragged, Error> {
    let mut out = String::new();
    // While dragging nothing is scanned, so the steps paint what the runs give and build them.
    tiles.set_dragging(true);
    tiles.keep_runs(Some(RUN_LIMIT));
    let started = Instant::now();
    while tiles.step(keys, ALL)?.runs_lacking > 0 {}
    writeln!(
        out,
        "build the runs  {:.1} s, {:.0} MB",
        started.elapsed().as_secs_f64(),
        tiles.runs_bytes() as f64 / (1024.0 * 1024.0)
    )
    .unwrap();

    // Once unmeasured, for the pipelines.
    tiles.set_cut(Some(121));
    tiles.step(keys, ALL)?;
    let before = tiles.stats();
    let mut times = Vec::new();
    let (mut missing, mut undrawn, mut painted) = (0, 0, 0);
    for &height in &heights() {
        let started = Instant::now();
        tiles.set_cut(Some(height));
        let step = tiles.step(keys, ALL)?;
        times.push(ms(started.elapsed()));
        missing = missing.max(step.missing);
        undrawn = undrawn.max(step.undrawn);
        painted = painted.max(step.painted.len());
    }
    let after = tiles.stats();
    let count = times.len() as f64;
    times.sort_by(f64::total_cmp);
    writeln!(
        out,
        "drag, {} heights, ms from set_cut to the tiles painted: median {:.1}, 95% {:.1}, longest {:.1}",
        times.len(),
        times[times.len() / 2],
        times[(times.len() * 95).div_ceil(100) - 1],
        times[times.len() - 1]
    )
    .unwrap();
    writeln!(
        out,
        "of which mean ms: cut {:.1}, looks {:.1}, pack and upload {:.1}, paint {:.1}",
        ms(after.cutting - before.cutting) / count,
        ms(after.resolve - before.resolve) / count,
        ms(after.upload - before.upload) / count,
        ms(after.paint - before.paint) / count
    )
    .unwrap();
    writeln!(
        out,
        "regions per height (most): painted {painted}, only a draft or nothing {missing}, nothing {undrawn}; scans {}",
        after.scanned - before.scanned
    )
    .unwrap();

    let mut checked = Vec::new();
    for &height in heights().iter().step_by(CHECK_EVERY) {
        // As when a drag ends at this height.
        tiles.set_dragging(true);
        tiles.set_cut(Some(height));
        tiles.step(keys, ALL)?;
        tiles.set_dragging(false);
        finish(tiles, keys)?;
        checked.push((height, read(tiles, keys)?));
    }
    Ok((out, checked))
}

/// Measures and checks the views around the spawn point of `opened`.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &BiomeTints,
    dim: Dimension,
    threads: Option<usize>,
) -> Result<String, String> {
    let text = |e: Error| e.to_string();
    let device = gpu::Gpu::open(None)?;
    let settings = TileSettings {
        dim,
        start: scan_start(dim, None),
        shade: Some(MapShade::default()),
        empty: Empty::Black,
        column_tints: true,
        tint_colours: biome_tints.colours("plains")?,
        cache_dir: None,
        threads,
    };
    let centre = opened.spawn().unwrap_or([0, 0]);
    let mut out = String::new();
    for n in ZOOMS {
        let started = Instant::now();
        let keys = view(n, centre).map_err(text)?;
        writeln!(
            out,
            "\ntiles around the spawn point, {} x {} view, {n} blocks per pixel, {} tiles",
            VIEW.0,
            VIEW.1,
            keys.len()
        )
        .unwrap();
        let (report, checked) =
            with_map_tiles(opened, packs, biome_tints, &device, &settings, |tiles| {
                drag(tiles, &keys)
            })
            .and_then(|d| d)
            .map_err(text)?;
        out.push_str(&report);
        let mut different = 0;
        for (height, got) in &checked {
            let fresh = TileSettings {
                start: scan_start(dim, Some(*height)),
                ..settings.clone()
            };
            let want = with_map_tiles(opened, packs, biome_tints, &device, &fresh, |tiles| {
                finish(tiles, &keys)?;
                read(tiles, &keys)
            })
            .and_then(|d| d)
            .map_err(text)?;
            different += want.iter().zip(got).filter(|(a, b)| a != b).count();
        }
        let list: Vec<String> = checked.iter().map(|c| c.0.to_string()).collect();
        writeln!(
            out,
            "check against new tiles at heights {}: tiles_different  {different} of {}",
            list.join(" "),
            keys.len() * checked.len()
        )
        .unwrap();
        writeln!(out, "view_s  {:.0}", started.elapsed().as_secs_f64()).unwrap();
    }
    Ok(out)
}
