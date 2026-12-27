//! `lumlith iso --whole`: all land of a dimension as one picture of the isometric view.

use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use map::MapLevel;
use project::{ISO_SAVE_BUDGET, IsoJob, IsoSettings, JobState, OpenWorld, Packs, Stage, Tints};
use trace::PathSettings;

use crate::isodraw::Request;
use crate::isotiles::Tiled;

/// The time between two lines of progress.
const TELL_EVERY: Duration = Duration::from_secs(5);

/// Saves the picture and returns the report text; the progress goes to the error output.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    request: &Request,
    tiled: Tiled,
) -> Result<String, String> {
    let ppb = request.pixels_per_block;
    let level = if ppb >= 1.0 {
        MapLevel::new(1, ppb as usize)?
    } else {
        MapLevel::new((1.0 / ppb) as usize, 1)?
    };
    let job = IsoJob {
        settings: IsoSettings {
            dim: request.dim,
            cut: tiled.top,
            yaw: request.yaw,
            light: PathSettings {
                sun: trace::sun_at_time(request.time),
                place: project::place_of(request.dim),
                vibrant: tiled.vibrant,
                ..PathSettings::default()
            },
            sun_turn: request.sun_turn,
            flat: request.flat,
            fancy: tiled.fancy,
            samples: request.samples,
            clean: !tiled.no_clean,
            cache_dir: request.cache_dir.clone(),
            budget: tiled.budget_mb.map_or(ISO_SAVE_BUDGET, |m| m << 20),
            threads: request.threads,
        },
        level,
        area: None,
        step: Duration::from_millis(50),
        rest: Duration::ZERO,
    };
    let device = gpu::Gpu::open(None)?;
    let told = Mutex::new((Instant::now(), None));
    let state = JobState::listened(Arc::default(), move |state| {
        let Ok(mut told) = told.lock() else {
            return;
        };
        let (done, total) = state.progress();
        let stage = state.stage();
        let due = told.0.elapsed() >= TELL_EVERY || told.1 != Some(stage);
        if due && total > 0 {
            let what = match stage {
                Stage::Regions => "regions",
                _ => "tiles",
            };
            eprintln!("{what} {done} of {total}");
            *told = (Instant::now(), Some(stage));
        }
    });
    let saved = job
        .save(opened, packs, biome_tints, &device, &request.out, &state)
        .map_err(|e| e.to_string())?
        .ok_or("cancelled")?;
    let [u0, v0, u1, v1] = saved.area;
    Ok(format!(
        "image {}x{}  pixels {}  area_pixels {u0} {v0} {u1} {v1}  tiles {}\n\
         bounds_s {:.1}  draw_and_write_s {:.1}  peak_graphics_MB {}\n\
         written {}\n",
        saved.size[0],
        saved.size[1],
        u64::from(saved.size[0]) * u64::from(saved.size[1]),
        saved.tiles,
        saved.bounds.as_secs_f64(),
        saved.draw.as_secs_f64(),
        saved.card_bytes >> 20,
        request.out.display()
    ))
}
