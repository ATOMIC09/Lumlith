//! The left of an opened world's top bar: the world's name, the scene's with its state and menu,
//! and "Save"; and where the tabs go beside them.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Galley, Id, LayerId, Order, Pos2, Rect, Sense, pos2, vec2,
};

use crate::about::{tip, tip_wanted};
use crate::bar_panel::{self, ARROW};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::opened::one_line;
use crate::{text, theme};

/// Where the world's name begins: after the back arrow and the room around it.
const LEFT: f32 = 48.0;
/// The room before and after the "/" between the two names.
const BEFORE_SLASH: f32 = 10.0;
const AFTER_SLASH: f32 = 4.0;
/// Room inside the scene's control at its ends and between its parts.
const PAD: f32 = 8.0;
/// The diameter of the dot that says something is not saved.
const DOT: f32 = 8.0;
/// What the button of the world's name takes beside the name, to its right: the arrow with
/// the room before and after it.
const WORLD_ARROW: f32 = PAD + ARROW + PAD;
/// From the scene's control to "Save".
const BEFORE_SAVE: f32 = 8.0;
/// The least room on either side of the tabs.
const CLEAR: f32 = 20.0;
/// The scene's name is shortened this far before the world's is.
const LEAST_NAME: f32 = 80.0;
/// From the names to the label of the missing blocks.
pub const BEFORE_LABEL: f32 = 12.0;
/// The world's name is shortened this far for that label before the scene's is.
const LEAST_WORLD: f32 = 40.0;
/// The size of the two names.
const NAMES: f32 = 15.0;
/// What "Save" says, and what it says once the file is written.
const SAVE: &str = "Save";
const SAVED: &str = "Saved";
/// Said over the dot.
const NOT_SAVED: &str = "Not saved";

/// How wide what shares the bar would like to be.
#[derive(Clone, Copy, Debug)]
pub struct Widths {
    /// The world's name.
    pub world: f32,
    /// The scene's name, where there is a scene.
    pub scene: Option<f32>,
    /// The "/".
    pub slash: f32,
    /// "Save".
    pub save: f32,
    /// The three tabs.
    pub tabs: f32,
    /// The label of the missing blocks, long and short, while some are.
    pub label: Option<[f32; 2]>,
}

/// Where it all goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// The room of the world's name.
    pub world: f32,
    /// The room of the scene's name.
    pub name: f32,
    /// The tabs' left edge.
    pub tabs: f32,
    /// The label has its long form.
    pub long: bool,
}

/// The widths measured in the window's fonts; `scene` is the scene's name.
pub fn widths(painter: &egui::Painter, world: &str, scene: Option<&str>, tabs: f32) -> Widths {
    let wide = |words: &str, font| {
        let galley = painter.layout_no_wrap(words.to_string(), font, theme::TEXT);
        galley.size().x.ceil()
    };
    Widths {
        world: wide(world, semibold(NAMES)),
        scene: scene.map(|name| wide(name, regular(NAMES))),
        slash: wide("/", regular(NAMES)),
        // The wider of the two words, so that nothing moves when it changes.
        save: button_width(painter, SAVE).max(button_width(painter, SAVED)),
        tabs,
        label: None,
    }
}

/// How wide a button of the top bar with `words` is.
pub fn button_width(painter: &egui::Painter, words: &str) -> f32 {
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
    galley.size().x.ceil() + 2.0 * 12.0
}

/// The tabs stay in the middle of `bar` while there is room, then move right; then the scene's
/// name is shortened and after it the world's. `right` is where the buttons at the right begin.
/// The label of the missing blocks never moves the tabs: it is short, or the names are.
pub fn places(bar: Rect, right: f32, wants: &Widths) -> Places {
    // All of the left but the two names; the dot has its room also while it is not there.
    let fixed = wants.scene.map_or(0.0, |_| {
        let control = PAD + PAD + DOT + PAD + ARROW + PAD;
        BEFORE_SLASH + wants.slash + AFTER_SLASH + control + BEFORE_SAVE + wants.save
    });
    let (mut world, mut name) = (wants.world, wants.scene.unwrap_or(0.0));
    let end = |world: f32, name: f32| bar.left() + LEFT + world + fixed + name;
    let most = right - CLEAR - wants.tabs;
    let mut over = end(world, name) + CLEAR - most;
    if over > 0.0 {
        let cut = over.min((name - LEAST_NAME).max(0.0));
        name -= cut;
        over -= cut;
        world -= over.clamp(0.0, world);
    }
    let middle = bar.center().x - wants.tabs / 2.0;
    let mut tabs = middle.max(end(world, name) + CLEAR).min(most).round();
    // The arrow of the world's button does not move the tabs: the names make room for it.
    let end = |world: f32, name: f32| end(world, name) + WORLD_ARROW;
    let mut over = (end(world, name) + CLEAR - tabs).max(0.0);
    let cut = over.min((name - LEAST_NAME).max(0.0));
    name -= cut;
    over -= cut;
    world -= over.min((world - LEAST_WORLD).max(0.0));
    // Only where both names are as short as they get do the tabs give way, and after them
    // the world's name once more.
    tabs = tabs.max(end(world, name) + CLEAR).min(most).round();
    world = (world - (end(world, name) + CLEAR - tabs).max(0.0)).max(0.0);
    let mut long = false;
    if let Some([whole, short]) = wants.label {
        let room = tabs - CLEAR - BEFORE_LABEL - end(world, name);
        long = whole <= room;
        if !long {
            let mut over = (short - room).max(0.0);
            let cut = over.min((world - LEAST_WORLD).max(0.0));
            world -= cut;
            over -= cut;
            let cut = over.min((name - LEAST_NAME).max(0.0));
            name -= cut;
            over -= cut;
            let cut = over.min(world);
            world -= cut;
            name -= (over - cut).min(name);
        }
    }
    Places {
        world,
        name,
        tabs,
        long,
    }
}

/// Where "Save" writes without asking: a scene's own file, unless "Save as" was chosen.
pub fn writes_to(file: Option<&Path>, save_as: bool) -> Option<&Path> {
    file.filter(|_| !save_as)
}

/// The scene as the bar shows it.
pub struct Scene<'a> {
    /// What it is called.
    pub name: &'a str,
    /// Its file, once it has one.
    pub file: Option<&'a Path>,
    /// Something of it is not saved.
    pub unsaved: bool,
    /// Its file has just been written.
    pub saved: bool,
    /// No window of the system is open: "Save" can be pressed.
    pub free: bool,
    /// Its menu is open.
    pub menu_open: bool,
}

/// What was pressed.
#[derive(Default)]
pub struct Pressed {
    /// The world's name, which opens the panel about the world.
    pub world: bool,
    /// Where that button is.
    pub world_button: Option<Rect>,
    /// The scene's name: where its menu goes.
    pub menu: Option<Pos2>,
    /// "Save".
    pub save: bool,
    /// Where all that was drawn ends.
    pub end: f32,
}

/// Draws the names and "Save" in `bar` as `places` says; `open` while the panel about the
/// world is.
pub fn draw(
    ui: &mut egui::Ui,
    bar: Rect,
    (world, open): (&str, bool),
    scene: Option<Scene<'_>>,
    places: Places,
    drawn: &mut Vec<String>,
) -> Pressed {
    let ctx = ui.ctx().clone();
    let middle = bar.center().y;
    let galley = one_line(ui.painter(), world, NAMES, places.world);
    let elided = galley.elided;
    let left = bar.left() + LEFT;
    let wide = galley.size().x.ceil();
    let button = Rect::from_min_size(
        pos2(left - PAD, middle - 16.0).round(),
        vec2(PAD + wide + WORLD_ARROW, 32.0),
    );
    let response = ui.interact(button, Id::unique("world name"), Sense::click());
    focus::stop(&ctx, Region::Bar, response.id, button);
    if response.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.hovered() || open {
        ui.painter().rect_filled(button, 3.0, theme::BUTTON);
    }
    let at = pos2(left, middle);
    text::galley(ui.painter(), at, Align::Min, galley, theme::TEXT);
    let at = pos2(button.right() - PAD - ARROW / 2.0, middle);
    bar_panel::arrow(ui.painter(), at, open);
    drawn.push(world.to_string());
    // At most one hint shows: what it hangs under and says.
    let mut hint = None;
    if elided && !open && response.hovered() {
        hint = Some((button, world.to_string()));
    }
    let mut pressed = Pressed {
        world: response.clicked(),
        world_button: Some(button),
        end: button.right(),
        ..Pressed::default()
    };
    if let Some(scene) = scene {
        let at = pos2(button.right() + BEFORE_SLASH, middle);
        let slash = text::line(
            ui.painter(),
            at,
            Align::Min,
            "/",
            regular(NAMES),
            theme::QUIET,
        );
        drawn.push("/".to_string());
        let left = (slash.right() + AFTER_SLASH).round();
        let end = control(
            ui,
            pos2(left, middle),
            &scene,
            places.name,
            &mut hint,
            drawn,
        );
        if end.1 {
            pressed.menu = Some(pos2(end.0.left(), end.0.bottom() + 4.0));
        }
        let at = pos2(end.0.right() + BEFORE_SAVE, middle);
        pressed.save = save_button(ui, at, &scene, drawn);
        pressed.end = at.x + button_width(ui.painter(), if scene.saved { SAVED } else { SAVE });
    }
    if let Some((anchor, says)) = hint {
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("bar hint")));
        tip(&painter, anchor, &says);
        drawn.push(says);
    }
    pressed
}

/// The scene's name, its dot and the arrow, all one button whose left middle is at `at`;
/// returns its rectangle and whether it was clicked.
fn control(
    ui: &mut egui::Ui,
    at: Pos2,
    scene: &Scene<'_>,
    room: f32,
    hint: &mut Option<(Rect, String)>,
    drawn: &mut Vec<String>,
) -> (Rect, bool) {
    let ctx = ui.ctx().clone();
    let galley = name_galley(ui.painter(), scene.name, room);
    let elided = galley.elided;
    let dot = if scene.unsaved { PAD + DOT } else { 0.0 };
    let width = PAD + galley.size().x.ceil() + dot + PAD + ARROW + PAD;
    let rect = Rect::from_min_size(pos2(at.x, at.y - 16.0).round(), vec2(width, 32.0));
    let response = ui.interact(rect, Id::unique("scene name"), Sense::click());
    focus::stop(&ctx, Region::Bar, response.id, rect);
    if response.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.hovered() || scene.menu_open {
        ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
    }
    let left = pos2(rect.left() + PAD, at.y);
    let name = text::galley(ui.painter(), left, Align::Min, galley, theme::TEXT);
    drawn.push(scene.name.to_string());
    let centre = pos2(name.right().ceil() + PAD + DOT / 2.0, at.y);
    if scene.unsaved {
        ui.painter().circle_filled(centre, DOT / 2.0, theme::ACCENT);
    }
    let tip_of = pos2(rect.right() - PAD - ARROW / 2.0, at.y);
    bar_panel::arrow(ui.painter(), tip_of, false);
    if tip_wanted(&ctx, &response) && !scene.menu_open {
        let over_dot = scene.unsaved
            && ui
                .input(|i| i.pointer.latest_pos())
                .is_some_and(|p| (p.x - centre.x).abs() <= DOT && rect.contains(p));
        let says = if over_dot {
            Some(NOT_SAVED.to_string())
        } else {
            match scene.file {
                Some(file) => Some(file.display().to_string()),
                None => elided.then(|| scene.name.to_string()),
            }
        };
        if let Some(says) = says {
            *hint = Some((rect, says));
        }
    }
    (rect, response.clicked())
}

/// The scene's name in one line, cut at `width`.
fn name_galley(painter: &egui::Painter, name: &str, width: f32) -> Arc<Galley> {
    let name = text::shown(name).into_owned();
    let mut job = LayoutJob::simple_singleline(name, regular(NAMES), theme::TEXT);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// "Save", or "Saved", with its left middle at `at`; grey and dead while a window of the system
/// is open. True when clicked.
fn save_button(ui: &mut egui::Ui, at: Pos2, scene: &Scene<'_>, drawn: &mut Vec<String>) -> bool {
    let words = if scene.saved { SAVED } else { SAVE };
    let size = vec2(button_width(ui.painter(), words), 32.0);
    let rect = Rect::from_min_size(pos2(at.x, at.y - 16.0).round(), size);
    let shown = if scene.free { 1.0 } else { theme::FADED };
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, theme::BUTTON.gamma_multiply(shown));
    let colour: Color32 = theme::TEXT.gamma_multiply(shown);
    text::line(
        painter,
        rect.center(),
        Align::Center,
        words,
        regular(14.0),
        colour,
    );
    drawn.push(words.to_string());
    let sense = if scene.free {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, Id::unique("save"), sense);
    if !scene.free {
        return false;
    }
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(width: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(width, 48.0))
    }

    /// The buttons at the right begin here, with "Screenshot" alone.
    fn right(width: f32) -> f32 {
        width - 16.0 - 96.0
    }

    fn wants(world: f32, scene: Option<f32>) -> Widths {
        Widths {
            world,
            scene,
            slash: 5.0,
            save: 62.0,
            tabs: 144.0,
            label: None,
        }
    }

    /// Where the left of the bar ends.
    fn end(places: Places, scene: bool) -> f32 {
        let fixed = if scene {
            10.0 + 5.0 + 4.0 + 50.0 + 8.0 + 62.0
        } else {
            0.0
        };
        48.0 + places.world + WORLD_ARROW + places.name + fixed
    }

    #[test]
    fn the_tabs_keep_the_middle_while_there_is_room() {
        for width in [1280.0, 800.0] {
            for scene in [None, Some(50.0)] {
                let places = places(bar(width), right(width), &wants(36.0, scene));
                assert_eq!(places.tabs, width / 2.0 - 72.0, "{width} {scene:?}");
                assert_eq!((places.world, places.name), (36.0, scene.unwrap_or(0.0)));
            }
        }
    }

    #[test]
    fn then_the_tabs_move_right() {
        let places = places(bar(800.0), right(800.0), &wants(100.0, Some(120.0)));
        // The arrow's room comes from the name, not from the tabs.
        assert_eq!((places.world, places.name), (100.0, 94.0));
        assert_eq!(places.tabs, end(places, true) + 20.0);
        assert!(places.tabs > 800.0 / 2.0 - 72.0);
        assert!(places.tabs + 144.0 + 20.0 <= right(800.0));
    }

    #[test]
    fn then_the_scene_and_after_it_the_world_is_shortened() {
        let at = |world, scene| places(bar(800.0), right(800.0), &wants(world, Some(scene)));
        let scene_alone = at(100.0, 300.0);
        assert_eq!(scene_alone.world, 100.0);
        assert!(scene_alone.name < 300.0 && scene_alone.name >= 80.0);
        let both = at(400.0, 300.0);
        assert_eq!(both.name, 80.0);
        assert!(both.world < 400.0 && both.world > 0.0);
        for places in [scene_alone, both] {
            // Nothing overlaps.
            assert_eq!(places.tabs, right(800.0) - 20.0 - 144.0);
            assert!(end(places, true) + 20.0 <= places.tabs + 0.5);
        }
        // A short name of a scene is not cut for a long world.
        assert_eq!(at(600.0, 50.0).name, 50.0);
        // At 1280 the same names fit but for the arrow, which does not move the tabs.
        let wide = places(bar(1280.0), right(1280.0), &wants(400.0, Some(300.0)));
        assert_eq!((wide.world, wide.name), (400.0, 274.0));
    }

    #[test]
    fn without_a_scene_only_the_world_is_shortened() {
        // "Open scene" stands at the right too.
        let right = right(800.0) - 104.0;
        let places = places(bar(800.0), right, &wants(900.0, None));
        assert!(end(places, false) + 20.0 <= places.tabs + 0.5);
        assert_eq!(places.tabs + 144.0 + 20.0, right);
    }

    #[test]
    fn the_label_of_missing_blocks_never_moves_the_tabs() {
        let at = |width, world, scene, label| {
            let mut wanted = wants(world, scene);
            wanted.label = label;
            places(bar(width), right(width), &wanted)
        };
        let label = Some([140.0, 75.0]);
        for (width, world, scene) in [(1280.0, 90.0, Some(80.0)), (800.0, 90.0, Some(80.0))] {
            let without = at(width, world, scene, None);
            let with = at(width, world, scene, label);
            assert_eq!(with.tabs, without.tabs, "{width}");
            // Long where there is room, else short, else the world's name gives way.
            let size = if with.long { 140.0 } else { 75.0 };
            assert_eq!(with.long, width > 1000.0);
            assert!(end(with, true) + BEFORE_LABEL + size + 20.0 <= with.tabs + 0.5);
        }
        // Short before the name is cut.
        let short = at(800.0, 90.0, None, label);
        assert_eq!((short.long, short.world), (false, 90.0));
        let cut = at(800.0, 300.0, None, label);
        assert!(!cut.long && cut.world < 300.0);
        assert!(end(cut, false) + BEFORE_LABEL + 75.0 + 20.0 <= cut.tabs + 0.5);
    }

    #[test]
    fn the_arrow_shortens_a_name_before_it_moves_the_tabs() {
        let without = 48.0 + 100.0 + 139.0 + 120.0 + 20.0;
        let places = places(bar(800.0), right(800.0), &wants(100.0, Some(120.0)));
        assert_eq!((places.tabs, places.name), (without, 94.0));
    }

    #[test]
    fn save_writes_without_asking_only_to_a_scenes_own_file() {
        let file = Path::new("a.json");
        assert_eq!(writes_to(None, false), None, "Save asks once");
        assert_eq!(writes_to(Some(file), false), Some(file));
        assert_eq!(writes_to(Some(file), true), None, "Save as asks");
        assert_eq!(writes_to(None, true), None);
    }
}
