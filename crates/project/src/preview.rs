//! A scene held on the GPU and drawn into a texture, for a window that shows it while the view
//! changes.

use std::time::Instant;

use trace::{Levels, PathSettings, Place, Unwatched};
use world::Dimension;

use crate::queue_files::thumbnail;
use crate::{
    Error, JobState, LoadedScene, OpenWorld, Packs, Picture, SceneBox, SceneFile, SceneMode, Tints,
};

/// The least seconds of one round that measures the speed of path tracing.
const ROUND_SECONDS: f64 = 0.05;
/// The most seconds the measurement takes.
const MEASURING_SECONDS: f64 = 0.4;
/// Two rounds in a row whose speeds are this near, as a share, end the measurement.
const AGREEMENT: f64 = 0.1;

/// The box of a scene file on the GPU, with the image and the path samples of its present view.
pub struct Preview {
    scene: gpu::GpuScene,
    dimension: Dimension,
    bounds: SceneBox,
    biome: Option<String>,
    aimed: bool,
    /// Kept for the sharp plane of a blurring lens, and for the fog colours in the Nether.
    loaded: LoadedScene,
    view: View,
    /// The box's light levels on the card, made when the game's own light is first drawn.
    fancy: Option<gpu::FancyPainter>,
    /// Built by the first pick.
    pick: Option<gpu::PickPass>,
    /// Path traced pictures have their noise taken out.
    clean: bool,
    /// The blocks without files in the box, with their cells.
    missing: Vec<(String, u64)>,
}

/// The image of one size and what was last set for it.
struct View {
    image: gpu::ViewImage,
    session: gpu::PathSession,
    camera: gpu::CameraParams,
    path: PathSettings,
    seed: u64,
    /// The game's brightness setting when the scene's look is the game's own light.
    fancy: Option<f32>,
    /// The noise filter, while its buffers are needed.
    cleaner: Option<gpu::Cleaner>,
}

/// The game's brightness setting of a scene in the game's own light.
fn fancy_of(scene: &SceneFile) -> Option<f32> {
    (scene.render.mode == SceneMode::Fancy).then(|| crate::game_brightness(scene.render.exposure))
}

/// The camera, light and seed of `scene` for an image of `size`.
fn view_of(
    on_gpu: &gpu::GpuScene,
    scene: &SceneFile,
    loaded: &LoadedScene,
    [width, height]: [u32; 2],
) -> Result<(gpu::CameraParams, PathSettings, u64), Error> {
    let mut camera = loaded.camera(scene);
    (camera.width, camera.height) = (width, height);
    camera.validate().map_err(Error::Other)?;
    let mut path = loaded.path_settings(scene);
    if !path.exposure.is_finite() {
        return Err(Error::Other("the exposure must be finite".to_string()));
    }
    let camera = gpu::CameraParams::new(&camera, on_gpu.box_min());
    // The game's own light has no exposure.
    if scene.render.mode == SceneMode::Fancy {
        path.exposure = 0.0;
    }
    Ok((camera, path, scene.render.seed))
}

impl View {
    fn new(
        on_gpu: &gpu::GpuScene,
        scene: &SceneFile,
        loaded: &LoadedScene,
        size: [u32; 2],
    ) -> Result<View, Error> {
        let (camera, path, seed) = view_of(on_gpu, scene, loaded, size)?;
        Ok(View {
            image: gpu::ViewImage::new(on_gpu, size).map_err(Error::Other)?,
            session: gpu::PathSession::new(on_gpu, &camera, &path, seed).map_err(Error::Other)?,
            camera,
            path,
            seed,
            fancy: fancy_of(scene),
            cleaner: None,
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
        tints: &Tints,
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
        let missing = loaded.stats().missing_blocks.clone();
        if state.cancelled() {
            return Ok(None);
        }
        let mut on_gpu = gpu::GpuScene::new(gpu, &words).map_err(Error::Other)?;
        drop(words);
        on_gpu.set_aimed_rays(aimed);
        // The pipelines take seconds on a first run.
        if state.cancelled() {
            return Ok(None);
        }
        let vibrant = scene.render.mode == SceneMode::Vibrant;
        on_gpu.prepare_path(false, vibrant).map_err(Error::Other)?;
        let view = View::new(&on_gpu, scene, &loaded, [1, 1])?;
        Ok(Some(Preview {
            scene: on_gpu,
            dimension: scene.dimension,
            bounds: scene.bounds,
            biome: scene.biome.clone(),
            aimed,
            loaded,
            view,
            fancy: None,
            pick: None,
            clean: true,
            missing,
        }))
    }

    /// The identifiers of the blocks without files in the box, each with its cells.
    pub fn missing_blocks(&self) -> &[(String, u64)] {
        &self.missing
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
            self.view = View::new(&self.scene, scene, &self.loaded, size)?;
            return Ok(());
        }
        let (camera, path, seed) = view_of(&self.scene, scene, &self.loaded, size)?;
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
            // A session built without sunbeams cannot take them on, and the look Vibrant has a
            // shader of its own.
            if (path.sunbeams > 0.0 && view.path.sunbeams <= 0.0)
                || path.vibrant != view.path.vibrant
            {
                gpu::PathSession::new(&self.scene, &camera, &path, seed)
                    .map(|session| view.session = session)
            } else {
                view.session.reset(&camera, &path, seed)
            }
        }
        .map_err(Error::Other)?;
        (view.camera, view.path, view.seed) = (camera, path, seed);
        view.fancy = fancy_of(scene);
        Ok(())
    }

    /// Has the noise taken out of path traced pictures or left in; taken out at first.
    pub fn set_remove_noise(&mut self, on: bool) {
        self.clean = on;
        if !on {
            self.view.cleaner = None;
        }
    }

    /// Works out the box's light levels for the game's own light when the view first has that
    /// look, which takes some tenths of a second.
    fn prepare_fancy(&mut self) -> Result<(), Error> {
        if self.view.fancy.is_none() || self.fancy.is_some() {
            return Ok(());
        }
        let open_sky = self.view.path.place == Place::Overworld;
        let (scene, registry) = (self.loaded.scene(), self.loaded.registry());
        let levels = Levels::of(scene, registry, open_sky, &Unwatched)
            .ok_or_else(|| Error::Other("the light levels were cancelled".to_string()))?;
        let painter = gpu::FancyPainter::new(&self.scene, &levels).map_err(Error::Other)?;
        self.fancy = Some(painter);
        Ok(())
    }

    /// Draws the quick light of the view into the image, or the game's own light where the scene
    /// asks for it, one picture without noise; returns the seconds taken.
    pub fn draw_quick(&mut self) -> Result<f64, Error> {
        // Before the clock of the draw starts: the levels are not part of its speed.
        self.prepare_fancy()?;
        let (camera, path) = (self.view.camera, self.view.path);
        let brightness = self.view.fancy;
        let image = &mut self.view.image;
        match (&self.fancy, brightness) {
            (Some(painter), Some(brightness)) => {
                let look = gpu::FancyLook {
                    brightness,
                    numbers: Default::default(),
                };
                image.draw_fancy(&self.scene, painter, &camera, &path, &look)
            }
            _ => image.draw_quick(&self.scene, &camera, &path),
        }
        .map_err(Error::Other)
    }

    /// A picture of `scene`, which [`Preview::fits`], in quick light: an image of its own, so
    /// that the preview's picture and samples stay.
    pub fn small_picture(&self, scene: &SceneFile, size: [u32; 2]) -> Result<Picture, Error> {
        let (camera, path, _) = view_of(&self.scene, scene, &self.loaded, size)?;
        let mut image = gpu::ViewImage::new(&self.scene, size).map_err(Error::Other)?;
        image
            .draw_quick(&self.scene, &camera, &path)
            .map_err(Error::Other)?;
        let mut rays = 1;
        while rays < gpu::QUICK_RAYS {
            rays = image
                .refine_quick(&self.scene, &camera, &path, gpu::QUICK_RAYS)
                .map_err(Error::Other)?
                .rays;
        }
        Ok(Picture {
            width: size[0],
            height: size[1],
            rgba: image.read().map_err(Error::Other)?,
        })
    }

    /// The rays per pixel of this view's quick picture at rest.
    pub fn quick_rays(&self) -> u32 {
        gpu::quick_rays(&self.view.camera)
    }

    /// Takes one short step from the quick picture towards the mean of [`gpu::quick_rays`] rays
    /// per pixel; the image changes only where the answer says it is shown.
    pub fn refine(&mut self) -> Result<gpu::Refined, Error> {
        let view = &mut self.view;
        let rays = gpu::quick_rays(&view.camera);
        match (&self.fancy, view.fancy) {
            (Some(painter), Some(brightness)) => {
                let look = gpu::FancyLook {
                    brightness,
                    numbers: Default::default(),
                };
                view.image
                    .refine_fancy(&self.scene, painter, &view.camera, &view.path, &look, rays)
            }
            _ => view
                .image
                .refine_quick(&self.scene, &view.camera, &view.path, rays),
        }
        .map_err(Error::Other)
    }

    /// Adds one batch of samples that takes about `target_seconds`, never past `until` samples per
    /// pixel; `false` when every pixel already has `until`.
    pub fn add(&mut self, target_seconds: f64, until: u32) -> Result<bool, Error> {
        let batch = self.view.session.add_timed(target_seconds, until);
        Ok(batch.map_err(Error::Other)?.is_some())
    }

    /// Times path samples of the present view and throws them away; gives the samples of a pixel
    /// per second. Neither the image nor the next samples change. `None` when `stop`, asked
    /// between two short batches, says to give up.
    ///
    /// A graphics card that rested is slow for some tenths of a second, so the speed is taken
    /// from rounds of short batches until two in a row agree; if none do, from the fastest one,
    /// as whatever else uses the card only slows a round down.
    pub fn measure(&mut self, stop: impl Fn() -> bool) -> Result<Option<f64>, Error> {
        let view = &mut self.view;
        let [width, height] = view.image.size();
        // The batches are sized here, each from the one before: the session's own sizing keeps
        // the cost of the slowest batch for a whole pass, which a waking card would set.
        let (mut rows, mut samples) = (64.min(height), 1);
        let began = Instant::now();
        let (mut rate, mut last) = (None, None::<f64>);
        let mut over = false;
        while !over {
            let round = Instant::now();
            let mut traced = 0.0;
            // A round ends with a whole pass where it can, as rows differ in cost.
            loop {
                if stop() {
                    over = true;
                    rate = None;
                    break;
                }
                let batch = view.session.add(rows, samples).map_err(Error::Other)?;
                let done = f64::from(batch.rows.end - batch.rows.start) * f64::from(samples);
                traced += f64::from(width) * done;
                // The rows of one sample that fit in a batch; no more than twice the last
                // one's, as rows differ in cost.
                let fit = done * gpu::WINDOW_TARGET_SECONDS / batch.seconds.max(1e-6);
                let fit = fit.min(2.0 * done);
                rows = ((fit / f64::from(samples)) as u32).clamp(8.min(height), height);
                // Only between passes may the samples of one change.
                if view.session.next_row() == 0 {
                    samples = ((fit / f64::from(height)) as u32).max(1);
                    rows = ((fit / f64::from(samples)) as u32).clamp(8.min(height), height);
                }
                over = began.elapsed().as_secs_f64() >= MEASURING_SECONDS;
                let long_enough = round.elapsed().as_secs_f64() >= ROUND_SECONDS;
                if over || (long_enough && view.session.next_row() == 0) {
                    let now = traced / round.elapsed().as_secs_f64();
                    match last {
                        Some(last) if (now - last).abs() <= AGREEMENT * now.max(last) => {
                            rate = Some((now + last) / 2.0);
                            over = true;
                        }
                        // A round cut off at once says less than the whole one before.
                        Some(_) if !long_enough => {}
                        _ => rate = Some(rate.map_or(now, |fastest: f64| fastest.max(now))),
                    }
                    last = Some(now);
                    break;
                }
            }
        }
        view.session
            .reset(&view.camera, &view.path, view.seed)
            .map_err(Error::Other)?;
        Ok(rate)
    }

    /// Draws the samples so far into the image; returns the seconds taken. Pixels without a sample
    /// keep what they showed. With the noise filter, the picture shown is the filtered one.
    pub fn draw_path(&mut self) -> Result<f64, Error> {
        let view = &mut self.view;
        if !self.clean {
            return view.image.draw_path(&view.session).map_err(Error::Other);
        }
        let started = Instant::now();
        let cleaner = match &mut view.cleaner {
            Some(cleaner) => cleaner,
            empty => empty
                .insert(gpu::Cleaner::new(&self.scene, view.image.size()).map_err(Error::Other)?),
        };
        cleaner
            .run(&self.scene, &view.session)
            .map_err(Error::Other)?;
        view.image
            .draw_cleaned(&view.session, cleaner)
            .map_err(Error::Other)?;
        Ok(started.elapsed().as_secs_f64())
    }

    /// Frees the noise filter's buffers, for a view that is not path traced.
    pub fn release_cleaner(&mut self) {
        self.view.cleaner = None;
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

    /// Needs `LUMLITH_PACKS` and a graphics card.
    #[test]
    fn measuring_the_speed_leaves_the_next_samples_as_they_were() {
        let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
            eprintln!("LUMLITH_PACKS is not set; skipping");
            return;
        };
        let gpu = match gpu::Gpu::open(None) {
            Ok(gpu) => gpu,
            Err(e) if e.contains("no graphics card") => {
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
        assert!(measured.measure(|| true).unwrap().is_none());
        let rate = measured.measure(|| false).unwrap().unwrap();
        assert!(rate > 0.0);
        assert_eq!(measured.samples(), 0);
        assert!(measured.image().read().unwrap() == quick);
        assert!(sampled(&mut measured) == fresh);
    }

    /// Prints how far the town's quick picture of 1, 4 and 16 rays per pixel is from one of 256
    /// (needs `LUMLITH_PACKS`, `LUMLITH_DATA` and a graphics card):
    /// `cargo test --release -p project --lib smooth -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn print_the_smoothness_of_the_preview() {
        let (Some(packs), Some(data)) = (
            std::env::var_os("LUMLITH_PACKS"),
            std::env::var_os("LUMLITH_DATA"),
        ) else {
            eprintln!("LUMLITH_PACKS or LUMLITH_DATA is not set; skipping");
            return;
        };
        let gpu = gpu::Gpu::open(None).unwrap();
        let folders = Folders {
            packs_dir: Some(PathBuf::from(packs)),
            ..Folders::default()
        };
        let packs = folders.open_packs().unwrap();
        let tints = packs.load_tints().unwrap();
        let town = PathBuf::from(data).join("big-town");
        let opened = folders.open_world(town.to_str().unwrap()).unwrap();
        let bounds = SceneBox {
            min: [-117, 25, -58],
            max: [84, 90, 143],
        };
        let mut scene = SceneFile::for_box(String::new(), Dimension::Overworld, bounds);
        scene.camera.eye = [189.4, 261.4, 248.4];
        scene.camera.yaw = 135.0;
        scene.camera.pitch = 35.0;
        let state = JobState::default();
        let loaded = Preview::load(&opened, &packs, &tints, &scene, &gpu, &state);
        let mut preview = loaded.unwrap().unwrap();
        preview.set_view(&scene, [1280, 720]).unwrap();
        let mut picture = |rays| {
            preview.draw_quick().unwrap();
            let view = &mut preview.view;
            // One ray is the quick draw itself.
            let mut done = 1;
            while done < rays {
                done = view
                    .image
                    .refine_quick(&preview.scene, &view.camera, &view.path, rays)
                    .unwrap()
                    .rays;
            }
            view.image.read().unwrap()
        };
        let reference = picture(256);
        for rays in [1, 4, 16] {
            let got = picture(rays);
            let off: u64 = got
                .as_chunks::<4>()
                .0
                .iter()
                .zip(reference.as_chunks::<4>().0)
                .flat_map(|(a, b)| (0..3).map(move |c| u64::from(a[c].abs_diff(b[c]))))
                .sum();
            let mean = off as f64 / (1280.0 * 720.0 * 3.0);
            println!("preview {rays} rays: mean difference to 256 rays {mean:.3}");
        }
    }

    #[test]
    fn a_preview_can_move_to_another_thread() {
        fn send<T: Send + 'static>() {}
        send::<Preview>();
    }
}
