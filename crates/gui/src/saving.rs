//! What is remembered from one start to the next: where files are saved, the chosen folders and
//! the switches; and the questions for where to save one file.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use eframe::egui;
use project::Settings;

use crate::ask_path::{AskPath, Reply, SaveAs};
use crate::box_settings::BoxSettings;
use crate::choose::Which;
use crate::output_fields::{takes_samples, takes_size};

/// The two files whose place is asked for each time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What is on screen, as a PNG.
    Screenshot,
    /// The settings of a render.
    Scene,
}

impl Kind {
    /// The window's title and the one type of file it offers.
    fn window(self) -> (&'static str, (&'static str, &'static str)) {
        match self {
            Kind::Screenshot => ("Save screenshot", ("PNG picture", "png")),
            Kind::Scene => ("Save scene", ("Scene file", "json")),
        }
    }
}

/// The switches that are one setting for the whole program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    /// The map's "Shading".
    pub shading: bool,
    /// The map's "Water depth".
    pub water_depth: bool,
    /// The isometric view's "Shading".
    pub iso_shading: bool,
    /// Path tracing, in the isometric view and 3D.
    pub path_tracing: bool,
}

/// Saves what it holds at the path chosen.
pub type Write = Box<dyn FnOnce(PathBuf) + Send>;

/// A file on its way to be saved.
struct Save {
    kind: Kind,
    /// The name filled in.
    name: String,
    write: Write,
    /// The folder made for the window to open in.
    made: Option<PathBuf>,
}

/// The choices of this run and the file that keeps them.
#[derive(Default)]
pub struct Saving {
    folder: Option<PathBuf>,
    /// Where the screenshot and the scene were last saved.
    screenshot: Option<PathBuf>,
    scene: Option<PathBuf>,
    /// `--scenes-dir`, else the usual folder: made when a window is to open in it.
    first: Option<PathBuf>,
    /// The run has no `--scenes-dir`, so where the two were saved is remembered.
    remember: bool,
    /// A file to ask for at the end of the frame.
    save_wanted: Option<Save>,
    /// The file whose window is open.
    save_open: Option<Save>,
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
        let remember = option.is_none();
        let first = option.clone().or_else(|| usual.clone());
        let last = |folder: &Option<PathBuf>| {
            let folder = folder.clone().filter(|_| remember);
            folder.or_else(|| first.clone())
        };
        Saving {
            screenshot: last(&kept.screenshot_folder),
            scene: last(&kept.scene_folder),
            first: first.clone(),
            remember,
            save_wanted: None,
            save_open: None,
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

    /// The folder the user chose for the game or the worlds.
    pub fn chosen(&self, which: Which) -> Option<&Path> {
        match which {
            Which::Game => self.kept.game_folder.as_deref(),
            Which::Worlds => self.kept.worlds_folder.as_deref(),
        }
    }

    /// Keeps the folder chosen for the game or the worlds; `None` for automatic.
    pub fn set_chosen(&mut self, which: Which, folder: Option<PathBuf>) {
        match which {
            Which::Game => self.kept.game_folder = folder,
            Which::Worlds => self.kept.worlds_folder = folder,
        }
        self.store();
    }

    /// What a new box starts with; what the fields would not take is passed over.
    pub fn usual(&self) -> BoxSettings {
        let kept = &self.kept;
        BoxSettings {
            size: kept.size.filter(|&s| takes_size(s)),
            samples: kept.samples.filter(|&n| takes_samples(n)),
            keep_noise: !kept.remove_noise.unwrap_or(true),
            no_clouds: !kept.clouds.unwrap_or(true),
            ..BoxSettings::default()
        }
    }

    /// Keeps what the user changed of a box from `before` to `after`, and only that.
    pub fn remember_box(&mut self, before: BoxSettings, after: BoxSettings) {
        let (old, new) = (before.shown_output(), after.shown_output());
        let mut changed = false;
        if old.0 != new.0 {
            (self.kept.size, changed) = (Some(new.0), true);
        }
        if old.1 != new.1 {
            (self.kept.samples, changed) = (Some(new.1), true);
        }
        if before.keep_noise != after.keep_noise {
            (self.kept.remove_noise, changed) = (Some(!after.keep_noise), true);
        }
        if before.no_clouds != after.no_clouds {
            (self.kept.clouds, changed) = (Some(!after.no_clouds), true);
        }
        if changed {
            self.store();
        }
    }

    /// The switches as remembered.
    pub fn switches(&self) -> Switches {
        let kept = &self.kept;
        Switches {
            shading: kept.shading.unwrap_or(true),
            water_depth: kept.water_depth.unwrap_or(true),
            iso_shading: kept.iso_shading.unwrap_or(true),
            path_tracing: kept.path_tracing.unwrap_or(false),
        }
    }

    /// Keeps the switches that are no longer as remembered.
    pub fn remember_switches(&mut self, now: Switches) {
        let before = self.switches();
        if before == now {
            return;
        }
        let changed = |old: bool, new: bool, kept: &mut Option<bool>| {
            if old != new {
                *kept = Some(new);
            }
        };
        let kept = &mut self.kept;
        changed(before.shading, now.shading, &mut kept.shading);
        changed(before.water_depth, now.water_depth, &mut kept.water_depth);
        changed(before.iso_shading, now.iso_shading, &mut kept.iso_shading);
        changed(
            before.path_tracing,
            now.path_tracing,
            &mut kept.path_tracing,
        );
        self.store();
    }

    /// Asks for another folder at the end of the frame.
    pub fn want_folder(&mut self) {
        self.wanted = true;
    }

    /// Where scenes were last saved, where "Open scene" starts.
    pub fn scene_folder(&self) -> Option<&Path> {
        self.scene.as_deref()
    }

    /// Whether a file can be asked for: no window of the system is open or about to be.
    pub fn free(&self) -> bool {
        self.save_wanted.is_none() && !self.ask.open_somewhere()
    }

    /// Asks at the end of the frame where to save the file `name`; `write` gets the path, and
    /// is dropped after a cancel. Does nothing unless [`Saving::free`].
    pub fn want_save(&mut self, kind: Kind, name: String, write: Write) {
        if self.free() {
            self.save_wanted = Some(Save {
                kind,
                name,
                write,
                made: None,
            });
        }
    }

    /// Opens the system's window if a folder or a file is wanted.
    pub fn open(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        if std::mem::take(&mut self.wanted) {
            self.ask.folder(frame, self.folder.as_deref(), ctx);
        }
        let Some(mut save) = self.save_wanted.take() else {
            return;
        };
        if self.ask.open_somewhere() {
            return;
        }
        save.made = self.make_first(save.kind);
        let (title, kind) = save.kind.window();
        let what = SaveAs {
            title,
            kind,
            name: &save.name,
        };
        let start = self.last(save.kind).clone();
        self.ask.save_file(frame, what, start.as_deref(), ctx);
        self.save_open = Some(save);
    }

    /// Where the file of `kind` was last saved.
    fn last(&self, kind: Kind) -> &Option<PathBuf> {
        match kind {
            Kind::Screenshot => &self.screenshot,
            Kind::Scene => &self.scene,
        }
    }

    /// Makes the folder the window of `kind` starts in, if that is the first one and is not
    /// there; returns it if it was made.
    fn make_first(&self, kind: Kind) -> Option<PathBuf> {
        let start = self.last(kind).as_ref()?;
        let missing = Some(start) == self.first.as_ref() && !start.exists();
        (missing && std::fs::create_dir_all(start).is_ok()).then(|| start.clone())
    }

    /// Saves at the path chosen, if one was, and takes back the folder made for the window
    /// when nothing is to go into it.
    fn finish(&mut self, save: Save, chosen: Option<PathBuf>) {
        let chosen = chosen.map(|path| std::path::absolute(&path).unwrap_or(path));
        if let Some(made) = save.made {
            let made = std::path::absolute(&made).unwrap_or(made);
            if !chosen.as_ref().is_some_and(|path| path.starts_with(&made)) {
                // Only an empty folder goes.
                let _ = std::fs::remove_dir(made);
            }
        }
        let Some(path) = chosen else {
            return;
        };
        if let Some(folder) = path.parent().map(Path::to_path_buf) {
            let (last, kept) = match save.kind {
                Kind::Screenshot => (&mut self.screenshot, &mut self.kept.screenshot_folder),
                Kind::Scene => (&mut self.scene, &mut self.kept.scene_folder),
            };
            *last = Some(folder.clone());
            if self.remember {
                *kept = Some(folder);
                self.store();
            }
        }
        (save.write)(path);
    }

    /// Whether the answer about a file is still to come; not while a script holds it back.
    pub fn asking(&self) -> bool {
        self.save_wanted.is_some() || (self.save_open.is_some() && self.ask.asking())
    }

    /// Sets what a script answers.
    pub fn answer_next(&mut self, reply: Reply) {
        self.ask.answer_next(reply);
    }

    /// A second questioner, for files, which a script answers as it does this one.
    pub fn ask_beside(&self) -> AskPath {
        self.ask.beside()
    }

    /// Takes over what was chosen.
    pub fn poll(&mut self) {
        let Some(chosen) = self.ask.outcome() else {
            return;
        };
        match self.save_open.take() {
            Some(save) => self.finish(save, chosen),
            None => {
                if let Some(folder) = chosen {
                    self.choose(folder);
                }
            }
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
    fn only_what_the_user_changes_is_kept() {
        let name = format!("lumlith-gui-look-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("settings.json");
        let new = || Saving::new(None, None, Some(file.clone()), true);
        let mut saving = new();
        saving.remember_switches(saving.switches());
        saving.remember_box(saving.usual(), saving.usual());
        assert!(!file.exists());

        // A scene's values, of which the user changes the samples.
        let scene = BoxSettings {
            size: Some([333, 222]),
            samples: Some(7),
            keep_noise: true,
            ..BoxSettings::default()
        };
        let changed = BoxSettings {
            samples: Some(300),
            ..scene
        };
        saving.remember_box(scene, changed);
        let kept = Settings::load(&file);
        assert_eq!(kept.samples, Some(300));
        assert_eq!(
            (kept.size, kept.remove_noise, kept.clouds),
            (None, None, None)
        );

        let water_off = Switches {
            water_depth: false,
            ..saving.switches()
        };
        saving.remember_switches(water_off);
        assert_eq!(new().switches(), water_off);
        assert_eq!(Settings::load(&file).shading, None);

        // What the fields would not take is passed over, and the rest stays.
        let text = r#"{"lumlith_settings": 1, "size": [1, 1], "samples": 0, "clouds": false}"#;
        std::fs::write(&file, text).unwrap();
        let usual = new().usual();
        assert_eq!(
            (usual.size, usual.samples, usual.no_clouds),
            (None, None, true)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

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

        // Screenshots and scenes have folders of their own, at first the usual one.
        let save = |saving: &mut Saving, kind, chosen| {
            let save = Save {
                kind,
                name: String::new(),
                write: Box::new(|_| {}),
                made: saving.make_first(kind),
            };
            saving.finish(save, chosen);
        };
        let usual = dir.join("usual");
        let new = |option| Saving::new(option, Some(usual.clone()), Some(file.clone()), true);
        let mut saving = new(None);
        assert_eq!(saving.scene_folder(), Some(usual.as_path()));
        // Made for the window, and taken back after a cancel.
        assert_eq!(saving.make_first(Kind::Screenshot), Some(usual.clone()));
        std::fs::remove_dir(&usual).unwrap();
        save(&mut saving, Kind::Screenshot, None);
        assert!(!usual.exists());
        // One that was there, or holds something, stays.
        std::fs::create_dir_all(&usual).unwrap();
        save(&mut saving, Kind::Scene, None);
        assert!(usual.exists());
        // Saved in it, it stays for the file; saved elsewhere, it goes while empty.
        std::fs::remove_dir(&usual).unwrap();
        save(&mut saving, Kind::Scene, Some(usual.join("a.json")));
        assert!(usual.exists());
        std::fs::remove_dir(&usual).unwrap();
        saving.scene = Some(usual.clone());
        save(
            &mut saving,
            Kind::Screenshot,
            Some(dir.join("shots").join("a.png")),
        );
        assert!(!usual.exists());
        save(
            &mut saving,
            Kind::Scene,
            Some(dir.join("scenes").join("a.json")),
        );
        let next = new(None);
        assert_eq!(next.screenshot, Some(dir.join("shots")));
        assert_eq!(next.scene_folder(), Some(dir.join("scenes").as_path()));
        assert_eq!(
            next.folder(),
            Some(dir.join("chosen").as_path()),
            "Save to is its own"
        );
        // The option stands for all three and nothing of the two is remembered.
        let mut saving = new(path("option"));
        assert_eq!(saving.screenshot, path("option"));
        assert_eq!(saving.scene_folder(), Some(Path::new("option")));
        save(
            &mut saving,
            Kind::Scene,
            Some(dir.join("other").join("a.json")),
        );
        assert_eq!(saving.scene_folder(), Some(dir.join("other").as_path()));
        assert_eq!(new(None).scene_folder(), Some(dir.join("scenes").as_path()));

        // Without a file nothing is read or kept.
        let mut saving = Saving::new(None, path("usual"), None, true);
        assert!(!saving.scene_file());
        saving.set_scene_file(false);
        assert!(new(None).scene_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
