//! What belongs to a render box besides its area.

use project::{Axis, Lens, SceneBox, SceneCamera, SceneFile, Sun};
use world::Dimension;

/// The settings of the box of one dimension.
#[derive(Clone, Copy, Debug, Default)]
pub struct BoxSettings {
    /// The camera once the user has moved it.
    pub camera: Option<SceneCamera>,
    /// The time of day in game ticks, once the user has set it.
    pub time: Option<f64>,
    /// The image's width and height, once the user has set them.
    pub size: Option<[u32; 2]>,
    /// The samples per pixel, once the user has set them.
    pub samples: Option<u32>,
    /// The brightness in stops; 0 unless the user has moved it.
    pub exposure: f32,
    /// The vertical field of view in degrees, once the user has set it.
    pub fov: Option<f64>,
    /// The user has turned "Remove noise" off.
    pub keep_noise: bool,
    /// The distance of the full fog in blocks; 0 for no fog.
    pub fog: f32,
    /// The user has turned "Clouds" off.
    pub no_clouds: bool,
}

impl BoxSettings {
    /// The settings under which [`BoxSettings::scene`] gives `scene` again, for a scene that
    /// has nothing the window has no control for.
    pub fn of_scene(scene: &SceneFile) -> BoxSettings {
        // The slider's angle is vertical; another stays with the camera until it is moved.
        let fov = match scene.camera.lens {
            Lens::Perspective {
                fov,
                axis: Axis::Vertical,
            } => Some(fov),
            _ => None,
        };
        let time = match scene.render.sun {
            Sun::Time(ticks) => Some(ticks),
            Sun::Angles { .. } => None,
        };
        BoxSettings {
            camera: Some(scene.camera),
            time,
            size: Some([scene.image.width, scene.image.height]),
            samples: Some(scene.render.samples),
            exposure: scene.render.exposure,
            fov,
            keep_noise: !scene.render.clean,
            fog: scene.render.fog,
            no_clouds: !scene.render.clouds,
        }
    }

    /// Takes from `usual` what is remembered from one box to the next, as a new box does.
    pub fn start_from(&mut self, usual: &BoxSettings) {
        self.size = usual.size;
        self.samples = usual.samples;
        self.keep_noise = usual.keep_noise;
        self.no_clouds = usual.no_clouds;
    }

    /// The size and samples the fields show.
    pub fn shown_output(&self) -> ([u32; 2], u32) {
        // Those of a new scene, whatever its box.
        let bounds = SceneBox {
            min: [0; 3],
            max: [1; 3],
        };
        let new = SceneFile::for_box(String::new(), Dimension::Overworld, bounds);
        let size = self.size.unwrap_or([new.image.width, new.image.height]);
        (size, self.samples.unwrap_or(new.render.samples))
    }

    /// Sets the field of view; `camera`, the one on screen, keeps its eye and direction.
    pub fn set_fov(&mut self, fov: f64, camera: SceneCamera) {
        self.fov = Some(fov);
        self.camera = Some(camera);
    }

    /// The scene of the box `bounds` with these settings, of the world named `world`.
    pub fn scene(&self, world: &str, dimension: Dimension, bounds: SceneBox) -> SceneFile {
        let mut scene = SceneFile::for_box(world.to_string(), dimension, bounds);
        if let Some(ticks) = self.time {
            scene.render.sun = Sun::Time(ticks);
        }
        if let Some([width, height]) = self.size {
            (scene.image.width, scene.image.height) = (width, height);
        }
        let lens = self.fov.map(|fov| Lens::Perspective {
            fov,
            axis: Axis::Vertical,
        });
        if let Some(lens) = lens {
            scene.camera.lens = lens;
        }
        // A camera that was never moved sees the whole box at the new shape and angle.
        if self.size.is_some() || lens.is_some() {
            scene.frame_box();
        }
        if let Some(camera) = self.camera {
            scene.camera = camera;
            scene.camera.lens = lens.unwrap_or(camera.lens);
        }
        if let Some(samples) = self.samples {
            scene.render.samples = samples;
        }
        scene.render.exposure = self.exposure;
        scene.render.clean = !self.keep_noise;
        scene.render.fog = self.fog;
        scene.render.clouds = !self.no_clouds;
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_taken_over_is_the_same_scene() {
        let bounds = SceneBox {
            min: [-16, -8, 0],
            max: [48, 90, 32],
        };
        let mut saved = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        saved.camera.eye = [1.5, 70.25, -3.0];
        (saved.camera.yaw, saved.camera.pitch) = (12.5, -4.0);
        (saved.image.width, saved.image.height) = (333, 222);
        saved.render.sun = Sun::Time(123.0);
        (saved.render.samples, saved.render.exposure) = (3000, 4.5);
        (saved.render.fog, saved.render.clean, saved.render.clouds) = (777.0, false, false);
        for axis in [Axis::Vertical, Axis::Horizontal] {
            saved.camera.lens = Lens::Perspective { fov: 120.0, axis };
            let settings = BoxSettings::of_scene(&saved);
            assert_eq!(settings.scene("w", Dimension::Overworld, bounds), saved);
        }
    }

    #[test]
    fn the_brightness_goes_into_the_scene_and_its_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let scene = |s: &BoxSettings| s.scene("w", Dimension::Overworld, bounds);
        assert_eq!(scene(&settings).render.exposure, 0.0);
        settings.exposure = 1.5;
        let saved = scene(&settings).to_text().unwrap();
        assert_eq!(SceneFile::from_text(&saved).unwrap().render.exposure, 1.5);
    }

    #[test]
    fn the_fog_goes_into_the_scene_and_its_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let scene = |s: &BoxSettings| s.scene("w", Dimension::Overworld, bounds);
        assert_eq!(scene(&settings).render.fog, 0.0);
        settings.fog = 500.0;
        let saved = scene(&settings).to_text().unwrap();
        assert_eq!(SceneFile::from_text(&saved).unwrap().render.fog, 500.0);
    }

    #[test]
    fn clouds_go_into_the_scene_and_its_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let scene = |s: &BoxSettings| s.scene("w", Dimension::Overworld, bounds);
        assert!(scene(&settings).render.clouds);
        settings.no_clouds = true;
        let saved = scene(&settings).to_text().unwrap();
        assert!(!SceneFile::from_text(&saved).unwrap().render.clouds);
    }

    #[test]
    fn remove_noise_goes_into_the_scene_and_its_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let scene = |s: &BoxSettings| s.scene("w", Dimension::Overworld, bounds);
        assert!(scene(&settings).render.clean);
        settings.keep_noise = true;
        let saved = scene(&settings).to_text().unwrap();
        assert!(!SceneFile::from_text(&saved).unwrap().render.clean);
    }

    #[test]
    fn the_field_of_view_keeps_the_eye_and_goes_into_the_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [64, 32, 64],
        };
        let mut settings = BoxSettings::default();
        let scene = |s: &BoxSettings| s.scene("w", Dimension::Overworld, bounds);
        let first = scene(&settings).camera;
        settings.set_fov(110.0, first);
        let wide = scene(&settings);
        assert_eq!(wide.camera.eye, first.eye);
        assert_eq!(
            (wide.camera.yaw, wide.camera.pitch),
            (first.yaw, first.pitch)
        );
        assert_eq!(wide.camera().fov, 110.0);
        // The file, and so a queued render, has the same lens.
        let read = SceneFile::from_text(&wide.to_text().unwrap()).unwrap();
        assert_eq!(read.camera.lens, wide.camera.lens);
        // The whole box again: the angle stays and the eye comes nearer.
        settings.camera = None;
        let whole = scene(&settings);
        assert_eq!(whole.camera().fov, 110.0);
        assert_ne!(whole.camera.eye, first.eye);
        // A camera with a lens of its own keeps it while the slider was not moved.
        settings.fov = None;
        let mut own = first;
        own.lens = Lens::Perspective {
            fov: 104.0,
            axis: Axis::Horizontal,
        };
        settings.camera = Some(own);
        assert_eq!(scene(&settings).camera.lens, own.lens);
    }
}
