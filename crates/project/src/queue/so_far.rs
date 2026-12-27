//! The picture of a watched render, made between its passes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use trace::PathSettings;

use super::{QueueHost, Shared};
use crate::queue_files::{THUMB, thumbnail};
use crate::{JobState, Mode, Picture, RenderJob};

/// The shortest time from one picture to the next.
const EVERY: Duration = Duration::from_secs(1);

/// The share of the render's time the pictures may take.
const SHARE: f64 = 0.03;

/// What the window wants to see of the running render.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Watching {
    /// Nothing.
    #[default]
    None,
    /// The row's small picture.
    Small,
    /// Also a picture that fits this width and height, at most the image's own size.
    Large([u32; 2]),
}

/// The pictures of one render.
pub(super) struct Glimpses<'a> {
    shared: &'a Shared,
    host: &'a dyn QueueHost,
    state: &'a JobState,
    size: [u32; 2],
    /// `None` for albedo and preview, which have no passes.
    path: Option<PathSettings>,
    /// The kind of the last picture, when it was made and how long to wait after it.
    last: Option<(bool, Instant, Duration)>,
}

impl<'a> Glimpses<'a> {
    pub(super) fn new(
        shared: &'a Shared,
        host: &'a dyn QueueHost,
        state: &'a JobState,
        job: &RenderJob,
    ) -> Glimpses<'a> {
        Glimpses {
            shared,
            host,
            state,
            size: [job.camera.width, job.camera.height],
            path: match job.mode {
                Mode::Albedo | Mode::Preview(_) | Mode::Fancy(..) => None,
                Mode::Path(path) => Some(path),
            },
            last: None,
        }
    }

    /// Makes a picture if one is wanted and due; `true` when the render is to end here.
    pub(super) fn pass_end(&mut self, mut so_far: gpu::SoFar<'_>) -> bool {
        if self.state.finish_asked() {
            return true;
        }
        let want = self.shared.lock().watching;
        let large = match want {
            Watching::None => {
                self.last = None;
                return false;
            }
            Watching::Small => None,
            Watching::Large(most) => Some(most),
        };
        // A change between small and large does not wait.
        if let Some((was_large, at, wait)) = self.last
            && was_large == large.is_some()
            && at.elapsed() < wait
        {
            return false;
        }
        let Some(path) = self.path else {
            return false;
        };
        let started = Instant::now();
        // A picture that fails is left out; what is wrong with the device shows in the render.
        let kept = self.show(&mut so_far, &path, large).unwrap_or(0.0);
        let cost = (started.elapsed().as_secs_f64() - kept).max(0.0);
        let wait = Duration::from_secs_f64(cost / SHARE).max(EVERY);
        self.last = Some((large.is_some(), Instant::now(), wait));
        false
    }

    /// Gives the row, and the large picture if wanted, what the render has now; returns the
    /// seconds of work that the end of the render would have done anyway.
    fn show(
        &self,
        so_far: &mut gpu::SoFar<'_>,
        path: &PathSettings,
        large: Option<[u32; 2]>,
    ) -> Result<f64, String> {
        let samples = so_far.samples();
        let (sums, kept) = so_far.read()?;
        let size = fit(self.size, large.unwrap_or(THUMB));
        let rgb = picture_of(&sums, self.size, size, samples, path)?;
        let small = Arc::new(thumbnail(size[0], size[1], &rgb));
        let large = large.map(|_| {
            let rgba = rgb.as_chunks::<3>().0.iter();
            let picture = Picture {
                width: size[0],
                height: size[1],
                rgba: rgba.flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
            };
            (samples, Arc::new(picture))
        });
        let mut lists = self.shared.lock();
        let watching = lists.watching;
        if let Some(running) = &mut lists.running {
            running.row.picture = Some(small);
            // The window may have closed the large view meanwhile.
            running.large = large.filter(|_| matches!(watching, Watching::Large(_)));
        }
        drop(lists);
        self.host.changed();
        Ok(kept)
    }
}

/// `size` scaled down to fit `most`, its shape kept; a smaller one stays as it is.
fn fit(size: [u32; 2], most: [u32; 2]) -> [u32; 2] {
    let scale = (f64::from(most[0]) / f64::from(size[0]))
        .min(f64::from(most[1]) / f64::from(size[1]))
        .min(1.0);
    size.map(|side| ((f64::from(side) * scale).round() as u32).clamp(1, side))
}

/// The 8-bit RGB picture of `size` of the sums of an image of `from` pixels: the light is averaged
/// first, then finished as the file is.
fn picture_of(
    sums: &[f32],
    from: [u32; 2],
    size: [u32; 2],
    samples: u32,
    path: &PathSettings,
) -> Result<Vec<u8>, String> {
    let [width, _] = from.map(|n| n as usize);
    if sums.len() != width * from[1] as usize * 3 {
        return Err("the sum buffer does not match the size".to_string());
    }
    // The source pixels from the start of pixel `at` to the start of the next one.
    let span = |at: u32, out: u32, side: u32| {
        let edge = |i: u32| (u64::from(i) * u64::from(side) / u64::from(out)) as usize;
        edge(at)..edge(at + 1)
    };
    let rows: Result<Vec<Vec<u8>>, String> = (0..size[1])
        .into_par_iter()
        .map(|y| {
            let mut row = Vec::with_capacity(size[0] as usize * 3);
            for x in 0..size[0] {
                let mut sum = [0.0f32; 3];
                let mut count = 0.0;
                for line in span(y, size[1], from[1]) {
                    for column in span(x, size[0], from[0]) {
                        let i = (line * width + column) * 3;
                        for (s, v) in sum.iter_mut().zip(&sums[i..i + 3]) {
                            *s += v;
                        }
                        count += 1.0;
                    }
                }
                row.extend(sum.map(|s| s / count));
            }
            trace::finish_path(size[0], 1, &row, samples, path).map(|out| out.image.rgb)
        })
        .collect();
    Ok(rows?.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_and_keeps_its_shape() {
        assert_eq!(fit([1920, 1080], THUMB), [224, 126]);
        assert_eq!(fit([1920, 1080], [1280, 1280]), [1280, 720]);
        assert_eq!(fit([320, 180], [1280, 720]), [320, 180]);
        assert_eq!(fit([4000, 10], [100, 100]), [100, 1]);
    }

    #[test]
    fn a_picture_of_the_whole_size_is_the_finished_one() {
        let path = PathSettings::default();
        let sums: Vec<f32> = (0..6 * 4 * 3).map(|i| i as f32 * 0.05).collect();
        let finished = trace::finish_path(6, 4, &sums, 3, &path).unwrap();
        let whole = picture_of(&sums, [6, 4], [6, 4], 3, &path).unwrap();
        assert_eq!(whole, finished.image.rgb);
        let half = picture_of(&sums, [6, 4], [3, 2], 3, &path).unwrap();
        assert_eq!(half.len(), 3 * 2 * 3);
    }
}
