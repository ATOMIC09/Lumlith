//! The scene of the window: a new box, and a scene file taken over into the screen of its world.

use std::path::PathBuf;

use map::MapLevel;
use project::SceneFile;
use world::Dimension;

use super::MapScreen;
use crate::box_settings::BoxSettings;
use crate::map_worker::MapOf;
use crate::opened::Tab;
use crate::render_box::RenderBox;

impl MapScreen {
    /// The scene of the box of `dim` as it stands, if there is one.
    fn scene_of(&self, dim: Dimension) -> Option<SceneFile> {
        let bounds = self.boxes.standing(dim)?.scene_box();
        let settings = self.settings.get(&dim).copied().unwrap_or_default();
        Some(settings.scene(&self.world.named, dim, bounds))
    }

    /// The window's scene as it is now, whatever dimension is on screen.
    pub(super) fn doc_scene(&self) -> Option<SceneFile> {
        self.doc.dimension().and_then(|dim| self.scene_of(dim))
    }

    /// Whether something of the window's scene would be lost.
    pub fn scene_unsaved(&self) -> bool {
        self.doc_scene().is_some_and(|now| self.doc.unsaved(&now))
    }

    /// Makes the box of `dim`, a new one, that of a new scene: the only box, under the
    /// settings of the scene before it.
    fn new_box(&mut self, dim: Dimension) {
        let before = self.doc.dimension().unwrap_or(dim);
        let settings = self.settings.get(&before).copied().unwrap_or_default();
        self.settings.insert(dim, settings.for_new_box());
        self.boxes.keep_only(dim);
    }

    /// Starts the scene of a box the user has just drawn, if there is one.
    pub(super) fn take_drawn(&mut self) {
        let Some(dim) = self.boxes.take_drawn() else {
            return;
        };
        self.new_box(dim);
        if let Some(scene) = self.scene_of(dim) {
            self.doc.drawn(scene);
        }
    }

    /// Takes the box 3D has made or moved, with its heights: without a box in its dimension
    /// before, it starts a new scene, else it is the scene's box moved there.
    pub(super) fn place_box(&mut self, dim: Dimension, held: RenderBox) {
        let new = self.boxes.get(dim).is_none();
        self.boxes.set(dim, held);
        if new {
            self.new_box(dim);
            if let Some(scene) = self.scene_of(dim) {
                self.doc.made_by_3d(scene);
            }
        } else {
            // The camera of another place would not see this one.
            self.settings.entry(dim).or_default().camera = None;
        }
    }

    /// Shows the box of `scene`, read from `file`, in 3D, with the scene's camera, time and
    /// settings. The world must have the scene's dimension.
    pub fn show_scene(&mut self, scene: &SceneFile, file: PathBuf) {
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
        self.boxes.set(dim, RenderBox::of_scene(scene.bounds));
        self.boxes.keep_only(dim);
        self.settings.insert(dim, BoxSettings::of_scene(scene));
        if let Some(shown) = self.scene_of(dim) {
            self.doc.opened(file, shown);
        }
        let ([x0, _, z0], [x1, _, z1]) = (scene.bounds.min, scene.bounds.max);
        // The map, once it is shown, has the box in its middle.
        let level = self.resume.map_or(MapLevel::ONE, |r| r.0);
        let middle = |a: i32, b: i32| (f64::from(a) + f64::from(b)) / 2.0;
        self.resume = Some((level, [middle(x0, x1), middle(z0, z1)]));
        self.go_to(Tab::Preview);
    }
}
