//! Where files are saved, whether a render writes its scene file and whether the window looks
//! for a newer version, remembered from one start to the next.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use eframe::egui;
use project::Settings;

use crate::ask_path::AskPath;

/// The choices of this run and the file that keeps them.
#[derive(Default)]
pub struct Saving {
    folder: Option<PathBuf>,
    /// What the file holds: `--scenes-dir` is not part of it.
    kept: Settings,
    /// The settings file; `None` keeps nothing.
    file: Option<PathBuf>,
    ask: AskPath,
    /// The folder field was clicked in this frame.
    wanted: bool,
}

impl Saving {
    /// The folder is `option`, else the one remembered in `file`, else `usual`.
    pub fn new(
        option: Option<PathBuf>,
        usual: Option<PathBuf>,
        file: Option<PathBuf>,
        scripted: bool,
    ) -> Saving {
        let kept = file.as_deref().map(Settings::load).unwrap_or_default();
        Saving {
            folder: option.or_else(|| kept.folder.clone()).or(usual),
            kept,
            file,
            ask: AskPath::new(scripted),
            wanted: false,
        }
    }

    /// The folder to save in, if there is one.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Whether a render writes its scene file too.
    pub fn scene_file(&self) -> bool {
        self.kept.scene_file.unwrap_or(false)
    }

    /// Turns the scene file of renders on or off.
    pub fn set_scene_file(&mut self, on: bool) {
        self.kept.scene_file = Some(on);
        self.store();
    }

    /// Whether the window looks for a newer version when it starts; on at first.
    pub fn updates(&self) -> bool {
        self.kept.updates.unwrap_or(true)
    }

    /// Turns the look for a newer version on or off.
    pub fn set_updates(&mut self, on: bool) {
        self.kept.updates = Some(on);
        self.store();
    }

    /// Asks for another folder at the end of the frame.
    pub fn want_folder(&mut self) {
        self.wanted = true;
    }

    /// Opens the system's window if a folder is wanted.
    pub fn open(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        if std::mem::take(&mut self.wanted) {
            self.ask.folder(frame, self.folder.as_deref(), ctx);
        }
    }

    /// Sets what a script answers the next time.
    pub fn answer_next(&mut self, answer: Option<PathBuf>) {
        self.ask.answer_next(answer);
    }

    /// A second questioner, for files, which a script answers as it does this one.
    pub fn ask_beside(&self) -> AskPath {
        self.ask.beside()
    }

    /// Takes over a folder that was chosen.
    pub fn poll(&mut self) {
        if let Some(folder) = self.ask.answer() {
            self.choose(folder);
        }
    }

    fn choose(&mut self, folder: PathBuf) {
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        self.kept.folder = Some(folder.clone());
        self.folder = Some(folder);
        self.store();
    }

    /// Writes the settings file. It is a few bytes, which no frame feels.
    fn store(&self) {
        if let Some(file) = &self.file
            && let Err(e) = self.kept.save(file)
        {
            let _ = writeln!(std::io::stderr(), "the settings were not saved: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_folder_wins_and_what_is_remembered() {
        let name = format!("lumlith-gui-saving-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("settings.json");
        let path = |p: &str| Some(PathBuf::from(p));
        let new = |option| Saving::new(option, path("usual"), Some(file.clone()), true);

        let mut saving = new(None);
        assert_eq!(saving.folder(), Some(Path::new("usual")));
        assert!(!saving.scene_file());
        assert!(!file.exists(), "nothing is written before a change");
        saving.choose(dir.join("chosen"));
        let chosen = new(None);
        assert_eq!(chosen.folder(), Some(dir.join("chosen").as_path()));

        // The option wins for its run and is not remembered, also when the switch is.
        let mut saving = new(path("option"));
        assert_eq!(saving.folder(), Some(Path::new("option")));
        saving.set_scene_file(true);
        let next = new(None);
        assert_eq!(next.folder(), Some(dir.join("chosen").as_path()));
        assert!(next.scene_file());

        // The look for updates is on until turned off.
        let mut saving = new(None);
        assert!(saving.updates());
        saving.set_updates(false);
        assert!(!new(None).updates());

        // Without a file nothing is read or kept.
        let mut saving = Saving::new(None, path("usual"), None, true);
        assert!(!saving.scene_file());
        saving.set_scene_file(false);
        assert!(new(None).scene_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
