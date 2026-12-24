//! What the program remembers from one start to the next, in a small JSON file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

/// The version of the file's layout.
const VERSION: u32 = 1;

/// The remembered choices; one that was never made is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The folder renders are saved in.
    pub folder: Option<PathBuf>,
    /// The folder a screenshot was last saved in.
    pub screenshot_folder: Option<PathBuf>,
    /// The folder a scene was last saved in.
    pub scene_folder: Option<PathBuf>,
    /// Whether a render writes its scene file too.
    pub scene_file: Option<bool>,
    /// Whether the window looks for a newer version when it starts.
    pub updates: Option<bool>,
    /// The folder the user chose for the game.
    pub game_folder: Option<PathBuf>,
    /// The folder the user chose for further worlds.
    pub worlds_folder: Option<PathBuf>,
    /// The map's "Shading" switch.
    pub shading: Option<bool>,
    /// The map's "Water depth" switch.
    pub water_depth: Option<bool>,
    /// The isometric view's "Shading" switch.
    pub iso_shading: Option<bool>,
    /// The path tracing switch of the isometric view and 3D.
    pub path_tracing: Option<bool>,
    /// The "Clouds" switch of 3D.
    pub clouds: Option<bool>,
    /// The "Remove noise" switch of 3D.
    pub remove_noise: Option<bool>,
    /// The width and height of a render.
    pub size: Option<[u32; 2]>,
    /// The samples per pixel of a render.
    pub samples: Option<u32>,
}

/// The file as it is written; fields it does not know are passed over.
#[derive(Serialize, Deserialize)]
struct Stored {
    lumlith_settings: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screenshot_folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scene_folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scene_file: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updates: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    game_folder: Option<PathBuf>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    worlds_folder: Option<PathBuf>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    shading: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    water_depth: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    iso_shading: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    path_tracing: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    clouds: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    remove_noise: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<[u32; 2]>,
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    samples: Option<u32>,
}

/// A value of the wrong kind is passed over, and the others stay.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).ok())
}

impl Settings {
    /// The settings in `file`; the defaults for a missing, unreadable or newer one.
    pub fn load(file: &Path) -> Settings {
        let stored = fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
            .filter(|stored| stored.lumlith_settings == VERSION);
        let named = |folder: Option<PathBuf>| folder.filter(|f| !f.as_os_str().is_empty());
        stored.map_or_else(Settings::default, |stored| Settings {
            folder: named(stored.folder),
            screenshot_folder: named(stored.screenshot_folder),
            scene_folder: named(stored.scene_folder),
            scene_file: stored.scene_file,
            updates: stored.updates,
            game_folder: named(stored.game_folder),
            worlds_folder: named(stored.worlds_folder),
            shading: stored.shading,
            water_depth: stored.water_depth,
            iso_shading: stored.iso_shading,
            path_tracing: stored.path_tracing,
            clouds: stored.clouds,
            remove_noise: stored.remove_noise,
            size: stored.size,
            samples: stored.samples,
        })
    }

    /// Writes the settings to `file` through a temporary file, making its folder.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        // A path that is no text cannot be written; it is then not remembered.
        let text = |folder: &Option<PathBuf>| folder.clone().filter(|f| f.to_str().is_some());
        let stored = Stored {
            lumlith_settings: VERSION,
            folder: text(&self.folder),
            screenshot_folder: text(&self.screenshot_folder),
            scene_folder: text(&self.scene_folder),
            scene_file: self.scene_file,
            updates: self.updates,
            game_folder: text(&self.game_folder),
            worlds_folder: text(&self.worlds_folder),
            shading: self.shading,
            water_depth: self.water_depth,
            iso_shading: self.iso_shading,
            path_tracing: self.path_tracing,
            clouds: self.clouds,
            remove_noise: self.remove_noise,
            size: self.size,
            samples: self.samples,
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
        for settings in [
            Settings {
                folder: Some(temp.0.join("renders")),
                screenshot_folder: Some(temp.0.join("shots")),
                scene_folder: Some(temp.0.join("scenes")),
                scene_file: Some(true),
                updates: Some(false),
                game_folder: Some(temp.0.join("game")),
                worlds_folder: Some(temp.0.join("worlds")),
                shading: Some(false),
                water_depth: Some(false),
                iso_shading: Some(false),
                path_tracing: Some(true),
                clouds: Some(false),
                remove_noise: Some(false),
                size: Some([800, 600]),
                samples: Some(300),
            },
            // The second write replaces the first.
            Settings {
                folder: None,
                screenshot_folder: None,
                scene_folder: None,
                scene_file: Some(false),
                updates: None,
                ..Settings::default()
            },
            Settings::default(),
        ] {
            settings.save(&file).unwrap();
            assert_eq!(Settings::load(&file), settings);
        }
        let left = fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "no temporary file stays");
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("\"lumlith_settings\": 1")
        );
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
            r#"{"scene_file": true}"#,
            r#"{"lumlith_settings": 2, "scene_file": true}"#,
            r#"{"lumlith_settings": 1, "scene_file": "yes"}"#,
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(Settings::load(&file), Settings::default(), "{text}");
        }
        let text = r#"{"lumlith_settings": 1, "game_folder": 3, "size": [1], "samples": -1,
            "clouds": "no", "shading": false, "scene_file": true}"#;
        fs::write(&file, text).unwrap();
        let kept = Settings {
            scene_file: Some(true),
            shading: Some(false),
            ..Settings::default()
        };
        assert_eq!(Settings::load(&file), kept);
        let text = r#"{"lumlith_settings": 1, "scene_file": true, "colour": 3}"#;
        fs::write(&file, text).unwrap();
        assert_eq!(Settings::load(&file).scene_file, Some(true));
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
