//! What belongs to a render box besides its area.

use project::{SceneBox, SceneCamera, SceneFile, Sun};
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
}

impl BoxSettings {
    /// The scene of the box `bounds` with these settings, of the world named `world`.
    pub fn scene(&self, world: &str, dimension: Dimension, bounds: SceneBox) -> SceneFile {
        let mut scene = SceneFile::for_box(world.to_string(), dimension, bounds);
        if let Some(ticks) = self.time {
            scene.render.sun = Sun::Time(ticks);
        }
        if let Some([width, height]) = self.size {
            (scene.image.width, scene.image.height) = (width, height);
            // A camera that was never moved sees the whole box at the new shape.
            scene.frame_box();
        }
        if let Some(camera) = self.camera {
            scene.camera = camera;
        }
        if let Some(samples) = self.samples {
            scene.render.samples = samples;
        }
        scene.render.exposure = self.exposure;
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
