//! The scene of the window as a document: its file, how it began and whether something of it is
//! not saved. Nothing is drawn here.

use std::path::{Path, PathBuf};

use project::{SceneCamera, SceneFile};
use world::Dimension;

/// What a scene without a file is called.
const NEW_SCENE: &str = "New scene";

/// How a scene began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Origin {
    /// Opened from a file.
    File,
    /// The user drew its box on the map.
    #[default]
    Drawn,
    /// 3D made its box by itself.
    MadeBy3d,
}

/// The state of one scene. The default is that of a window without one.
#[derive(Clone, Debug, Default)]
pub struct SceneDoc {
    file: Option<PathBuf>,
    origin: Origin,
    /// The scene as last saved, or as it began.
    kept: Option<SceneFile>,
    /// Its box has been on screen in 3D.
    seen: bool,
    /// The camera of the last render started from it.
    rendered: Option<SceneCamera>,
    /// A render was started since the last save or opening with another camera than the file's.
    other_view: bool,
    /// Counts the scenes of this window.
    serial: u64,
}

impl SceneDoc {
    /// The scene of a file, `scene` being what the window shows of it.
    pub fn opened(&mut self, file: PathBuf, scene: SceneFile) {
        self.begin(Origin::File, scene);
        self.file = Some(file);
    }

    /// A new scene, whose box the user has drawn.
    pub fn drawn(&mut self, scene: SceneFile) {
        self.begin(Origin::Drawn, scene);
    }

    /// A new scene, whose box 3D has made.
    pub fn made_by_3d(&mut self, scene: SceneFile) {
        self.begin(Origin::MadeBy3d, scene);
    }

    fn begin(&mut self, origin: Origin, scene: SceneFile) {
        *self = SceneDoc {
            origin,
            kept: Some(scene),
            serial: self.serial + 1,
            ..SceneDoc::default()
        };
    }

    /// `scene` has been written to `file`.
    pub fn saved(&mut self, file: PathBuf, scene: SceneFile) {
        self.file = Some(file);
        self.kept = Some(scene);
        self.other_view = false;
    }

    /// The scene's box has been shown in 3D.
    pub fn seen_in_3d(&mut self) {
        self.seen = true;
    }

    /// A render of the scene was started with `camera`.
    pub fn render_started(&mut self, camera: SceneCamera) {
        self.rendered = Some(camera);
        self.other_view |= self
            .kept
            .as_ref()
            .is_some_and(|kept| place(&kept.camera) != place(&camera));
    }

    /// The scene's file, once it has one.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The name of the scene's file without `.json`, once it has one.
    pub fn file_name(&self) -> Option<String> {
        let stem = self.file.as_ref()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }

    /// What the scene is called.
    pub fn name(&self) -> String {
        self.file_name().unwrap_or_else(|| NEW_SCENE.to_string())
    }

    /// The dimension of the scene, if there is one.
    pub fn dimension(&self) -> Option<Dimension> {
        self.kept.as_ref().map(|kept| kept.dimension)
    }

    /// Tells one scene of the window from the next.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Whether something of the scene, which is now `now`, would be lost. Flying alone never
    /// counts.
    pub fn unsaved(&self, now: &SceneFile) -> bool {
        let Some(kept) = &self.kept else {
            return false;
        };
        if self.file.is_some() {
            return differs(kept, now) || self.other_view;
        }
        match self.origin {
            Origin::MadeBy3d => differs(kept, now) || self.rendered.is_some(),
            // An opened scene has a file and does not come here.
            Origin::Drawn | Origin::File => self.seen,
        }
    }
}

/// Where a camera is and where it looks; its lens is a setting of the scene.
fn place(camera: &SceneCamera) -> ([f64; 3], f64, f64) {
    (camera.eye, camera.yaw, camera.pitch)
}

/// Whether the two differ, in something but the camera's place, as their files would.
fn differs(a: &SceneFile, b: &SceneFile) -> bool {
    let same_view = |scene: &SceneFile| {
        let mut scene = scene.clone();
        // The window has one world, however the file that was opened names it.
        scene.world.clear();
        scene.camera.eye = [0.0; 3];
        (scene.camera.yaw, scene.camera.pitch) = (0.0, 0.0);
        scene
    };
    let (a, b) = (same_view(a), same_view(b));
    match (a.to_text(), b.to_text()) {
        (Ok(a), Ok(b)) => a != b,
        // One that cannot be written.
        _ => a != b,
    }
}

#[cfg(test)]
mod tests {
    use project::{SceneBox, Sun};

    use super::*;
    use crate::box_settings::BoxSettings;
    use crate::render_box::RenderBox;

    const DIM: Dimension = Dimension::Overworld;
    const BOUNDS: SceneBox = SceneBox {
        min: [-16, -8, 0],
        max: [48, 90, 32],
    };

    /// The scene the window has of a box under `settings`.
    fn window(settings: &BoxSettings) -> SceneFile {
        settings.scene("Town", DIM, BOUNDS)
    }

    fn start() -> SceneFile {
        window(&BoxSettings::default())
    }

    fn flown() -> SceneFile {
        let mut scene = start();
        scene.camera.eye[0] += 3.0;
        scene.camera.yaw += 10.0;
        scene.camera.pitch -= 5.0;
        scene
    }

    /// The window's scene with each thing but the camera changed once.
    fn changes() -> Vec<(&'static str, SceneFile)> {
        let under = |change: fn(&mut BoxSettings)| {
            let mut settings = BoxSettings::default();
            change(&mut settings);
            window(&settings)
        };
        let mut moved = start();
        moved.bounds.min[0] -= 1;
        let mut cut = start();
        cut.bounds.max[1] -= 1;
        let view = |name: &str| crate::views::view_from(name.to_string(), &start().camera, 70.0);
        let mut viewed = start();
        viewed.views.push(view("View 1"));
        vec![
            ("view added", viewed),
            ("time", under(|s| s.time = Some(100.0))),
            ("clouds", under(|s| s.no_clouds = true)),
            ("cloud height", under(|s| s.cloud_height = Some(256.0))),
            ("brightness", under(|s| s.exposure = 0.5)),
            ("field of view", under(|s| s.fov = Some(70.0))),
            ("fog", under(|s| s.fog = 500.0)),
            ("sunbeams", under(|s| s.sunbeams = 0.5)),
            ("resolution", under(|s| s.size = Some([1280, 720]))),
            ("samples", under(|s| s.samples = Some(64))),
            ("blur", under(|s| s.blur = 0.4)),
            ("sharp point", under(|s| s.sharp_at = Some([1.0, 2.0, 3.0]))),
            ("360 picture", under(|s| s.panorama = true)),
            ("look", under(|s| s.look = crate::look_row::Look::Preview)),
            ("box moved", moved),
            ("box height", cut),
        ]
    }

    fn with_file() -> SceneDoc {
        let mut doc = SceneDoc::default();
        doc.opened(PathBuf::from("Cherry house.json"), start());
        doc.seen_in_3d();
        doc
    }

    #[test]
    fn the_name_is_that_of_the_file() {
        let mut doc = SceneDoc::default();
        assert_eq!((doc.name().as_str(), doc.file_name()), ("New scene", None));
        doc.drawn(start());
        assert_eq!(doc.name(), "New scene");
        doc.saved(Path::new("folder").join("Town 1.json"), start());
        assert_eq!(doc.name(), "Town 1");
        doc.opened(PathBuf::from("My. house.JSON"), start());
        assert_eq!(doc.name(), "My. house");
        doc.drawn(start());
        assert_eq!(doc.name(), "New scene", "a new box starts a new scene");
    }

    #[test]
    fn without_a_scene_nothing_is_unsaved() {
        let mut doc = SceneDoc::default();
        assert!(!doc.unsaved(&start()));
        doc.seen_in_3d();
        assert!(!doc.unsaved(&start()));
        assert_eq!(doc.dimension(), None);
    }

    #[test]
    fn with_a_file_everything_but_the_camera_counts() {
        let doc = with_file();
        assert!(!doc.unsaved(&start()));
        assert!(!doc.unsaved(&flown()), "flying alone");
        for (what, scene) in changes() {
            assert!(doc.unsaved(&scene), "{what}");
        }
        // Set and set back.
        assert!(!doc.unsaved(&start()));
    }

    #[test]
    fn a_view_renamed_or_removed_is_a_change() {
        let mut kept = start();
        let view = crate::views::view_from("View 1".to_string(), &kept.camera, 70.0);
        kept.views.push(view);
        let mut doc = SceneDoc::default();
        doc.opened(PathBuf::from("a.json"), kept.clone());
        assert!(!doc.unsaved(&kept));
        let mut renamed = kept.clone();
        renamed.views[0].name = "Bridge".to_string();
        assert!(doc.unsaved(&renamed));
        assert!(doc.unsaved(&start()), "removed");
    }

    #[test]
    fn flying_across_the_clouds_is_not_a_change() {
        for no_clouds in [false, true] {
            let settings = BoxSettings {
                no_clouds,
                ..BoxSettings::default()
            };
            let mut low = window(&settings);
            low.camera.eye[1] = 100.0;
            let mut high = low.clone();
            high.camera.eye[1] = 300.0;
            for (kept, now) in [(&low, &high), (&high, &low)] {
                let mut doc = SceneDoc::default();
                doc.opened(PathBuf::from("a.json"), kept.clone());
                assert!(!doc.unsaved(now));
            }
        }
    }

    #[test]
    fn an_older_file_from_above_opens_without_the_dot() {
        let mut old = start();
        old.camera.eye[1] = 300.0;
        old.render.clouds_above = false;
        // As the window takes it over: the switch off, as the file looks.
        let shown = window(&BoxSettings::of_scene(&old));
        assert!(!shown.render.clouds);
        let mut doc = SceneDoc::default();
        doc.opened(PathBuf::from("a.json"), shown.clone());
        assert!(!doc.unsaved(&shown));
    }

    #[test]
    fn with_a_file_a_render_of_another_view_counts() {
        let mut doc = with_file();
        doc.render_started(start().camera);
        assert!(!doc.unsaved(&start()), "the saved view");
        doc.render_started(flown().camera);
        assert!(doc.unsaved(&start()), "that view is meant");
        doc.render_started(start().camera);
        assert!(doc.unsaved(&start()), "it was still started");
        doc.saved(PathBuf::from("a.json"), flown());
        assert!(!doc.unsaved(&flown()));
        doc.render_started(flown().camera);
        assert!(!doc.unsaved(&start()));
        doc.render_started(start().camera);
        assert!(doc.unsaved(&flown()));
        doc.opened(PathBuf::from("a.json"), start());
        assert!(!doc.unsaved(&start()));
    }

    #[test]
    fn a_drawn_box_counts_once_it_was_seen_in_3d() {
        let mut doc = SceneDoc::default();
        doc.drawn(start());
        assert!(!doc.unsaved(&start()));
        // Moved, resized or set on the map.
        for (what, scene) in changes() {
            assert!(!doc.unsaved(&scene), "{what}");
        }
        doc.seen_in_3d();
        assert!(doc.unsaved(&start()));
        assert!(doc.unsaved(&flown()));
        doc.drawn(start());
        assert!(!doc.unsaved(&start()), "the next box was not seen");
    }

    #[test]
    fn a_box_that_3d_made_counts_once_something_is_done_with_it() {
        let mut doc = SceneDoc::default();
        doc.made_by_3d(start());
        doc.seen_in_3d();
        assert!(!doc.unsaved(&start()));
        assert!(!doc.unsaved(&flown()), "flying alone");
        for (what, scene) in changes() {
            assert!(doc.unsaved(&scene), "{what}");
        }
        assert!(!doc.unsaved(&start()), "set back");
        doc.render_started(start().camera);
        assert!(doc.unsaved(&start()), "a render was started from it");
    }

    #[test]
    fn a_saved_scene_is_a_scene_with_a_file() {
        for made in [SceneDoc::drawn, SceneDoc::made_by_3d] {
            let mut doc = SceneDoc::default();
            made(&mut doc, start());
            doc.seen_in_3d();
            doc.render_started(flown().camera);
            assert!(doc.unsaved(&start()));
            doc.saved(PathBuf::from("Town 1.json"), start());
            assert!(!doc.unsaved(&start()));
            assert!(!doc.unsaved(&flown()));
            assert!(doc.unsaved(&changes()[0].1));
        }
    }

    #[test]
    fn each_new_scene_has_a_number_of_its_own() {
        let mut doc = SceneDoc::default();
        let mut seen = vec![doc.serial()];
        doc.drawn(start());
        seen.push(doc.serial());
        doc.made_by_3d(start());
        seen.push(doc.serial());
        doc.opened(PathBuf::from("a.json"), start());
        seen.push(doc.serial());
        assert_eq!(seen, [0, 1, 2, 3]);
        doc.saved(PathBuf::from("b.json"), start());
        assert_eq!(doc.serial(), 3, "saving keeps the scene");
    }

    #[test]
    fn a_scene_just_opened_has_nothing_unsaved() {
        // A file with values no control of the window would give, and another name of the world.
        let mut written = BoxSettings::default().scene("elsewhere/Town", DIM, BOUNDS);
        written.camera.eye = [0.1 + 0.2, 70.123_456_789, -3.000_000_001];
        (written.camera.yaw, written.camera.pitch) = (12.345_678_9, -0.1);
        written.camera.lens = project::Lens::Perspective {
            fov: 71.234_567_891,
            axis: project::Axis::Vertical,
        };
        (written.image.width, written.image.height) = (333, 222);
        written.render.sun = Sun::Time(123.456);
        (written.render.samples, written.render.exposure) = (777, 0.3);
        (written.render.fog, written.render.clouds) = (777.7, false);
        let name = format!("lumlith-gui-doc-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        written.save(&path).unwrap();
        let read = SceneFile::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        // As the window takes it over, see `MapScreen::show_scene`.
        let held = RenderBox::of_scene(read.bounds);
        let settings = BoxSettings::of_scene(&read);
        let shown = settings.scene("Town", DIM, held.scene_box());
        let mut doc = SceneDoc::default();
        doc.opened(path, shown.clone());
        assert!(!doc.unsaved(&shown));
        // What the window shows is what the file holds, without any rounding.
        assert!(!differs(&read, &shown));
        assert_eq!(read.camera, shown.camera);
    }
}
