//! A path session with its batches cut in several ways, timed and compared with the plain render.

use std::time::Instant;

use crate::albedo::GpuScene;
use crate::camera::CameraParams;
use crate::path::{PathSums, render_path};
use crate::session::{PathBatch, PathSession, WINDOW_TARGET_SECONDS};

/// One row of the session table.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionCase {
    /// How the batches were cut.
    pub name: &'static str,
    /// Batches run.
    pub batches: u32,
    /// Milliseconds of the longest batch.
    pub longest_ms: f64,
    /// Rows of the longest batch.
    pub longest_rows: u32,
    /// Samples of the longest batch.
    pub longest_samples: u32,
    /// Milliseconds until every pixel had a sample.
    pub first_pass_ms: f64,
    /// Million samples per second over all batches.
    pub msamples_per_second: f64,
    /// FNV-1a 64 of the bytes of the sums.
    pub sums_fnv: u64,
    /// The sums and both flag lists equal the plain render's, bit for bit.
    pub equal: bool,
}

/// FNV-1a 64 over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Runs `next` until it has no batch left, then reads and compares the sums.
fn measure(
    name: &'static str,
    session: &mut PathSession,
    reference: &PathSums,
    mut next: impl FnMut(&mut PathSession) -> Result<Option<PathBatch>, String>,
) -> Result<SessionCase, String> {
    let started = Instant::now();
    let mut first_pass_ms = None;
    let (mut batches, mut longest_ms, mut longest_rows, mut longest_samples) = (0, 0.0, 0, 0);
    while let Some(batch) = next(session)? {
        batches += 1;
        let ms = batch.seconds * 1000.0;
        if ms > longest_ms {
            longest_ms = ms;
            longest_rows = batch.rows.end - batch.rows.start;
            longest_samples = batch.samples.end - batch.samples.start;
        }
        if first_pass_ms.is_none() && session.samples() > 0 {
            first_pass_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let out = session.read()?;
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
    let pixels = u64::from(out.width) * u64::from(out.height);
    Ok(SessionCase {
        name,
        batches,
        longest_ms,
        longest_rows,
        longest_samples,
        first_pass_ms: first_pass_ms.unwrap_or(seconds * 1000.0),
        msamples_per_second: (pixels * u64::from(out.samples)) as f64 / seconds / 1e6,
        sums_fnv: fnv(bytemuck::cast_slice(&out.sums)),
        equal: bits(&out.sums) == bits(&reference.sums)
            && out.fallback == reference.fallback
            && out.see_through == reference.see_through,
    })
}

/// Adds `settings.samples` samples of the view in several ways and compares each with
/// [`render_path`].
pub fn session_cases(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
) -> Result<Vec<SessionCase>, String> {
    let reference = render_path(scene, camera, settings, path)?;
    let [_, height] = camera.size;
    let (samples, seed) = (settings.samples, settings.seed);
    // A case with batches of `rows` rows and up to `per_batch` samples.
    let fixed = |name, rows: u32, per_batch: u32| {
        let mut session = PathSession::new(scene, camera, path, seed)?;
        measure(name, &mut session, &reference, |s| {
            if s.samples() >= samples {
                return Ok(None);
            }
            // A pass in progress keeps its count: `samples()` moves only at its end.
            s.add(rows, per_batch.min(samples - s.samples())).map(Some)
        })
    };
    let mut cases = vec![
        fixed("whole_1", height, 1)?,
        fixed("rows_64", 64, 1)?,
        fixed("rows_200_by_4", 200, 4)?,
    ];

    let timed = |s: &mut PathSession| s.add_timed(WINDOW_TARGET_SECONDS, samples);
    let mut session = PathSession::new(scene, camera, path, seed)?;
    cases.push(measure("timed", &mut session, &reference, timed)?);
    // Leave a pass of another seed half done, then start again.
    session.reset(camera, path, seed.wrapping_add(1))?;
    session.add_timed(WINDOW_TARGET_SECONDS, samples)?;
    if session.next_row() == 0 {
        session.add(8, 1)?;
    }
    session.reset(camera, path, seed)?;
    cases.push(measure("timed_again", &mut session, &reference, timed)?);
    Ok(cases)
}
