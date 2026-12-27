//! What belongs to a render box besides its area.

use project::{Axis, Lens, SceneBox, SceneCamera, SceneFile, SceneView, Sun};
use world::Dimension;

use crate::look_row::Look;

/// The settings of the box of one dimension.
#[derive(Clone, Debug, Default)]
pub struct BoxSettings {
    /// The camera once the user has moved it.
    pub camera: Option<SceneCamera>,
    /// The time of day in game ticks, once the user has set it.
    pub time: Option<f64>,
    /// The image's width and height, once the user has set them.
    pub size: Option<[u32; 2]>,
    /// The samples per pixel, once the user has set them.
    pub samples: Option<u32>,
    /// How the scene is lit.
    pub look: Look,
    /// The brightness in stops; 0 unless the user has moved it.
    pub exposure: f32,
    /// The vertical field of view in degrees, once the user has set it.
    pub fov: Option<f64>,
    /// The distance of the full fog in blocks, 0 for no fog.
    pub fog: f32,
    /// The user has turned "Clouds" off, at every height, or in the End "Purple glow".
    pub no_clouds: bool,
    /// The height of the clouds, once the user or a file has set it; else the game's.
    pub cloud_height: Option<f64>,
    /// The blur of the lens, 0 (none) to 1.
    pub blur: f64,
    /// The point the sharp plane of the blur goes through, once "Sharp here" has chosen one.
    pub sharp_at: Option<[f64; 3]>,
    /// How strongly the light of the sun or the moon shows in the air, 0 (not at all) to 1.
    pub sunbeams: f32,
    /// The picture is the 360 degree one.
    pub panorama: bool,
    /// The width of the 360 degree picture, once set; `size` keeps the flat picture's.
    pub round_width: Option<u32>,
    /// The views saved with the scene.
    pub views: Vec<SceneView>,
}

/// The width of a 360 degree picture until another is set.
const ROUND_WIDTH: u32 = 4096;

/// Whether the time of day changes anything in `dim`: only the overworld has a sun.
pub fn has_time(dim: Dimension) -> bool {
    dim == Dimension::Overworld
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
        let panorama = scene.camera.lens == Lens::Panorama;
        BoxSettings {
            camera: Some(scene.camera),
            time,
            size: (!panorama).then_some([scene.image.width, scene.image.height]),
            samples: Some(scene.render.samples),
            look: Look::of(scene.render.mode),
            exposure: scene.render.exposure,
            fov,
            fog: scene.render.fog,
            // What the file draws: an older one may hold `clouds` and show none from above.
            no_clouds: !scene.clouds_shown(),
            cloud_height: Some(scene.render.cloud_height),
            blur: scene.camera.blur,
            sharp_at: scene.camera.sharp_at,
            sunbeams: scene.render.sunbeams,
            panorama,
            round_width: panorama.then_some(scene.image.width),
            views: scene.views.clone(),
        }
    }

    /// What a new box in `to` takes from the scene before it, in `from`: all but where the
    /// camera was, the fog, the height of the clouds, the blur with its sharp point, the
    /// sunbeams and the saved views.
    pub fn for_new_box(&self, from: Dimension, to: Dimension) -> BoxSettings {
        // In the End the switch for the clouds is another one, the purple glow, so it does not
        // go there or back: it starts on.
        let other_switch = (from == Dimension::End) != (to == Dimension::End);
        BoxSettings {
            camera: None,
            // Off, so that the new box is seen: it is looked at from outside.
            fog: 0.0,
            no_clouds: self.no_clouds && !other_switch,
            // A new scene has them at the game's height.
            cloud_height: None,
            blur: 0.0,
            sharp_at: None,
            sunbeams: 0.0,
            views: Vec::new(),
            ..self.clone()
        }
    }

    /// The size of the 360 degree picture.
    pub fn round_size(&self) -> [u32; 2] {
        let width = self.round_width.unwrap_or(ROUND_WIDTH);
        [width, width / 2]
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
        let usual = scene.camera.lens;
        if let Some(camera) = self.camera {
            scene.camera = camera;
            // A camera flown in the 360 picture does not say what the flat one's lens is.
            let kept = Some(camera.lens).filter(|&kept| kept != Lens::Panorama);
            scene.camera.lens = lens.or(kept).unwrap_or(usual);
        }
        if self.panorama {
            // After the framing, which is that of the flat picture.
            scene.camera.lens = Lens::Panorama;
            [scene.image.width, scene.image.height] = self.round_size();
        }
        scene.camera.blur = self.blur;
        scene.camera.sharp_at = self.sharp_at;
        scene.views.clone_from(&self.views);
        if let Some(samples) = self.samples {
            scene.render.samples = samples;
        }
        scene.render.mode = self.look.mode();
        scene.render.exposure = self.exposure;
        scene.render.fog = self.fog;
        scene.render.sunbeams = self.sunbeams;
        scene.render.clouds = !self.no_clouds;
        if let Some(height) = self.cloud_height {
            scene.render.cloud_height = height;
        }
        // Asked for above them too, so that the height changes nothing.
        scene.render.clouds_above = !self.no_clouds && dimension == Dimension::Overworld;
        scene
    }
}

#[cfg(test)]
mod tests {
    use project::CLOUD_BASE;

    use super::*;

    #[test]
    fn the_look_is_a_setting_of_the_scene() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let dim = Dimension::Overworld;
        let first = settings.scene("w", dim, bounds);
        assert_eq!(first.render.mode, project::SceneMode::Path);
        settings.look = Look::Preview;
        let saved = settings.scene("w", dim, bounds);
        assert_eq!(saved.render.mode, project::SceneMode::Preview);
        assert_eq!(BoxSettings::of_scene(&saved).look, Look::Preview);
        assert_eq!(
            settings.for_new_box(dim, Dimension::End).look,
            Look::Preview
        );
    }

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
        let mut kept = old.render;
        kept.fog = 0.0;
        assert_eq!((new.image, new.render), (old.image, kept));
        assert_eq!(new.camera.lens, old.camera.lens);
        assert_ne!(new.camera.eye, old.camera.eye, "the new box is in sight");
    }

    #[test]
    fn the_first_camera_ignores_the_clouds_and_a_moved_one_stays() {
        let dim = Dimension::Overworld;
        let bounds = SceneBox {
            min: [0, 60, 0],
            max: [80, 150, 80],
        };
        let mut settings = BoxSettings::default();
        for (size, fov) in [(None, None), (Some([800, 800]), Some(70.0))] {
            (settings.size, settings.fov) = (size, fov);
            settings.no_clouds = false;
            let on = settings.scene("w", dim, bounds);
            settings.no_clouds = true;
            assert_eq!(settings.scene("w", dim, bounds).camera, on.camera);
            assert!(on.camera.eye[1] <= 190.0, "{:?}", on.camera);
        }
        let mut moved = settings.scene("w", dim, bounds).camera;
        (moved.eye, moved.pitch) = ([1.0, 300.0, 2.0], 50.0);
        settings.camera = Some(moved);
        assert_eq!(settings.scene("w", dim, bounds).camera, moved);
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
    fn a_new_box_starts_without_fog() {
        use Dimension::{End, Nether, Overworld};
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let fog = |s: BoxSettings, dim| s.scene("w", dim, bounds).render.fog;
        let set = BoxSettings {
            fog: 500.0,
            ..BoxSettings::default()
        };
        for from in [Overworld, Nether, End] {
            for to in [Overworld, Nether, End] {
                for before in [BoxSettings::default(), set.clone()] {
                    assert_eq!(fog(before.for_new_box(from, to), to), 0.0);
                }
            }
        }
    }

    #[test]
    fn a_fog_of_96_stays_from_a_file_and_in_a_resized_box() {
        let dim = Dimension::Nether;
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut saved = SceneFile::for_box("w".to_string(), dim, bounds);
        saved.render.fog = 96.0;
        let read = SceneFile::from_text(&saved.to_text().unwrap()).unwrap();
        let mut settings = BoxSettings::of_scene(&read);
        assert_eq!(settings.scene("w", dim, bounds).render.fog, 96.0);
        // The handles move the box and give up the camera only.
        settings.camera = None;
        let larger = SceneBox {
            min: [-16, 0, 0],
            max: [32, 16, 16],
        };
        assert_eq!(settings.scene("w", dim, larger).render.fog, 96.0);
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

    /// A box and two cameras of it, one under the clouds and one above them.
    fn below_and_above() -> (SceneBox, [SceneCamera; 2]) {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let scene = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        let at = |height| {
            let mut camera = scene.camera;
            camera.eye[1] = height;
            camera
        };
        (bounds, [at(CLOUD_BASE), at(CLOUD_BASE + 1.0)])
    }

    #[test]
    fn clouds_are_one_value_for_every_height() {
        let dim = Dimension::Overworld;
        let (bounds, cameras) = below_and_above();
        // A new scene has them on, and each value stays on both sides.
        for no_clouds in [false, true] {
            let mut s = BoxSettings {
                no_clouds,
                ..BoxSettings::default()
            };
            for camera in cameras {
                s.camera = Some(camera);
                let drawn = s.scene("w", dim, bounds);
                assert_eq!(drawn.clouds_shown(), !no_clouds);
                assert_eq!(BoxSettings::of_scene(&drawn).no_clouds, no_clouds);
            }
            assert_eq!(s.for_new_box(dim, dim).no_clouds, no_clouds);
        }
    }

    #[test]
    fn clouds_go_into_the_scene_and_its_file() {
        let dim = Dimension::Overworld;
        let (bounds, [low, high]) = below_and_above();
        for (camera, above) in [(low, false), (high, true)] {
            for on in [false, true] {
                let settings = BoxSettings {
                    camera: Some(camera),
                    no_clouds: !on,
                    ..BoxSettings::default()
                };
                let text = settings.scene("w", dim, bounds).to_text().unwrap();
                assert!(text.contains(&format!("\"clouds\": {on}")), "{text}");
                assert_eq!(text.contains("\"clouds_above\": true"), on && above);
                assert_eq!(text.contains("clouds_above"), on && above);
                let read = SceneFile::from_text(&text).unwrap();
                assert_eq!(BoxSettings::of_scene(&read).no_clouds, !on);
            }
        }
    }

    #[test]
    fn the_height_of_the_clouds_is_taken_over_but_not_to_a_new_box() {
        let dim = Dimension::Overworld;
        let (bounds, _) = below_and_above();
        let mut saved = SceneFile::for_box("w".to_string(), dim, bounds);
        assert_eq!(saved.render.cloud_height, CLOUD_BASE);
        // Between two places of the slider, and kept so.
        saved.render.cloud_height = 301.5;
        let settings = BoxSettings::of_scene(&saved);
        assert_eq!(settings.scene("w", dim, bounds).render.cloud_height, 301.5);
        let next = settings.for_new_box(dim, dim).scene("w", dim, bounds);
        assert_eq!(next.render.cloud_height, CLOUD_BASE);
    }

    #[test]
    fn an_older_file_from_above_opens_with_the_clouds_off() {
        let (bounds, [_, high]) = below_and_above();
        let mut old = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        old.camera = high;
        assert!(old.render.clouds && !old.render.clouds_above);
        assert!(BoxSettings::of_scene(&old).no_clouds);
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

    #[test]
    fn blur_the_360_picture_and_views_come_back_from_a_file() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let dim = Dimension::Overworld;
        let mut saved = SceneFile::for_box("w".to_string(), dim, bounds);
        saved.camera.lens = Lens::Panorama;
        saved.camera.blur = 0.405;
        saved.camera.sharp_at = Some([1.0, 2.0, 3.0]);
        (saved.image.width, saved.image.height) = (1002, 501);
        saved.render.sunbeams = 0.37;
        saved.views.push(SceneView {
            name: "Gate".to_string(),
            position: [4.0, 5.0, 6.0],
            yaw: 90.0,
            pitch: 10.0,
            field_of_view: 70.0,
            sharp_at: None,
        });
        let text = saved.to_text().unwrap();
        let read = SceneFile::from_text(&text).unwrap();
        let settings = BoxSettings::of_scene(&read);
        let again = settings.scene("w", dim, bounds).to_text().unwrap();
        assert_eq!(again, text, "nothing is lost");
        // Back to "Normal", the camera of the file has a flat lens again.
        let mut flat = settings.clone();
        flat.panorama = false;
        let flat = flat.scene("w", dim, bounds);
        assert!(matches!(flat.camera.lens, Lens::Perspective { .. }));
        assert_eq!([flat.image.width, flat.image.height], [1920, 1080]);
        assert_eq!(flat.camera.sharp_at, saved.camera.sharp_at);
        // A new box starts without blur, its point, sunbeams and the views.
        let new = settings.for_new_box(dim, dim).scene("w", dim, bounds);
        assert_eq!(new.render.sunbeams, 0.0);
        assert_eq!((new.camera.blur, new.camera.sharp_at), (0.0, None));
        assert!(new.views.is_empty());
    }

    #[test]
    fn a_scene_without_sunbeams_is_written_as_before() {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        let mut settings = BoxSettings::default();
        let dim = Dimension::Overworld;
        let usual = settings.scene("w", dim, bounds).to_text().unwrap();
        assert!(
            usual.contains("\"version\": 1,") && !usual.contains("sunbeams"),
            "{usual}"
        );
        settings.sunbeams = 0.5;
        let beams = settings.scene("w", dim, bounds).to_text().unwrap();
        assert!(beams.contains("\"sunbeams\": 0.5,"), "{beams}");
        let read = SceneFile::from_text(&beams).unwrap();
        assert_eq!(BoxSettings::of_scene(&read).sunbeams, 0.5);
        settings.sunbeams = 0.0;
        assert_eq!(settings.scene("w", dim, bounds).to_text().unwrap(), usual);
    }
}
