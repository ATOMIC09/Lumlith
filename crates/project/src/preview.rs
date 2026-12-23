//! A scene held on the GPU and drawn into a texture, for a window that shows it while the view
//! changes.

use bedrock::tints::BiomeTints;
use trace::PathSettings;
use world::Dimension;

use crate::queue_files::thumbnail;
use crate::{Error, JobState, LoadedScene, OpenWorld, Packs, Picture, SceneBox, SceneFile};

/// The pixels of the first batch that measures the speed: a whole image of an ordinary window,
/// and short enough for the driver where the image is larger.
const MEASURED_PIXELS: u32 = 1 << 20;

/// The box of a scene file on the GPU, with the image and the path samples of its present view.
pub struct Preview {
    scene: gpu::GpuScene,
    dimension: Dimension,
    bounds: SceneBox,
    biome: Option<String>,
    aimed: bool,
    view: View,
    /// Built by the first pick.
    pick: Option<gpu::PickPass>,
}

/// The image of one size and what was last set for it.
struct View {
    image: gpu::ViewImage,
    session: gpu::PathSession,
    camera: gpu::CameraParams,
    path: PathSettings,
    seed: u64,
}

/// The camera, light and seed of `scene` for an image of `size`.
fn view_of(
    on_gpu: &gpu::GpuScene,
    scene: &SceneFile,
    [width, height]: [u32; 2],
) -> Result<(gpu::CameraParams, PathSettings, u64), Error> {
    let mut camera = scene.camera();
    (camera.width, camera.height) = (width, height);
    camera.validate().map_err(Error::Other)?;
    let path = scene.path_settings();
    if !path.exposure.is_finite() {
        return Err(Error::Other("the exposure must be finite".to_string()));
    }
    let camera = gpu::CameraParams::new(&camera, on_gpu.box_min());
    Ok((camera, path, scene.render.seed))
}

impl View {
    fn new(on_gpu: &gpu::GpuScene, scene: &SceneFile, size: [u32; 2]) -> Result<View, Error> {
        let (camera, path, seed) = view_of(on_gpu, scene, size)?;
        Ok(View {
            image: gpu::ViewImage::new(on_gpu, size).map_err(Error::Other)?,
            session: gpu::PathSession::new(on_gpu, &camera, &path, seed).map_err(Error::Other)?,
            camera,
            path,
            seed,
        })
    }
}

impl Preview {
    /// Loads the box of `scene` from `opened` onto the device; `None` when `state` was cancelled.
    ///
    /// `scene.world` is not read. The image is 1 x 1 until [`Preview::set_view`] is called.
    pub fn load(
        opened: &OpenWorld,
        packs: &Packs,
        tints: &BiomeTints,
        scene: &SceneFile,
        gpu: &gpu::Gpu,
        state: &JobState,
    ) -> Result<Option<Preview>, Error> {
        use trace::Watch;
        let bbox = scene.render_box()?;
        let biome = scene.biome.as_deref().unwrap_or("plains");
        let colours = tints
            .colours(biome)
            .map_err(|e| Error::Other(format!("the scene's biome: {e}")))?;
        let aimed = scene.render.aimed_rays;
        // Without a biome each column takes its tint from the world's own biomes.
        let world_tints = scene.biome.is_none();
        let Some(loaded) =
            LoadedScene::load(opened, packs, tints, colours, world_tints, bbox, state)?
        else {
            return Ok(None);
        };
        let mut tracer = loaded.tracer();
        tracer.set_aimed_rays(aimed);
        let words = tracer.pack().map_err(Error::Other)?;
        drop(tracer);
        drop(loaded);
        if state.cancelled() {
            return Ok(None);
        }
        let mut on_gpu = gpu::GpuScene::new(gpu, &words).map_err(Error::Other)?;
        drop(words);
        on_gpu.set_aimed_rays(aimed);
        on_gpu.prepare_path().map_err(Error::Other)?;
        let view = View::new(&on_gpu, scene, [1, 1])?;
        Ok(Some(Preview {
            scene: on_gpu,
            dimension: scene.dimension,
            bounds: scene.bounds,
            biome: scene.biome.clone(),
            aimed,
            view,
            pick: None,
        }))
    }

    /// True when `scene` has the loaded dimension, box, biome and aimed rays, so that only its
    /// view can differ.
    pub fn fits(&self, scene: &SceneFile) -> bool {
        scene.dimension == self.dimension
            && scene.bounds == self.bounds
            && scene.biome == self.biome
            && scene.render.aimed_rays == self.aimed
    }

    /// Takes the camera, light, depth, exposure, tone and seed of `scene`, for an image of `size`.
    ///
    /// The samples start again only when the camera, the size, the sun, the depth or the seed
    /// changed; a new size also gives a new black image.
    pub fn set_view(&mut self, scene: &SceneFile, size: [u32; 2]) -> Result<(), Error> {
        if !self.fits(scene) {
            return Err(Error::Other(
                "the scene has another box, biome or aimed rays than the preview".to_string(),
            ));
        }
        if size != self.view.image.size() {
            self.view = View::new(&self.scene, scene, size)?;
            return Ok(());
        }
        let (camera, path, seed) = view_of(&self.scene, scene, size)?;
        let view = &mut self.view;
        // The sums do not depend on the exposure and the tone curve.
        let same_light = view.path
            == PathSettings {
                exposure: view.path.exposure,
                tone: view.path.tone,
                ..path
            };
        if camera == view.camera && same_light && seed == view.seed {
            view.session.set_display(path.exposure, path.tone)
        } else {
            view.session.reset(&camera, &path, seed)
        }
        .map_err(Error::Other)?;
        (view.camera, view.path, view.seed) = (camera, path, seed);
        Ok(())
    }

    /// Draws the quick light of the view into the image, one picture without noise; returns the
    /// seconds taken.
    pub fn draw_quick(&mut self) -> Result<f64, Error> {
        let view = &mut self.view;
        view.image
            .draw_quick(&self.scene, &view.camera, &view.path)
            .map_err(Error::Other)
    }

    /// Adds one batch of samples that takes about `target_seconds`, never past `until` samples per
    /// pixel; `false` when every pixel already has `until`.
    pub fn add(&mut self, target_seconds: f64, until: u32) -> Result<bool, Error> {
        let batch = self.view.session.add_timed(target_seconds, until);
        Ok(batch.map_err(Error::Other)?.is_some())
    }

    /// Times about `seconds` of path samples of the present view and throws them away; gives
    /// the samples of a pixel per second, `None` when no batch ran. Neither the image nor the
    /// next samples change.
    pub fn measure(&mut self, seconds: f64) -> Result<Option<f64>, Error> {
        let view = &mut self.view;
        let [width, height] = view.image.size();
        // Few large batches: each submission costs a few milliseconds whatever it holds, which
        // the small batches that [`Preview::add`] starts with would mostly measure.
        let mut rows = (MEASURED_PIXELS / width.max(1)).clamp(1, height);
        let mut samples = 1;
        let (mut spent, mut last) = (0.0, 0.0);
        // The first batch also wakes a resting card: it counts only when no other one ran.
        let (mut first, mut counted, mut done) = (None, 0.0, 0.0);
        // Another batch only when one twice as long as the last still fits.
        while spent + 2.0 * last < seconds {
            let batch = view.session.add(rows, samples).map_err(Error::Other)?;
            last = batch.seconds;
            spent += last;
            let traced = f64::from(width)
                * f64::from(batch.rows.end - batch.rows.start)
                * f64::from(batch.samples.end - batch.samples.start);
            if first.is_none() {
                first = Some(traced / last);
            } else {
                counted += last;
                done += traced;
            }
            if 4.0 * last < seconds {
                if rows < height {
                    rows = rows.saturating_mul(2).min(height);
                } else if view.session.next_row() == 0 {
                    // Only between passes may the samples of one change.
                    samples *= 2;
                }
            }
        }
        view.session
            .reset(&view.camera, &view.path, view.seed)
            .map_err(Error::Other)?;
        Ok(if counted > 0.0 {
            Some(done / counted)
        } else {
            first
        })
    }

    /// Draws the samples so far into the image; returns the seconds taken. Pixels without a sample
    /// keep what they showed.
    pub fn draw_path(&mut self) -> Result<f64, Error> {
        self.view
            .image
            .draw_path(&self.view.session)
            .map_err(Error::Other)
    }

    /// The block seen at `pixel` of the present view and its distance; `None` for the sky.
    pub fn pick(&mut self, pixel: [u32; 2]) -> Result<Option<gpu::Picked>, Error> {
        let pass = match &mut self.pick {
            Some(pass) => pass,
            empty => empty.insert(gpu::PickPass::new(&self.scene).map_err(Error::Other)?),
        };
        pass.pick(&self.scene, &self.view.camera, pixel)
            .map_err(Error::Other)
    }

    /// The samples every pixel has.
    pub fn samples(&self) -> u32 {
        self.view.session.samples()
    }

    /// The image as it is now, read back and scaled down to the size of a queue's pictures.
    pub fn picture(&self) -> Result<Picture, Error> {
        let [width, height] = self.view.image.size();
        let rgba = self.view.image.read().map_err(Error::Other)?;
        let rgb: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, _]| [r, g, b])
            .collect();
        Ok(thumbnail(width, height, &rgb))
    }

    /// The image the draws go into.
    pub fn image(&self) -> &gpu::ViewImage {
        &self.view.image
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use world::Dimension;

    use super::Preview;
    use crate::{Folders, JobState, SceneBox, SceneFile};

    /// Needs `CHUNKRAY_PACKS` and a graphics card.
    #[test]
    fn measuring_the_speed_leaves_the_next_samples_as_they_were() {
        let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            return;
        };
        let gpu = match gpu::Gpu::open(None) {
            Ok(gpu) => gpu,
            Err(e) if e.contains("no GPU adapter") => {
                eprintln!("no GPU adapter; skipping");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let folders = Folders {
            packs_dir: Some(PathBuf::from(dir)),
            ..Folders::default()
        };
        let packs = folders.open_packs().unwrap();
        let tints = packs.load_tints().unwrap();
        let opened = folders.open_world("synthetic:demo").unwrap();
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [64, 128, 64],
        };
        let mut scene = SceneFile::for_box(String::new(), Dimension::Overworld, bounds);
        scene.camera.eye = [-20.0, 140.0, -20.0];
        scene.camera.yaw = 315.0;
        scene.camera.pitch = 40.0;
        let state = JobState::default();
        let load = || {
            let loaded = Preview::load(&opened, &packs, &tints, &scene, &gpu, &state);
            let mut preview = loaded.unwrap().unwrap();
            preview.set_view(&scene, [64, 64]).unwrap();
            preview
        };
        let sampled = |preview: &mut Preview| {
            while preview.add(0.01, 8).unwrap() {}
            preview.draw_path().unwrap();
            preview.image().read().unwrap()
        };
        let fresh = sampled(&mut load());

        let mut measured = load();
        measured.draw_quick().unwrap();
        let quick = measured.image().read().unwrap();
        let rate = measured.measure(0.05).unwrap().unwrap();
        assert!(rate > 0.0);
        assert_eq!(measured.samples(), 0);
        assert!(measured.image().read().unwrap() == quick);
        assert!(sampled(&mut measured) == fresh);
    }

    #[test]
    fn a_preview_can_move_to_another_thread() {
        fn send<T: Send + 'static>() {}
        send::<Preview>();
    }
}
