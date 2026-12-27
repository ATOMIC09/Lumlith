use std::time::{Duration, Instant};

use project::{Axis, Folders, Mode, SceneBox, SceneMode};
use world::Dimension;

use super::*;
use crate::opening::Screen;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let name = format!("lumlith-gui-scene-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BOUNDS: SceneBox = SceneBox {
    min: [0, 0, 0],
    max: [32, 80, 32],
};

fn scene(world: &str) -> SceneFile {
    SceneFile::for_box(world.to_string(), Dimension::Overworld, BOUNDS)
}

/// Opens `source` as the window does; returns the screen it ends on.
fn open(scenes: &mut Scenes, temp: &Temp, source: Source) -> Screen<Arc<World>> {
    let folders = Folders {
        worlds_dir: Some(temp.0.join("worlds")),
        snapshot_dir: Some(temp.0.join("snaps")),
        ..Folders::default()
    };
    let mut screen = Screen::Wall;
    let job = screen.begin(opening::Tile::Drop).unwrap();
    scenes.start(
        Arc::new(Opener::new(folders)),
        source,
        job,
        egui::Context::default(),
    );
    let until = Instant::now() + Duration::from_secs(30);
    while screen.is_opening() {
        assert!(Instant::now() < until, "no answer came");
        std::thread::sleep(Duration::from_millis(1));
        screen.poll();
    }
    screen
}

fn scenes() -> Scenes {
    Scenes::new(AskPath::new(true))
}

fn message(screen: &Screen<Arc<World>>) -> &str {
    match screen {
        Screen::Failed { message, .. } => message,
        _ => panic!("the world opened"),
    }
}

#[test]
fn a_scene_opens_its_world_and_is_not_written_to() {
    let temp = Temp::new("open");
    let mut saved = scene("synthetic:demo");
    saved.render.samples = 7;
    let path = temp.write("view.json", &saved.to_text().unwrap());
    let before = (std::fs::read(&path).unwrap(), modified(&path));
    let mut scenes = scenes();
    let source = scenes.dropped(&path);
    assert!(matches!(source, Source::File(_)));
    let screen = open(&mut scenes, &temp, source);
    assert!(matches!(screen, Screen::Opened { .. }));
    assert_eq!(scenes.take_scene().unwrap().0, saved);
    assert_eq!((std::fs::read(&path).unwrap(), modified(&path)), before);
    assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 1);
}

fn modified(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn a_world_that_is_not_there_waits_for_its_folder() {
    let temp = Temp::new("missing");
    let saved = scene("gone");
    let path = temp.write("Old castle.json", &saved.to_text().unwrap());
    let mut scenes = scenes();
    let screen = open(&mut scenes, &temp, Source::File(path.clone()));
    assert_eq!(
        message(&screen),
        "The world of \"Old castle.json\" is not on this computer.\n\
         Drop its folder here to open it."
    );
    scenes.keep_missing();
    // The next folder takes the scene with it.
    let source = scenes.dropped(Path::new("synthetic:demo"));
    assert!(matches!(source, Source::Folder(..)));
    assert!(matches!(
        scenes.dropped(Path::new("synthetic:demo")),
        Source::Plain(_)
    ));
    assert!(matches!(
        open(&mut scenes, &temp, source),
        Screen::Opened { .. }
    ));
    assert_eq!(scenes.take_scene().unwrap().0, saved);

    // Opening anything else forgets it.
    open(&mut scenes, &temp, Source::File(path));
    scenes.keep_missing();
    scenes.forget();
    assert!(matches!(
        scenes.dropped(Path::new("synthetic:demo")),
        Source::Plain(_)
    ));
}

#[test]
fn a_folder_that_cannot_be_opened_leaves_the_scene_waiting() {
    let temp = Temp::new("again");
    let saved = scene("gone");
    let path = temp.write("g.json", &saved.to_text().unwrap());
    let mut scenes = scenes();
    open(&mut scenes, &temp, Source::File(path));
    scenes.keep_missing();
    // A folder that is no world.
    let no_world = temp.0.join("empty");
    std::fs::create_dir(&no_world).unwrap();
    let source = scenes.dropped(&no_world);
    let screen = open(&mut scenes, &temp, source);
    assert!(matches!(screen, Screen::Failed { .. }));
    scenes.keep_missing();
    let source = scenes.dropped(Path::new("synthetic:demo"));
    assert!(matches!(source, Source::Folder(..)));
    assert!(matches!(
        open(&mut scenes, &temp, source),
        Screen::Opened { .. }
    ));
    assert_eq!(scenes.take_scene().unwrap().0, saved);
}

#[test]
fn the_folder_must_have_the_dimension_of_the_scene() {
    // The made-up world has every dimension, so a copy of a small real one.
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let temp = Temp::new("dimension");
    let world = temp.0.join("worlds").join("w");
    std::fs::create_dir_all(world.join("db")).unwrap();
    let from = Path::new(&data).join("4-chunks");
    std::fs::copy(from.join("level.dat"), world.join("level.dat")).unwrap();
    for file in std::fs::read_dir(from.join("db")).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), world.join("db").join(file.file_name())).unwrap();
    }
    let mut saved = scene("gone");
    saved.dimension = Dimension::Nether;
    let path = temp.write("n.json", &saved.to_text().unwrap());
    let mut scenes = scenes();
    open(&mut scenes, &temp, Source::File(path));
    scenes.keep_missing();
    let source = scenes.dropped(Path::new("w"));
    let screen = open(&mut scenes, &temp, source);
    assert_eq!(
        message(&screen),
        "The scene \"n.json\" is of the nether, which this world does not have."
    );
    // It goes on waiting for a folder that has it.
    scenes.keep_missing();
    assert!(matches!(scenes.dropped(Path::new("w")), Source::Folder(..)));
    drop((screen, scenes));
    project::finish_removals();
}

#[test]
fn files_that_are_no_scenes_say_why() {
    let temp = Temp::new("broken");
    let newer = scene("synthetic:demo").to_text().unwrap();
    let newer = newer.replace("\"version\": 1", "\"version\": 9");
    let cases = [
        ("cut.json", "{\"version\": 1", "cannot read the JSON"),
        ("other.json", "{}", "not a Lumlith scene file"),
        ("new.json", newer.as_str(), "newer than version 2"),
    ];
    let mut scenes = scenes();
    for (name, text, why) in cases {
        let screen = open(&mut scenes, &temp, Source::File(temp.write(name, text)));
        let said = message(&screen);
        assert!(said.starts_with(&format!("\"{name}\": ")), "{said}");
        assert!(said.contains(why), "{said}");
    }
    let screen = open(&mut scenes, &temp, Source::File(temp.0.join("none.json")));
    assert!(message(&screen).starts_with("\"none.json\": cannot read the file"));
}

/// Changes one setting of a scene.
type Change = fn(&mut SceneFile);

#[test]
fn what_the_command_line_alone_knows_is_named() {
    let changes: [(Change, &str); 10] = [
        (|s| s.render.mode = SceneMode::Albedo, "mode"),
        (
            |s| {
                s.camera.lens = Lens::Perspective {
                    fov: 80.0,
                    axis: Axis::Horizontal,
                }
            },
            "horizontal_field_of_view",
        ),
        (
            |s| s.camera.lens = Lens::Orthographic { height: 40.0 },
            "orthographic_height",
        ),
        (|s| s.image.bits = 16, "bits"),
        (|s| s.biome = Some("plains".to_string()), "biome"),
        (
            |s| {
                let text = s.to_text().unwrap();
                let text = text.replace(
                    "\n  }\n}",
                    "\n  },\n  \"advanced\": {\"tone\": \"none\"}\n}",
                );
                *s = SceneFile::from_text(&text).unwrap();
            },
            "tone",
        ),
        (|s| s.render.depth = 2, "depth"),
        (|s| s.render.seed = 3, "seed"),
        (|s| s.render.aimed_rays = false, "aimed_rays"),
        (
            |s| {
                s.render.sun = Sun::Angles {
                    azimuth: 90.0,
                    altitude: 30.0,
                }
            },
            "sun",
        ),
    ];
    let temp = Temp::new("unshown");
    let mut scenes = scenes();
    for (change, name) in changes {
        let mut saved = scene("synthetic:demo");
        change(&mut saved);
        let path = temp.write("s.json", &saved.to_text().unwrap());
        let screen = open(&mut scenes, &temp, Source::File(path));
        assert_eq!(
            message(&screen),
            format!("This scene has settings only the command line knows: {name}")
        );
    }
    // The first one is named.
    let mut both = scene("w");
    (both.render.seed, both.image.bits) = (1, 16);
    assert_eq!(unshown(&both), Some("bits"));
    // Everything the window has a control for.
    let mut all = scene("w");
    all.image.width = 320;
    all.render.fog = 100.0;
    all.render.clouds = false;
    all.camera.lens = Lens::Perspective {
        fov: 80.0,
        axis: Axis::Vertical,
    };
    assert_eq!(unshown(&all), None);
    assert!(matches!(all.mode(), Mode::Path(_)));
    // The other look of the window.
    all.render.mode = SceneMode::Preview;
    assert_eq!(unshown(&all), None);
}

#[test]
fn only_json_files_are_scenes() {
    let temp = Temp::new("kind");
    let file = temp.write("a.JSON", "x");
    assert!(is_scene_file(&file));
    assert!(!is_scene_file(&temp.write("a.txt", "x")));
    assert!(!is_scene_file(&temp.0.join("gone.json")));
    std::fs::create_dir(temp.0.join("world.json")).unwrap();
    assert!(!is_scene_file(&temp.0.join("world.json")));
}
