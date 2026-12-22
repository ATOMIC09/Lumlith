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
}

impl BoxSettings {
    /// The scene of the box `bounds` with these settings, of the world named `world`.
    pub fn scene(&self, world: &str, dimension: Dimension, bounds: SceneBox) -> SceneFile {
        let mut scene = SceneFile::for_box(world.to_string(), dimension, bounds);
        if let Some(camera) = self.camera {
            scene.camera = camera;
        }
        if let Some(ticks) = self.time {
            scene.render.sun = Sun::Time(ticks);
        }
        scene
    }
}
