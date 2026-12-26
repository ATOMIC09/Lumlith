//! The worlds of a `.mcworld` or `.zip` file: reading them off the window's thread, and what the
//! window keeps of their list.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;
use project::{Error, FileWorlds, Places};

use crate::opening::{Job, World};
use crate::scan::{Item, items};
use crate::wall::WallView;

/// Whether a dropped or given path is a file of worlds.
pub fn is_world_file(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str());
    let known = |e: &str| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("mcworld");
    ending.is_some_and(known) && path.is_file()
}

/// The list of a file's worlds on screen.
pub struct FileList {
    /// The file's name, for the top bar.
    pub name: String,
    /// Its worlds, as tiles.
    pub items: Vec<Item>,
    /// Where the list was left.
    pub wall: WallView,
    /// The scene has been asked about for this list, and nothing of it was opened since.
    pub agreed: bool,
    /// The small files the tiles show; deleted with the list.
    _worlds: FileWorlds,
}

impl FileList {
    /// The list of `worlds`, from the file of this name.
    pub fn new(name: String, worlds: FileWorlds) -> FileList {
        FileList {
            name,
            items: items(worlds.worlds().to_vec()),
            wall: WallView::listed(),
            agreed: true,
            _worlds: worlds,
        }
    }
}

/// What a worker hands over for a file that was read: the opening it was for, the file's name and
/// its worlds.
pub type Listed = (Job<Arc<World>>, String, FileWorlds);

/// Reads the worlds of `file` on a worker. A file that cannot be read ends `job` with the reason.
pub fn read(
    places: Places,
    file: PathBuf,
    job: Job<Arc<World>>,
    ctx: egui::Context,
) -> Receiver<Listed> {
    let (send, listed) = channel();
    std::thread::spawn(move || {
        // In full, as a scene file has to name it from any folder.
        let file = std::path::absolute(&file).unwrap_or(file);
        match places.folders.worlds_in_file(&file) {
            // Nobody listens once something else is being opened.
            Ok(worlds) => {
                let _ = send.send((job, file_name(&file), worlds));
            }
            Err(e) => job.done(Err(refused(&e, &file))),
        }
        ctx.request_repaint();
    });
    listed
}

fn file_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    name.to_string_lossy().into_owned()
}

/// `text` with the file's name in place of its path, which would fill a tile.
pub fn without_path(text: &str, file: &Path) -> String {
    text.replace(file.to_string_lossy().as_ref(), &file_name(file))
}

/// What the drop tile says of a file whose worlds cannot be listed.
fn refused(error: &Error, file: &Path) -> String {
    let text = without_path(&error.to_string(), file);
    match (error, text.split_once(": ")) {
        // The rest is the unpacker's own.
        (Error::Damaged(_), Some((short, _))) => short.to_string(),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opening::{Screen, Tile};

    #[test]
    fn files_of_worlds_are_known_by_their_ending_in_any_case() {
        let dir = std::env::temp_dir().join(format!("lumlith-gui-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.zip")).unwrap();
        for name in ["a.zip", "b.McWorld", "c.json"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        assert!(is_world_file(&dir.join("a.zip")));
        assert!(is_world_file(&dir.join("b.McWorld")));
        assert!(!is_world_file(&dir.join("c.json")));
        assert!(!is_world_file(&dir.join("folder.zip")));
        assert!(!is_world_file(&dir.join("gone.zip")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_ends_on_the_drop_tile_without_its_path() {
        let dir = std::env::temp_dir().join(format!("lumlith-gui-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("broken.zip");
        std::fs::write(&file, b"no archive").unwrap();
        let places = Places::from(project::Folders {
            snapshot_dir: Some(dir.join("unpacked")),
            ..project::Folders::default()
        });
        let mut screen = Screen::Wall;
        let job = screen.begin(Tile::Drop).unwrap();
        let listed = read(places, file, job, egui::Context::default());
        // The worker hands nothing over, and ends the opening.
        assert!(listed.recv().is_err());
        screen.poll();
        assert!(
            matches!(&screen, Screen::Failed { tile: Tile::Drop, message }
            if message == "broken.zip is damaged or not a zip file")
        );
        project::finish_removals();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
