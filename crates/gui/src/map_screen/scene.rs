//! A scene file taken over into the screen of its world.

use map::MapLevel;
use project::SceneFile;

use super::MapScreen;
use crate::box_settings::BoxSettings;
use crate::map_worker::MapOf;
use crate::opened::Tab;
use crate::render_box::{BlockRect, Height, RenderBox};

impl MapScreen {
    /// Shows the box of `scene` in 3D, with the scene's camera, time and settings. The world
    /// must have the scene's dimension.
    pub fn show_scene(&mut self, scene: &SceneFile) {
        let dim = scene.dimension;
        if dim != self.of.dim {
            self.cuts.insert(self.of.dim, self.of.cut);
            self.of = MapOf {
                dim,
                cut: self.cuts.get(&dim).copied().flatten(),
                light: self.of.light,
            };
            self.load();
        }
        let ([x0, y0, z0], [x1, y1, z1]) = (scene.bounds.min, scene.bounds.max);
        let mut held = RenderBox::new(BlockRect {
            min: [x0, z0],
            max: [x1, z1],
        });
        // Set, so that they do not follow the map.
        held.bottom = Height { y: y0, set: true };
        held.top = Height {
            y: y1 - 1,
            set: true,
        };
        self.boxes.set(dim, held);
        self.settings.insert(dim, BoxSettings::of_scene(scene));
        // The map, once it is shown, has the box in its middle.
        let level = self.resume.map_or(MapLevel::ONE, |r| r.0);
        let middle = |a: i32, b: i32| (f64::from(a) + f64::from(b)) / 2.0;
        self.resume = Some((level, [middle(x0, x1), middle(z0, z1)]));
        self.go_to(Tab::Preview);
    }
}
