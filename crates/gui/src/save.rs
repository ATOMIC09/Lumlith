//! Saving the scene of the render box to a file.

use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use eframe::egui::Color32;
use project::SceneFile;

use crate::box_settings::as_drawn;
use crate::theme;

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

    /// The scene that was to be saved.
    pub fn scene(&self) -> &SceneFile {
        &self.scene
    }

    /// The file written, if one was.
    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref().ok()
    }

    /// What the top bar says of a save that failed, and in which colour; "Save" itself says
    /// that one worked.
    pub fn note(&self) -> Option<(String, Color32)> {
        let reason = self.file.as_ref().err()?;
        Some(note(Err(&format!(
            "The scene could not be saved. {reason}"
        ))))
    }
}

/// What the top bar says of a file written, or of why none was, and in which colour.
pub fn note(file: Result<&Path, &str>) -> (String, Color32) {
    match file {
        Ok(file) => (saved_text(file), theme::QUIET),
        Err(text) => (text.to_string(), theme::TEXT),
    }
}

/// Saves `scene` at the path chosen.
pub fn save(chosen: &Path, scene: SceneFile) -> Saved {
    // `Saved` keeps the scene as the window holds it, which is what it is compared with.
    let file = as_drawn(scene.clone())
        .to_text()
        .map_err(|e| e.to_string())
        .and_then(|text| write_chosen(chosen, "json", text.as_bytes()).map_err(|e| e.to_string()));
    Saved { scene, file }
}

/// Writes `bytes` to the path chosen in the "Save as" window and returns the file written. With
/// the ending `ending` the window has asked before replacing, so the file is replaced, whole or
/// not at all. Otherwise the ending is added, and a name nobody was asked about is not taken
/// from a file.
pub fn write_chosen(chosen: &Path, ending: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let chosen = std::path::absolute(chosen)?;
    let (Some(dir), Some(name)) = (chosen.parent(), chosen.file_name()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let mut name = name.to_string_lossy().into_owned();
    let has = chosen
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ending));
    if !has {
        name = format!("{name}.{ending}");
        return write_new(dir, &name, bytes);
    }
    let part = write_new(dir, &format!("{name}.part"), bytes)?;
    if let Err(e) = std::fs::rename(&part, &chosen) {
        // Best effort; the first failure is the one to tell.
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(chosen)
}

/// Writes `bytes` to a new file `name` in `dir`, or a numbered one: never over a file.
fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    loop {
        let path = free_path(dir, name);
        let new = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        let mut file = match new {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            // Half a file is of no use; the write's error is the one to tell.
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        return Ok(path);
    }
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
            let name = format!("lumlith-gui-{tag}-{}", std::process::id());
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
    fn saves_the_box() {
        let temp = Temp::new("save");
        let dir = temp.0.join("Documents").join("Lumlith");
        let dim = Dimension::Nether;
        let chosen = dir.join("My scene.json");
        let saved = save(&chosen, scene("some/world", dim));
        assert_eq!(saved.path(), Some(chosen.as_path()));
        let read = SceneFile::load(&chosen).unwrap();
        assert_eq!((read.world.as_str(), read.dimension), ("some/world", dim));
        assert_eq!(read.bounds, BOUNDS);
        assert_eq!(saved.note(), None);
        let folder = Path::new("Documents").join("Lumlith");
        let text = format!("Saved in {}", folder.display());
        assert_eq!(note(Ok(&chosen)), (text, theme::QUIET));
        assert!(saved.is_of(&scene("some/world", dim)));
        assert!(!saved.is_of(&scene("some/world", Dimension::End)));
        // A camera that moved since is not what the file holds.
        let mut moved = scene("some/world", dim);
        moved.camera.yaw += 1.0;
        assert!(!saved.is_of(&moved));
    }

    #[test]
    fn what_was_asked_about_is_replaced_and_nothing_else() {
        let temp = Temp::new("replace");
        let dir = temp.0.as_path();
        let write = |name: &str, text: &str| {
            let path = write_chosen(&dir.join(name), "png", text.as_bytes()).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(path).unwrap())
        };
        let is = |name: &str, text: &str| (name.to_string(), text.to_string());
        assert_eq!(write("a.png", "1"), is("a.png", "1"));
        assert_eq!(write("a.png", "2"), is("a.png", "2"));
        assert_eq!(write("A.PNG", "3").1, "3");
        // The ending is added, and then an existing file stays.
        assert_eq!(write("b", "4"), is("b.png", "4"));
        assert_eq!(write("b", "5"), is("b 2.png", "5"));
        assert_eq!(write("c.jpg", "6"), is("c.jpg.png", "6"));
        let left = std::fs::read_dir(dir).unwrap().count();
        assert_eq!(left, 4, "no temporary file stays");
        // A folder in the way: nothing is replaced, nothing is left.
        std::fs::create_dir(dir.join("d.png")).unwrap();
        assert!(write_chosen(&dir.join("d.png"), "png", b"7").is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 5);
    }

    #[test]
    fn a_failure_says_why() {
        let temp = Temp::new("unsaved");
        // A file where the folder should be.
        let dir = temp.0.join("taken");
        std::fs::write(&dir, "x").unwrap();
        let saved = save(&dir.join("w.json"), scene("w", Dimension::Overworld));
        let (text, colour) = saved.note().unwrap();
        assert!(text.starts_with("The scene could not be saved. "), "{text}");
        assert!(saved.path().is_none() && colour == theme::TEXT);
    }
}
