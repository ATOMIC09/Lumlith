//! What belongs to a render box besides its area.

use project::{Axis, CLOUD_BASE, Lens, SceneBox, SceneCamera, SceneFile, Sun, usual_fog};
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
    /// The distance of the full fog in blocks, 0 for no fog; `None` while it is the usual one
    /// of the dimension, so that a box in another dimension takes that one's.
    pub fog: Option<f32>,
    /// The user has turned "Clouds" off below them, or in the End "Purple glow".
    pub no_clouds: bool,
    /// The user has turned "Clouds" on with the camera above them.
    pub clouds_above: bool,
}

/// Whether a camera of a box in `dim` is where "Clouds" has its value for above them.
fn over_clouds(dim: Dimension, camera: &SceneCamera) -> bool {
    dim == Dimension::Overworld && camera.eye[1] > CLOUD_BASE
}

/// `scene` as it is drawn and written to its file. The window holds the two values of "Clouds"
/// apart, but a scene has clouds above them only with those below on too.
pub fn as_drawn(mut scene: SceneFile) -> SceneFile {
    scene.render.clouds |= scene.render.clouds_above && over_clouds(scene.dimension, &scene.camera);
    scene
}

/// Whether the time of day changes anything in `dim`: only the overworld has a sun.
pub fn has_time(dim: Dimension) -> bool {
    dim == Dimension::Overworld
}

/// `blocks` of fog as [`BoxSettings::fog`] holds it in `dim`.
fn own_fog(blocks: f32, dim: Dimension) -> Option<f32> {
    Some(blocks).filter(|&blocks| blocks != usual_fog(dim))
}

impl BoxSettings {
    /// The settings under which [`BoxSettings::scene`] gives `scene` again, for a scene that
    /// has nothing the window has no control for.
    pub fn of_scene(scene: &SceneFile) -> BoxSettings {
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
            fog: own_fog(scene.render.fog, scene.dimension),
            no_clouds: !scene.render.clouds,
            // Without `clouds` a file draws none from above either.
            clouds_above: scene.render.clouds && scene.render.clouds_above,
        }
    }

    /// What a new box in `to` takes from the scene before it, in `from`: all but where the
    /// camera was.
    pub fn for_new_box(self, from: Dimension, to: Dimension) -> BoxSettings {
        // In the End the switch for the clouds is another one, the purple glow, so it does not
        // go there or back: it starts on.
        let other_switch = (from == Dimension::End) != (to == Dimension::End);
        BoxSettings {
            camera: None,
            no_clouds: self.no_clouds && !other_switch,
            ..self
        }
    }

    /// Sets the distance of the full fog for a box in `dim`.
    pub fn set_fog(&mut self, blocks: f32, dim: Dimension) {
        self.fog = own_fog(blocks, dim);
    }

    /// Whether the switch for the sky is off, for a box in `dim` seen from `camera`.
    pub fn sky_off(&self, dim: Dimension, camera: &SceneCamera) -> bool {
        if over_clouds(dim, camera) {
            !self.clouds_above
        } else {
            self.no_clouds
        }
    }

    /// Turns that switch off or on; the value for the other side of the clouds stays.
    pub fn set_sky_off(&mut self, dim: Dimension, camera: &SceneCamera, off: bool) {
        if over_clouds(dim, camera) {
            self.clouds_above = !off;
        } else {
            self.no_clouds = off;
        }
    }

    /// Sets the field of view; `camera`, the one on screen, keeps its eye and direction.
    pub fn set_fov(&mut self, fov: f64, camera: SceneCamera) {
        self.fov = Some(fov);
        self.camera = Some(camera);
    }

    /// The scene of the box `bounds` with these settings, of the world named `world`. It holds
    /// the two values of "Clouds" as they are; see [`as_drawn`].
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
        scene.render.fog = self.fog.unwrap_or(usual_fog(dimension));
        scene.render.clouds = !self.no_clouds;
        scene.render.clouds_above = self.clouds_above && dimension == Dimension::Overworld;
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
        (saved.render.fog, saved.render.clouds) = (777.0, false);
        for axis in [Axis::Vertical, Axis::Horizontal] {
            saved.camera.lens = Lens::Perspective { fov: 120.0, axis };
            let settings = BoxSettings::of_scene(&saved);
            assert_eq!(settings.scene("w", Dimension::Overworld, bounds), saved);
        }
    }

    #[test]
    fn a_new_box_keeps_the_settings_and_not_the_camera() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut old = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        old.camera.eye = [500.0, 100.0, 500.0];
        (old.image.width, old.image.height) = (333, 222);
        old.render.sun = Sun::Time(123.0);
        (old.render.samples, old.render.exposure) = (64, 1.5);
        (old.render.fog, old.render.clouds) = (300.0, false);
        old.camera.lens = Lens::Perspective {
            fov: 90.0,
            axis: Axis::Vertical,
        };
        let dim = Dimension::Overworld;
        let next = BoxSettings::of_scene(&old).for_new_box(dim, dim);
        let new = next.scene("w", Dimension::Overworld, bounds);
        assert_eq!((new.image, new.render), (old.image, old.render));
        assert_eq!(new.camera.lens, old.camera.lens);
        assert_ne!(new.camera.eye, old.camera.eye, "the new box is in sight");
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
        settings.fog = Some(500.0);
        let saved = scene(&settings).to_text().unwrap();
        assert_eq!(SceneFile::from_text(&saved).unwrap().render.fog, 500.0);
    }

    #[test]
    fn only_the_overworld_has_a_time_and_the_others_keep_it() {
        use Dimension::{End, Nether, Overworld};
        assert!(has_time(Overworld));
        assert!(!has_time(Nether) && !has_time(End));
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let settings = BoxSettings {
            time: Some(123.0),
            ..BoxSettings::default()
        };
        for dim in [Nether, End] {
            let kept = settings.for_new_box(Overworld, dim);
            assert_eq!(kept.scene("w", dim, bounds).render.sun, Sun::Time(123.0));
            let back = kept.for_new_box(dim, Overworld);
            assert_eq!(back.time, Some(123.0));
        }
    }

    #[test]
    fn untouched_fog_is_that_of_the_dimension() {
        use Dimension::{End, Nether, Overworld};
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let fog = |s: BoxSettings, dim| s.scene("w", dim, bounds).render.fog;
        let new = BoxSettings::default();
        assert_eq!(fog(new, Nether), 96.0);
        assert_eq!((fog(new, Overworld), fog(new, End)), (0.0, 0.0));
        assert_eq!(fog(new.for_new_box(Overworld, Nether), Nether), 96.0);
        assert_eq!(fog(new.for_new_box(Nether, End), End), 0.0);
        // A fog of the user's own goes along.
        let mut own = new;
        own.set_fog(500.0, Overworld);
        assert_eq!(fog(own.for_new_box(Overworld, Nether), Nether), 500.0);
        // So does "Off" where that is not the usual one.
        let mut off = new;
        off.set_fog(0.0, Nether);
        assert_eq!(fog(off, Nether), 0.0);
        assert_eq!(fog(off.for_new_box(Nether, Overworld), Overworld), 0.0);
        // Set back to the usual one, it is as untouched.
        off.set_fog(96.0, Nether);
        assert_eq!(fog(off.for_new_box(Nether, Overworld), Overworld), 0.0);
        // The same for a scene from a file.
        for (dim, other, there) in [(Nether, Overworld, 0.0), (Overworld, Nether, 96.0)] {
            let usual = SceneFile::for_box("w".to_string(), dim, bounds);
            let taken = BoxSettings::of_scene(&usual).for_new_box(dim, other);
            assert_eq!(fog(taken, other), there);
        }
    }

    #[test]
    fn the_glow_of_the_end_starts_on() {
        use Dimension::{End, Nether, Overworld};
        let off = BoxSettings {
            no_clouds: true,
            ..BoxSettings::default()
        };
        assert!(!off.for_new_box(Overworld, End).no_clouds);
        assert!(!off.for_new_box(End, Nether).no_clouds);
        assert!(off.for_new_box(End, End).no_clouds);
        assert!(off.for_new_box(Overworld, Nether).no_clouds);
    }

    #[test]
    fn clouds_have_a_value_below_and_one_above() {
        let dim = Dimension::Overworld;
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut low = SceneFile::for_box("w".to_string(), dim, bounds).camera;
        low.eye[1] = CLOUD_BASE;
        let mut high = low;
        high.eye[1] = CLOUD_BASE + 1.0;
        let mut s = BoxSettings::default();
        assert!(!s.sky_off(dim, &low) && s.sky_off(dim, &high));
        s.set_sky_off(dim, &low, true);
        s.set_sky_off(dim, &high, false);
        // Each stays as it was set.
        assert!(s.sky_off(dim, &low) && !s.sky_off(dim, &high));
        let kept = s.for_new_box(dim, dim);
        assert_eq!((kept.no_clouds, kept.clouds_above), (true, true));
        // What is drawn is what the switch shows, at both heights.
        for (camera, shown) in [(low, false), (high, true)] {
            s.camera = Some(camera);
            let drawn = as_drawn(s.scene("w", dim, bounds));
            assert_eq!(drawn.clouds_shown(), shown);
        }
        // From above the file holds that they are on there, and gives it back.
        let text = as_drawn(s.scene("w", dim, bounds)).to_text().unwrap();
        let read = BoxSettings::of_scene(&SceneFile::from_text(&text).unwrap());
        assert!(read.clouds_above);
        // From below it does not.
        s.camera = Some(low);
        let text = as_drawn(s.scene("w", dim, bounds)).to_text().unwrap();
        let read = BoxSettings::of_scene(&SceneFile::from_text(&text).unwrap());
        assert_eq!((read.no_clouds, read.clouds_above), (true, false));
        // The End's switch is one at every height.
        s.set_sky_off(Dimension::End, &high, false);
        assert!(!s.no_clouds);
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
