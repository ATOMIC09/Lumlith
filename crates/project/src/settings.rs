//! What the program remembers from one start to the next, in a small JSON file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::Serialize;
use serde_json::Value;

use crate::RenderFile;

/// The version of the file's layout.
const VERSION: u32 = 1;

/// What the program remembers; the defaults are those of a first start.
// The fields are written in the order they are declared in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// Whether the window looks for a newer version when it starts.
    pub check_for_updates: bool,
    /// The folders that were chosen or saved in.
    pub folders: SavedFolders,
    /// The map's switches.
    pub map: MapSwitches,
    /// The isometric view's switches.
    pub isometric: IsoSwitches,
    /// The path tracing switch of 3D; in a file before 1.3.0 also that of the isometric view.
    pub path_tracing: bool,
    /// How 3D renders.
    pub render: RenderSwitches,
    /// The window's own choices.
    pub window: WindowChoices,
}

/// What was chosen in the window itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WindowChoices {
    /// The tab of the first screen.
    pub worlds: WorldsTab,
}

/// Which worlds the first screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WorldsTab {
    /// Those of both editions.
    #[default]
    All,
    /// Java Edition's alone.
    Java,
    /// Bedrock Edition's alone.
    Bedrock,
}

/// The remembered folders; `None` for the automatic or usual one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SavedFolders {
    /// The folder the user chose for the game.
    pub game: Option<PathBuf>,
    /// The folder the user chose for further worlds.
    pub worlds: Option<PathBuf>,
    /// The folder the user chose for the Java game.
    pub java: Option<PathBuf>,
    /// The folder renders are saved in.
    pub renders: Option<PathBuf>,
    /// The folder a screenshot was last saved in.
    pub screenshots: Option<PathBuf>,
    /// The folder a scene was last saved in.
    pub scenes: Option<PathBuf>,
}

/// The switches of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct MapSwitches {
    /// "Shading".
    pub shading: bool,
    /// "Water depth".
    pub water_depth: bool,
    /// "Chunk grid".
    pub chunk_grid: bool,
    /// "Places": the pins of the map and the isometric view.
    pub places: bool,
}

/// The switches of the isometric view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct IsoSwitches {
    /// "Shading".
    pub shading: bool,
    /// How the view is lit.
    pub look: IsoLook,
}

/// How the isometric view is lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IsoLook {
    /// The quick light.
    #[default]
    Preview,
    /// The game's own light.
    Fancy,
    /// Path traced light.
    Path,
    /// Path traced light in the look Vibrant.
    Vibrant,
}

/// The switches of a render.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RenderSwitches {
    /// "Remove noise".
    pub remove_noise: bool,
    /// The kind of file; written only when it is not the usual PNG.
    #[serde(skip_serializing_if = "is_usual")]
    pub file: RenderFile,
}

/// Whether the kind of file is the usual one.
fn is_usual(file: &RenderFile) -> bool {
    *file == RenderFile::default()
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            check_for_updates: true,
            folders: SavedFolders::default(),
            map: MapSwitches {
                shading: true,
                water_depth: true,
                chunk_grid: false,
                places: true,
            },
            isometric: IsoSwitches {
                shading: true,
                look: IsoLook::Preview,
            },
            path_tracing: false,
            render: RenderSwitches {
                remove_noise: true,
                file: RenderFile::Png,
            },
            window: WindowChoices::default(),
        }
    }
}

/// The file as it is written.
#[derive(Serialize)]
struct Stored<'a> {
    version: u32,
    #[serde(flatten)]
    settings: &'a Settings,
}

impl Settings {
    /// The settings in `file`; the defaults for a missing, unreadable or newer one. A field that
    /// is missing or of the wrong kind has its default, and the others stay.
    pub fn load(file: &Path) -> Settings {
        let value = fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(|v| v.get("version").and_then(Value::as_u64) == Some(u64::from(VERSION)));
        let Some(value) = value else {
            return Settings::default();
        };
        let flag =
            |at: &str, usual: bool| value.pointer(at).and_then(Value::as_bool).unwrap_or(usual);
        let folder = |at: &str| {
            let text = value.pointer(at).and_then(Value::as_str);
            text.filter(|t| !t.is_empty()).map(PathBuf::from)
        };
        let usual = Settings::default();
        let path_tracing = flag("/path_tracing", usual.path_tracing);
        Settings {
            check_for_updates: flag("/check_for_updates", usual.check_for_updates),
            folders: SavedFolders {
                game: folder("/folders/game"),
                worlds: folder("/folders/worlds"),
                java: folder("/folders/java"),
                renders: folder("/folders/renders"),
                screenshots: folder("/folders/screenshots"),
                scenes: folder("/folders/scenes"),
            },
            map: MapSwitches {
                shading: flag("/map/shading", usual.map.shading),
                water_depth: flag("/map/water_depth", usual.map.water_depth),
                chunk_grid: flag("/map/chunk_grid", usual.map.chunk_grid),
                places: flag("/map/places", usual.map.places),
            },
            isometric: IsoSwitches {
                shading: flag("/isometric/shading", usual.isometric.shading),
                look: match value.pointer("/isometric/look").and_then(Value::as_str) {
                    Some("preview") => IsoLook::Preview,
                    Some("fancy") => IsoLook::Fancy,
                    Some("path") => IsoLook::Path,
                    Some("vibrant") => IsoLook::Vibrant,
                    // Before 1.3.0 one switch told it for this view and 3D.
                    _ if path_tracing => IsoLook::Path,
                    _ => IsoLook::Preview,
                },
            },
            path_tracing,
            render: RenderSwitches {
                remove_noise: flag("/render/remove_noise", usual.render.remove_noise),
                file: match value.pointer("/render/file").and_then(Value::as_str) {
                    Some("png16") => RenderFile::Png16,
                    Some("exr") => RenderFile::Exr,
                    _ => RenderFile::Png,
                },
            },
            window: WindowChoices {
                worlds: match value.pointer("/window/worlds").and_then(Value::as_str) {
                    Some("java") => WorldsTab::Java,
                    Some("bedrock") => WorldsTab::Bedrock,
                    _ => WorldsTab::All,
                },
            },
        }
    }

    /// Writes the settings to `file` through a temporary file, making its folder.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        // A path that is no text cannot be written; it is then not remembered.
        let text = |folder: &Option<PathBuf>| folder.clone().filter(|f| f.to_str().is_some());
        let folders = &self.folders;
        let written = Settings {
            folders: SavedFolders {
                game: text(&folders.game),
                worlds: text(&folders.worlds),
                java: text(&folders.java),
                renders: text(&folders.renders),
                screenshots: text(&folders.screenshots),
                scenes: text(&folders.scenes),
            },
            ..self.clone()
        };
        let stored = Stored {
            version: VERSION,
            settings: &written,
        };
        let text = serde_json::to_vec_pretty(&stored)?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut part = OsString::from(file);
        part.push(format!(".{}.part", std::process::id()));
        let written = fs::write(&part, text).and_then(|()| fs::rename(&part, file));
        if written.is_err() {
            // Best effort; the write's error is the one to tell.
            let _ = fs::remove_file(&part);
        }
        written
    }
}

/// Where the user's settings file is, or `None` when the needed variable is not set.
pub fn settings_path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let folder = if cfg!(windows) {
        PathBuf::from(var("LOCALAPPDATA")?).join("Lumlith")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?)
            .join("Library")
            .join("Application Support")
            .join("Lumlith")
    } else {
        match var("XDG_CONFIG_HOME") {
            Some(config) => PathBuf::from(config).join("lumlith"),
            None => PathBuf::from(var("HOME")?).join(".config").join("lumlith"),
        }
    };
    Some(folder.join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let name = format!("lumlith-settings-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn written_and_read_again() {
        let temp = Temp::new("round");
        let file = temp.0.join("new").join("settings.json");
        let other = Settings {
            check_for_updates: false,
            folders: SavedFolders {
                game: Some(temp.0.join("game")),
                worlds: Some(temp.0.join("worlds")),
                java: Some(temp.0.join("java")),
                renders: Some(temp.0.join("renders")),
                screenshots: Some(temp.0.join("shots")),
                scenes: Some(temp.0.join("scenes")),
            },
            map: MapSwitches {
                shading: false,
                water_depth: false,
                chunk_grid: true,
                places: false,
            },
            isometric: IsoSwitches {
                shading: false,
                look: IsoLook::Path,
            },
            path_tracing: true,
            render: RenderSwitches {
                remove_noise: false,
                file: RenderFile::Exr,
            },
            window: WindowChoices {
                worlds: WorldsTab::Java,
            },
        };
        // The second write replaces the first.
        for settings in [other, Settings::default()] {
            settings.save(&file).unwrap();
            assert_eq!(Settings::load(&file), settings);
        }
        let left = fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "no temporary file stays");
    }

    #[test]
    fn the_form_of_a_first_start() {
        let temp = Temp::new("form");
        let file = temp.0.join("settings.json");
        Settings::default().save(&file).unwrap();
        let expected = r#"{
  "version": 1,
  "check_for_updates": true,
  "folders": {
    "game": null,
    "worlds": null,
    "java": null,
    "renders": null,
    "screenshots": null,
    "scenes": null
  },
  "map": {
    "shading": true,
    "water_depth": true,
    "chunk_grid": false,
    "places": true
  },
  "isometric": {
    "shading": true,
    "look": "preview"
  },
  "path_tracing": false,
  "render": {
    "remove_noise": true
  },
  "window": {
    "worlds": "all"
  }
}"#;
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);
    }

    #[test]
    fn the_file_of_1_0_2_is_read_whole() {
        let temp = Temp::new("1-0-2");
        let file = temp.0.join("settings.json");
        // As 1.0.2 writes it, with every value other than the usual one.
        let old = r#"{
  "version": 1,
  "check_for_updates": false,
  "folders": {
    "game": "game",
    "worlds": "worlds",
    "renders": "renders",
    "screenshots": "shots",
    "scenes": "scenes"
  },
  "map": {
    "shading": false,
    "water_depth": false,
    "chunk_grid": true
  },
  "isometric": {
    "shading": false
  },
  "path_tracing": true,
  "render": {
    "remove_noise": false,
    "save_scene_file": true
  }
}"#;
        fs::write(&file, old).unwrap();
        let kept = Settings::load(&file);
        let want = Settings {
            check_for_updates: false,
            folders: SavedFolders {
                game: Some("game".into()),
                worlds: Some("worlds".into()),
                java: None,
                renders: Some("renders".into()),
                screenshots: Some("shots".into()),
                scenes: Some("scenes".into()),
            },
            map: MapSwitches {
                shading: false,
                water_depth: false,
                chunk_grid: true,
                places: true,
            },
            isometric: IsoSwitches {
                shading: false,
                look: IsoLook::Path,
            },
            path_tracing: true,
            render: RenderSwitches {
                remove_noise: false,
                file: RenderFile::Png,
            },
            window: WindowChoices::default(),
        };
        assert_eq!(kept, want);
        kept.save(&file).unwrap();
        let written = fs::read_to_string(&file).unwrap();
        assert!(!written.contains("save_scene_file"));
        assert_eq!(Settings::load(&file), want);
    }

    #[test]
    fn defaults_for_what_cannot_be_used() {
        let temp = Temp::new("broken");
        let file = temp.0.join("settings.json");
        assert_eq!(Settings::load(&file), Settings::default());
        for text in [
            "",
            "{",
            "[]",
            r#"{"path_tracing": true}"#,
            r#"{"lumlith_settings": 1, "path_tracing": true}"#,
            r#"{"version": 2, "path_tracing": true}"#,
            r#"{"version": 1, "path_tracing": "yes"}"#,
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(Settings::load(&file), Settings::default(), "{text}");
        }
        let text = r#"{"version": 1, "folders": {"game": 3, "worlds": "w"}, "map": 1,
            "render": {"remove_noise": "no", "save_scene_file": true}, "colour": 3,
            "path_tracing": true}"#;
        fs::write(&file, text).unwrap();
        let mut kept = Settings {
            path_tracing: true,
            ..Settings::default()
        };
        kept.isometric.look = IsoLook::Path;
        kept.folders.worlds = Some(PathBuf::from("w"));
        assert_eq!(Settings::load(&file), kept);
    }

    #[test]
    fn the_isometric_look_is_told_by_the_old_switch_where_it_is_not_said() {
        let temp = Temp::new("iso-look");
        let file = temp.0.join("settings.json");
        let look = |rest: &str| {
            fs::write(&file, format!(r#"{{"version": 1{rest}}}"#)).unwrap();
            Settings::load(&file).isometric.look
        };
        assert_eq!(look(""), IsoLook::Preview);
        assert_eq!(look(r#", "path_tracing": true"#), IsoLook::Path);
        let unknown = r#", "path_tracing": true, "isometric": {"look": "later"}"#;
        assert_eq!(look(unknown), IsoLook::Path);
        let said = r#", "path_tracing": true, "isometric": {"look": "preview"}"#;
        assert_eq!(look(said), IsoLook::Preview);
        assert_eq!(look(r#", "isometric": {"look": "fancy"}"#), IsoLook::Fancy);
        assert_eq!(look(r#", "isometric": {"look": "path"}"#), IsoLook::Path);
        let vibrant = r#", "isometric": {"look": "vibrant"}"#;
        assert_eq!(look(vibrant), IsoLook::Vibrant);
    }

    #[test]
    fn the_chunk_grid_is_off_unless_it_was_kept_on() {
        let temp = Temp::new("grid");
        let file = temp.0.join("settings.json");
        for (map, on) in [
            (r#"{"shading": false}"#, false),
            (r#"{"chunk_grid": "yes"}"#, false),
            (r#"{"chunk_grid": true}"#, true),
        ] {
            fs::write(&file, format!(r#"{{"version": 1, "map": {map}}}"#)).unwrap();
            let kept = Settings::load(&file);
            assert_eq!(kept.map.chunk_grid, on, "{map}");
            kept.save(&file).unwrap();
            assert_eq!(Settings::load(&file), kept);
        }
    }

    #[test]
    fn places_are_on_unless_they_were_kept_off() {
        let temp = Temp::new("places");
        let file = temp.0.join("settings.json");
        for (map, on) in [
            (r#"{"shading": false}"#, true),
            (r#"{"places": false}"#, false),
            (r#"{"places": true}"#, true),
        ] {
            fs::write(&file, format!(r#"{{"version": 1, "map": {map}}}"#)).unwrap();
            let kept = Settings::load(&file);
            assert_eq!(kept.map.places, on, "{map}");
            kept.save(&file).unwrap();
            assert_eq!(Settings::load(&file), kept);
        }
    }

    #[test]
    fn the_tab_of_the_first_screen_is_kept() {
        let temp = Temp::new("tab");
        let file = temp.0.join("settings.json");
        for (window, tab) in [
            (r#"{}"#, WorldsTab::All),
            (r#"{"worlds": "java"}"#, WorldsTab::Java),
            (r#"{"worlds": "bedrock"}"#, WorldsTab::Bedrock),
            (r#"{"worlds": "education"}"#, WorldsTab::All),
            (r#"{"worlds": 2}"#, WorldsTab::All),
        ] {
            let text = format!(r#"{{"version": 1, "window": {window}}}"#);
            fs::write(&file, text).unwrap();
            let kept = Settings::load(&file);
            assert_eq!(kept.window.worlds, tab, "{window}");
            kept.save(&file).unwrap();
            assert_eq!(Settings::load(&file), kept);
        }
    }

    #[test]
    fn the_kind_of_file_is_kept() {
        let temp = Temp::new("kind");
        let file = temp.0.join("settings.json");
        for (render, kind) in [
            (r#"{}"#, RenderFile::Png),
            (r#"{"file": "png16"}"#, RenderFile::Png16),
            (r#"{"file": "exr"}"#, RenderFile::Exr),
            (r#"{"file": "tiff"}"#, RenderFile::Png),
            (r#"{"file": 16}"#, RenderFile::Png),
        ] {
            let text = format!(r#"{{"version": 1, "render": {render}}}"#);
            fs::write(&file, text).unwrap();
            let kept = Settings::load(&file);
            assert_eq!(kept.render.file, kind, "{render}");
            kept.save(&file).unwrap();
            assert_eq!(Settings::load(&file), kept);
        }
    }

    #[test]
    fn the_users_file_is_in_a_folder_of_its_own() {
        // No path is printed: it holds the user's name.
        let ends = settings_path().is_none_or(|p| {
            p.ends_with("Lumlith/settings.json") || p.ends_with("lumlith/settings.json")
        });
        assert!(ends);
    }
}
