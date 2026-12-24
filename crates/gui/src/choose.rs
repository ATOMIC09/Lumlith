//! The game's and the worlds' folders as chosen in the window: the system's folder window, what
//! is wrong with a folder, and the sentence with its button on a screen that lacks one.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CursorIcon, Galley, Rect, Sense, pos2, vec2};
use project::Places;

use crate::ask_path::AskPath;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::opening::is_world;
use crate::saving::Saving;
use crate::{pixels, text, theme};

/// Said of a chosen game folder without the textures.
pub const NO_TEXTURES: &str = "No Minecraft textures in this folder.";
/// Said of a chosen worlds folder without a world.
pub const NO_WORLDS: &str = "No worlds in this folder.";

/// One of the two folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The game's, for the textures.
    Game,
    /// One of further worlds.
    Worlds,
}

impl Which {
    /// The text of the button that asks for it, and the button's id.
    pub fn button(self) -> (&'static str, egui::Id) {
        let words = match self {
            Which::Game => "Choose game folder",
            Which::Worlds => "Choose worlds folder",
        };
        (words, egui::Id::unique(words))
    }

    /// What is wrong with a folder chosen for it.
    fn refusal(self) -> &'static str {
        match self {
            Which::Game => NO_TEXTURES,
            Which::Worlds => NO_WORLDS,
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
    /// The worlds are to be listed anew.
    Worlds,
    /// The folder chosen for the worlds is a world: it is to be opened.
    World(PathBuf),
}

/// The choosing of the two folders.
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
    /// The packs could not be read.
    pub game_missing: bool,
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
        }
    }

    /// The chosen folder, if one is.
    pub fn chosen(&self, which: Which) -> Option<PathBuf> {
        match which {
            Which::Game => self.places.game(),
            Which::Worlds => self.places.worlds(),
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
        if of.0 == Which::Worlds && is_world(folder) {
            return Some(Change::World(folder.to_path_buf()));
        }
        let fits = match of.0 {
            Which::Game => project::game_packs(folder).is_some(),
            Which::Worlds => project::has_worlds(folder),
        };
        if !fits {
            self.refused = Some(of);
            return None;
        }
        Some(self.set(of.0, Some(folder.to_path_buf()), saving))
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
        let mut job = egui::text::LayoutJob::simple(says.to_string(), regular(size), colour, width);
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
}
