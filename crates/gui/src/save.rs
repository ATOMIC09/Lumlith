//! Saving the scene of the render box to a file.

use std::path::{Component, Path, PathBuf};

use eframe::egui::Color32;
use project::{SceneFile, scene_file_name};

use crate::dates::file_time_now;
use crate::theme;

/// Said when there is no folder to save in.
pub const NO_FOLDER: &str = "The scene could not be saved. No documents folder was found.";

/// What became of the last save.
pub struct Saved {
    scene: SceneFile,
    /// The file written, or why none was.
    file: Result<PathBuf, String>,
}

impl Saved {
    /// Whether it was `scene` that was saved.
    pub fn is_of(&self, scene: &SceneFile) -> bool {
        self.scene == *scene
    }

    /// The file written, if one was.
    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref().ok()
    }

    /// What the top bar says, and in which colour.
    pub fn note(&self) -> (String, Color32) {
        match &self.file {
            Ok(file) => note(Ok(file)),
            Err(reason) if reason == NO_FOLDER => note(Err(reason)),
            Err(reason) => note(Err(&format!("The scene could not be saved. {reason}"))),
        }
    }
}

/// What the top bar says of a file written, or of why none was, and in which colour.
pub fn note(file: Result<&Path, &str>) -> (String, Color32) {
    match file {
        Ok(file) => (saved_text(file), theme::QUIET),
        Err(text) => (text.to_string(), theme::TEXT),
    }
}

/// Saves the scene of a box of the world named `world_name`, in `dir`.
pub fn save(dir: Option<&Path>, world_name: &str, scene: SceneFile) -> Saved {
    let file_name = scene_file_name(world_name, &file_time_now());
    let file = dir.ok_or_else(|| NO_FOLDER.to_string()).and_then(|dir| {
        let path = free_path(dir, &file_name);
        scene.save(&path).map_err(|e| e.to_string())?;
        Ok(std::path::absolute(&path).unwrap_or(path))
    });
    Saved { scene, file }
}

/// `dir/name`, or with ` 2`, ` 3` and so on before the extension where that exists.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut path = dir.join(name);
    let mut n = 1;
    // A link without a target counts too: it is not to be replaced.
    while path.symlink_metadata().is_ok() {
        n += 1;
        path = dir.join(format!("{stem} {n}.{extension}"));
    }
    path
}

/// Names the last two parts of the folder of `file`.
fn saved_text(file: &Path) -> String {
    let folder = file.parent().unwrap_or(file);
    let parts: Vec<Component> = folder
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    let last: PathBuf = parts[parts.len().saturating_sub(2)..].iter().collect();
    format!("Saved in {}", last.display())
}

#[cfg(test)]
mod tests {
    use project::SceneBox;
    use world::Dimension;

    use super::*;

    fn scene(world: &str, dim: Dimension) -> SceneFile {
        SceneFile::for_box(world.to_string(), dim, BOUNDS)
    }

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let name = format!("chunkray-gui-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const BOUNDS: SceneBox = SceneBox {
        min: [0, -8, 0],
        max: [16, 70, 32],
    };

    #[test]
    fn an_existing_file_is_never_taken() {
        let temp = Temp::new("free");
        let free = || free_path(&temp.0, "w t.json");
        for name in ["w t.json", "w t 2.json", "w t 3.json"] {
            assert_eq!(free(), temp.0.join(name));
            std::fs::write(free(), "x").unwrap();
        }
    }

    #[test]
    fn saves_the_box_and_says_where() {
        let temp = Temp::new("save");
        let dir = temp.0.join("Documents").join("ChunkRay");
        let dim = Dimension::Nether;
        let saved = save(Some(&dir), "My World", scene("some/world", dim));
        let path = saved.path().unwrap();
        assert!(path.is_absolute() && path.parent() == Some(&dir));
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("My World 2") && name.ends_with(".json"));
        let read = SceneFile::load(path).unwrap();
        assert_eq!((read.world.as_str(), read.dimension), ("some/world", dim));
        assert_eq!(read.bounds, BOUNDS);
        let folder = Path::new("Documents").join("ChunkRay");
        let text = format!("Saved in {}", folder.display());
        assert_eq!(saved.note(), (text, theme::QUIET));
        assert!(saved.is_of(&scene("some/world", dim)));
        assert!(!saved.is_of(&scene("some/world", Dimension::End)));
        // A camera that moved since is not what the file holds.
        let mut moved = scene("some/world", dim);
        moved.camera.yaw += 1.0;
        assert!(!saved.is_of(&moved));
    }

    #[test]
    fn a_failure_says_why() {
        let temp = Temp::new("unsaved");
        // A file where the folder should be.
        let dir = temp.0.join("taken");
        std::fs::write(&dir, "x").unwrap();
        let saved = save(Some(&dir), "w", scene("w", Dimension::Overworld));
        let (text, colour) = saved.note();
        assert!(text.starts_with("The scene could not be saved. "), "{text}");
        assert!(saved.path().is_none() && colour == theme::TEXT);
        let nowhere = save(None, "w", scene("w", Dimension::Overworld));
        assert_eq!(
            nowhere.note().0,
            "The scene could not be saved. No documents folder was found."
        );
    }
}
