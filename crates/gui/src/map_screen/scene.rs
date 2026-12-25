//! The scene of the window: a new box, and a scene file taken over into the screen of its world.

use std::path::{Path, PathBuf};

use std::collections::HashMap;

use eframe::egui;
use map::MapLevel;
use project::SceneFile;
use world::Dimension;

use super::{Kept, MapScreen};
use crate::box_settings::BoxSettings;
use crate::map_worker::MapOf;
use crate::opened::Tab;
use crate::render_box::{Boxes, RenderBox};
use crate::save::Saved;
use crate::scene_ask::{NewBox, ToSave};
use crate::scene_doc::SceneDoc;

/// Seconds "Save" says that the file is written.
const SAYS_SAVED: f64 = 2.0;

/// The scene of the box of `dim` as it stands, if there is one.
fn scene_of(
    boxes: &Boxes,
    settings: &HashMap<Dimension, BoxSettings>,
    world: &str,
    dim: Dimension,
) -> Option<SceneFile> {
    let bounds = boxes.standing(dim)?.scene_box();
    let settings = settings.get(&dim).copied().unwrap_or_default();
    Some(settings.scene(world, dim, bounds))
}

/// Notes that the scene of `doc` is in a file as `saved` says, and fixes its box's heights.
fn note_saved(boxes: &mut Boxes, doc: &mut SceneDoc, serial: u64, saved: &Saved) -> bool {
    // Another scene may be in the window by now.
    let Some(path) = saved.path().filter(|_| serial == doc.serial()) else {
        return false;
    };
    let scene = saved.scene();
    if let Some(mut held) = boxes.get(scene.dimension) {
        held.fix_heights(scene.bounds);
        boxes.set(scene.dimension, held);
    }
    doc.saved(path.to_path_buf(), scene.clone());
    true
}

impl Kept {
    /// The scene as it was left, if there is one.
    fn scene(&self) -> Option<SceneFile> {
        let dim = self.doc.dimension()?;
        scene_of(&self.boxes, &self.settings, &self.named, dim)
    }

    /// Whether something of the scene would be lost.
    pub fn unsaved(&self) -> bool {
        self.scene().is_some_and(|now| self.doc.unsaved(&now))
    }

    /// The name of the scene's file without `.json`, once it has one.
    pub fn scene_file_name(&self) -> Option<String> {
        self.doc.file_name()
    }

    /// What "Save" would write, if there is a scene.
    pub fn scene_to_save(&self) -> Option<ToSave> {
        Some(ToSave {
            serial: self.doc.serial(),
            scene: self.scene()?,
            file: self.doc.file().map(Into::into),
            world: self.name.clone(),
        })
    }

    /// Takes note of what became of saving the scene with the number `serial`.
    pub fn scene_saved(&mut self, serial: u64, saved: &Saved) {
        note_saved(&mut self.boxes, &mut self.doc, serial, saved);
    }

    /// Lets go of the scene and its box: another world takes over the window.
    pub fn drop_scene(&mut self) {
        self.boxes = Boxes::default();
        self.doc = SceneDoc::default();
    }
}

impl MapScreen {
    /// The scene of the box of `dim` as it stands, if there is one.
    fn scene_of(&self, dim: Dimension) -> Option<SceneFile> {
        scene_of(&self.boxes, &self.settings, &self.world.named, dim)
    }

    /// The window's scene as it is now, whatever dimension is on screen.
    pub(super) fn doc_scene(&self) -> Option<SceneFile> {
        self.doc.dimension().and_then(|dim| self.scene_of(dim))
    }

    /// Whether something of the window's scene would be lost.
    pub fn scene_unsaved(&self) -> bool {
        self.doc_scene().is_some_and(|now| self.doc.unsaved(&now))
    }

    /// The name of the scene's file without `.json`, once it has one.
    pub fn scene_file_name(&self) -> Option<String> {
        self.doc.file_name()
    }

    /// What "Save" would write, if there is a scene.
    pub fn scene_to_save(&self) -> Option<ToSave> {
        Some(ToSave {
            serial: self.doc.serial(),
            scene: self.doc_scene()?,
            file: self.doc.file().map(Into::into),
            world: self.name.clone(),
        })
    }

    /// Takes note of what became of saving the scene with the number `serial`, and says it in
    /// the top bar.
    pub fn scene_saved(&mut self, ctx: &egui::Context, serial: u64, saved: Saved) {
        if note_saved(&mut self.boxes, &mut self.doc, serial, &saved) {
            self.saved_until = Some((serial, ctx.input(|i| i.time) + SAYS_SAVED));
        }
        self.printed = saved.path().map(Path::to_path_buf);
        (self.saved, self.saved_picture) = (Some(saved), None);
        ctx.request_repaint();
    }

    /// Keeps what is being typed in a field.
    pub fn finish_typing(&mut self) {
        self.finish_fields();
        self.finish_output_fields();
    }

    /// A new box that waits for the question, once.
    pub fn take_wants_box(&mut self) -> Option<NewBox> {
        self.wants_box.take()
    }

    /// Makes the box that was asked for, the scene before it being saved or given up.
    pub fn start_box(&mut self, new: NewBox) {
        match new {
            NewBox::Draw => {
                if !self.boxes.drawing() {
                    self.boxes.toggle();
                }
            }
            NewBox::Here(block) => self.make_box_and_open(block),
        }
    }

    /// Makes the box of `dim`, a new one, that of a new scene: the only box, under the
    /// settings of the scene before it.
    fn new_box(&mut self, dim: Dimension) {
        let before = self.doc.dimension().unwrap_or(dim);
        let settings = self.settings.get(&before).copied().unwrap_or_default();
        self.settings.insert(dim, settings.for_new_box(before, dim));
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
