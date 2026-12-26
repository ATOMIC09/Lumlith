//! The games' and the worlds' folders as chosen in the window: the system's folder window, what
//! is wrong with a folder, and the sentence with its button on a screen that lacks one.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CursorIcon, Galley, Rect, Sense, pos2, vec2};
use project::Places;

use crate::ask_path::AskPath;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::saving::Saving;
use crate::{pixels, text, theme};

/// Said of a chosen game folder without the textures.
pub const NO_TEXTURES: &str = "No Minecraft textures in this folder.";
/// Said of a chosen worlds folder without a world.
pub const NO_WORLDS: &str = "No worlds in this folder.";
/// Said of a chosen Java folder without Java Edition.
pub const NO_JAVA_FOLDER: &str = "No Java Edition in this folder.";

/// One of the folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The Bedrock game's, for the textures.
    Game,
    /// One of further Bedrock worlds.
    Worlds,
    /// The Java game's, with its worlds.
    Java,
}

impl Which {
    /// The text of the button that asks for it, and the button's id.
    pub fn button(self) -> (&'static str, egui::Id) {
        let words = match self {
            Which::Game => "Choose Bedrock game folder",
            Which::Worlds => "Choose worlds folder",
            Which::Java => "Choose Java folder",
        };
        (words, egui::Id::unique(words))
    }

    /// What is wrong with a folder chosen for it.
    fn refusal(self) -> &'static str {
        match self {
            Which::Game => NO_TEXTURES,
            Which::Worlds => NO_WORLDS,
            Which::Java => NO_JAVA_FOLDER,
        }
    }
}

/// Where a folder was asked for, which is where a refusal is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The button on a screen.
    Screen,
    /// The panel's row.
    Menu,
}

/// What a choice asks the program to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    /// The packs are to be read anew.
    Game,
    /// The worlds are to be listed anew, and the Java game looked for.
    Worlds,
    /// The folder chosen for the worlds is a world: it is to be opened.
    World(PathBuf),
}

/// The choosing of the folders.
pub struct Choose {
    places: Places,
    ask: AskPath,
    /// Asked for in this frame.
    wanted: Option<(Which, From)>,
    /// The question whose window is open.
    open: Option<(Which, From)>,
    refused: Option<(Which, From)>,
    /// Back to automatic was asked for.
    back: Option<Which>,
    /// Bedrock Edition counts as missing: see [`missing`].
    pub game_missing: bool,
    /// Java Edition counts as missing.
    pub java_missing: bool,
}

/// Whether Bedrock and Java Edition count as missing, in this order. `bedrock` and `java` tell
/// whether the game is found, `None` while that is looked for; `has_bedrock` and `has_java`
/// whether the wall has a world of the edition. An edition without worlds is not missed, except
/// Bedrock when there is no game at all.
pub fn missing(
    bedrock: Option<bool>,
    java: Option<bool>,
    has_bedrock: bool,
    has_java: bool,
) -> (bool, bool) {
    let none_at_all = java == Some(false);
    (
        bedrock == Some(false) && (has_bedrock || none_at_all),
        java == Some(false) && has_java,
    )
}

impl Choose {
    /// Chooses into `places`, asking with `ask`.
    pub fn new(places: Places, ask: AskPath) -> Choose {
        Choose {
            places,
            ask,
            wanted: None,
            open: None,
            refused: None,
            back: None,
            game_missing: false,
            java_missing: false,
        }
    }

    /// The chosen folder, if one is.
    pub fn chosen(&self, which: Which) -> Option<PathBuf> {
        match which {
            Which::Game => self.places.game(),
            Which::Worlds => self.places.worlds(),
            Which::Java => self.places.java(),
        }
    }

    /// Asks for a folder at the end of the frame.
    pub fn want(&mut self, which: Which, from: From) {
        if !self.ask.open_somewhere() {
            self.wanted = Some((which, from));
            self.refused = None;
        }
    }

    /// Goes back to the automatic folder.
    pub fn back(&mut self, which: Which) {
        self.back = Some(which);
    }

    /// What is wrong with the folder last chosen for `which` there.
    pub fn refused(&self, which: Which, from: From) -> Option<&'static str> {
        (self.refused == Some((which, from))).then(|| which.refusal())
    }

    /// The panel is closed: what was said in it is forgotten.
    pub fn forget_menu(&mut self) {
        self.refused.take_if(|r| r.1 == From::Menu);
    }

    /// Opens the system's window if a folder is wanted.
    pub fn ask(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        let Some((which, from)) = self.wanted.take() else {
            return;
        };
        if self.ask.open_somewhere() {
            return;
        }
        let start = self.chosen(which);
        self.ask.folder(frame, start.as_deref(), ctx);
        self.open = Some((which, from));
    }

    /// Whether the answer is still to come.
    pub fn asking(&self) -> bool {
        self.wanted.is_some() || self.ask.asking()
    }

    /// Takes over what was chosen and has `saving` keep it.
    pub fn poll(&mut self, saving: &mut Saving) -> Option<Change> {
        if let Some(which) = self.back.take() {
            self.refused = None;
            return Some(self.set(which, None, saving));
        }
        let answer = self.ask.outcome()?;
        let (which, from) = self.open.take()?;
        let folder = answer?;
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        self.take((which, from), &folder, saving)
    }

    fn take(&mut self, of: (Which, From), folder: &Path, saving: &mut Saving) -> Option<Change> {
        if of.0 == Which::Worlds && project::is_world(folder) {
            return Some(Change::World(folder.to_path_buf()));
        }
        // On the empty wall, a folder of Java Edition may be picked in place of one of worlds.
        if of == (Which::Worlds, From::Screen)
            && !project::has_worlds(folder)
            && let Some(java) = project::java_folder(folder)
        {
            return Some(self.set(Which::Java, Some(java), saving));
        }
        let kept = match of.0 {
            Which::Game => project::game_packs(folder).map(|_| folder.to_path_buf()),
            Which::Worlds => project::has_worlds(folder).then(|| folder.to_path_buf()),
            Which::Java => project::java_folder(folder),
        };
        let Some(kept) = kept else {
            self.refused = Some(of);
            return None;
        };
        Some(self.set(of.0, Some(kept), saving))
    }

    fn set(&mut self, which: Which, folder: Option<PathBuf>, saving: &mut Saving) -> Change {
        saving.set_chosen(which, folder.clone());
        match which {
            Which::Game => {
                self.places.choose_game(folder);
                Change::Game
            }
            Which::Worlds => {
                self.places.choose_worlds(folder);
                Change::Worlds
            }
            Which::Java => {
                self.places.choose_java(folder);
                Change::Worlds
            }
        }
    }
}

/// Where the parts of [`prompt`] stand, from the middle of its area.
const SAYS_AT: f32 = -25.0;
const BUTTON_AT: f32 = 11.0;
const REFUSAL_AT: f32 = 47.0;
/// Height of the button.
const BUTTON: f32 = 36.0;

/// A sentence in the middle of `area`, the button for `which` under it, what was wrong with the
/// last folder, and `quiet` under all. `covered` is what lies over the screen.
#[allow(clippy::too_many_arguments)]
pub fn prompt(
    ui: &mut egui::Ui,
    area: Rect,
    says: &str,
    which: Which,
    quiet: Option<&str>,
    choose: &mut Choose,
    covered: Option<Rect>,
    drawn: &mut Vec<String>,
) {
    let painter = ui.painter().clone();
    let middle = area.center();
    let width = (area.width() - 32.0).max(0.0);
    let put = |y: f32, says: &str, size: f32, colour| {
        let says = text::shown(says).into_owned();
        let mut job = egui::text::LayoutJob::simple(says, regular(size), colour, width);
        job.halign = Align::Center;
        let galley: std::sync::Arc<Galley> = painter.layout_job(job);
        // Further lines go down from where one line would stand.
        let more = (galley.rows.len().saturating_sub(1)) as f32 * size * 0.65;
        let at = pos2(middle.x, middle.y + y - more);
        text::galley(&painter, at, Align::Center, galley, colour);
    };
    put(SAYS_AT, says, 15.0, theme::TEXT);
    drawn.push(says.to_string());

    let (words, id) = which.button();
    let galley = painter.layout_no_wrap(words.to_string(), semibold(14.0), theme::DARK);
    let size = vec2(galley.size().x.ceil() + 32.0, BUTTON);
    let button = Rect::from_center_size(pos2(middle.x, middle.y + BUTTON_AT), size);
    let button = pixels::rect(ui.ctx().pixels_per_point(), button);
    let under_panel = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| covered.is_some_and(|c| c.contains(p)));
    let sense = if under_panel {
        Sense::hover()
    } else {
        Sense::click()
    };
    let response = ui.interact(button, id, sense);
    focus::stop(ui.ctx(), Region::Side, response.id, button);
    if response.hovered() && !under_panel {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    painter.rect_filled(button, 3.0, theme::ACCENT);
    text::galley(
        &painter,
        button.center(),
        Align::Center,
        galley,
        theme::DARK,
    );
    drawn.push(words.to_string());
    if response.clicked() {
        choose.want(which, From::Screen);
        ui.ctx().request_repaint();
    }

    let mut y = REFUSAL_AT;
    if let Some(says) = choose.refused(which, From::Screen) {
        put(y, says, 14.0, theme::TEXT);
        drawn.push(says.to_string());
        y += 30.0;
    }
    if let Some(quiet) = quiet {
        put(y + 7.0, quiet, 14.0, theme::QUIET);
        drawn.push(quiet.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_will_not_do_is_said_and_not_kept() {
        let name = format!("lumlith-gui-choose-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("game").join("data")).unwrap();
        let file = dir.join("settings.json");
        let mut saving = Saving::new(None, None, Some(file.clone()), true);
        let places = Places::default();
        let mut choose = Choose::new(places.clone(), saving.ask_beside());

        for which in [Which::Game, Which::Worlds] {
            let of = (which, From::Screen);
            assert_eq!(choose.take(of, &dir.join("game"), &mut saving), None);
            assert_eq!(choose.refused(which, From::Screen), Some(which.refusal()));
            assert_eq!(choose.refused(which, From::Menu), None);
        }
        assert!(!file.exists() && places.game().is_none() && places.worlds().is_none());

        let packs = dir.join("game").join("data").join("resource_packs");
        std::fs::create_dir_all(packs.join("vanilla")).unwrap();
        let of = (Which::Game, From::Menu);
        let change = choose.take(of, &dir.join("game"), &mut saving);
        assert_eq!(change, Some(Change::Game));
        assert_eq!(places.game(), Some(dir.join("game")));

        // A world is opened and not kept; a folder that holds it is kept.
        let world = dir.join("worlds").join("w");
        std::fs::create_dir_all(world.join("db")).unwrap();
        std::fs::write(world.join("level.dat"), b"x").unwrap();
        let of = (Which::Worlds, From::Menu);
        let change = choose.take(of, &world, &mut saving);
        assert_eq!(change, Some(Change::World(world)));
        assert!(places.worlds().is_none());
        let change = choose.take(of, &dir.join("worlds"), &mut saving);
        assert_eq!(change, Some(Change::Worlds));
        let kept = project::Settings::load(&file);
        assert_eq!(kept.folders.game, Some(dir.join("game")));
        assert_eq!(kept.folders.worlds, Some(dir.join("worlds")));

        choose.back(Which::Game);
        assert_eq!(choose.poll(&mut saving), Some(Change::Game));
        assert!(places.game().is_none());
        assert_eq!(project::Settings::load(&file).folders.game, None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_java_folder_is_chosen_or_refused() {
        let name = format!("lumlith-gui-choose-java-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let game = dir.join("home").join(".minecraft");
        let world = game.join("saves").join("w");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(world.join("level.dat"), b"x").unwrap();
        std::fs::create_dir_all(world.join("region")).unwrap();
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        let file = dir.join("settings.json");
        let mut saving = Saving::new(None, None, Some(file.clone()), true);
        let places = Places::default();
        let mut choose = Choose::new(places.clone(), saving.ask_beside());

        let of = (Which::Java, From::Menu);
        assert_eq!(choose.take(of, &dir.join("empty"), &mut saving), None);
        assert_eq!(
            choose.refused(Which::Java, From::Menu),
            Some(NO_JAVA_FOLDER)
        );
        assert!(places.java().is_none());

        // The folder around the game's will do: the game's own is kept.
        let change = choose.take(of, &dir.join("home"), &mut saving);
        assert_eq!(change, Some(Change::Worlds));
        assert_eq!(places.java(), Some(game.clone()));
        assert_eq!(
            project::Settings::load(&file).folders.java,
            Some(game.clone())
        );
        choose.back(Which::Java);
        assert_eq!(choose.poll(&mut saving), Some(Change::Worlds));
        assert!(places.java().is_none());

        // The panel's row for worlds refuses it; the empty wall's button keeps it for Java.
        let menu = (Which::Worlds, From::Menu);
        assert_eq!(choose.take(menu, &game, &mut saving), None);
        assert!(places.java().is_none() && places.worlds().is_none());
        let screen = (Which::Worlds, From::Screen);
        let change = choose.take(screen, &game, &mut saving);
        assert_eq!(change, Some(Change::Worlds));
        assert_eq!(places.java(), Some(game));
        assert!(places.worlds().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_edition_is_missed_when_it_has_a_world_or_nothing_is_found() {
        let (yes, no) = (Some(true), Some(false));
        // Java alone, with and without Java worlds: nothing is missed.
        assert_eq!(missing(no, yes, false, true), (false, false));
        assert_eq!(missing(no, yes, false, false), (false, false));
        assert_eq!(missing(no, yes, true, true), (true, false));
        assert_eq!(missing(yes, no, true, false), (false, false));
        assert_eq!(missing(yes, no, true, true), (false, true));
        // Neither: Bedrock, and Java too if it has a world.
        assert_eq!(missing(no, no, false, false), (true, false));
        assert_eq!(missing(no, no, false, true), (true, true));
        // Nothing is said of what is still looked for.
        assert_eq!(missing(None, None, true, true), (false, false));
        assert_eq!(missing(no, None, false, true), (false, false));
    }
}
