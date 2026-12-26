use std::path::Path;

use eframe::egui::{Event, Modifiers, PointerButton, RawInput};
use project::{Edition, Places, WorldEntry};

use super::folders::CHOOSE_GAME;
use super::*;
use crate::ask_path::AskPath;
use crate::layout::layout;
use crate::opened::bar_rooms;

const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 500.0));

/// The first screen without its pictures, fed one frame at a time.
struct Window {
    ctx: egui::Context,
    keys: Keys,
    wall: WallView,
    about: About,
    saving: Saving,
    choose: Choose,
    newer: Newer,
    items: Vec<Item>,
    had_focus: bool,
    asked: Asked,
    drawn: Vec<String>,
    /// A world is opening.
    busy: bool,
    /// "Open scene" was pressed since this was last looked at.
    scene: bool,
}

fn item(name: &str) -> Item {
    Item {
        world: WorldEntry {
            folder: name.to_string(),
            name: None,
            path: PathBuf::from(name),
            changed: None,
            picture: None,
            edition: Edition::Bedrock,
            saved_by: None,
        },
        picture_date: None,
        in_game: false,
    }
}

impl Window {
    fn new(root: Option<PathBuf>) -> Window {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut about = About::new(root, true);
        about.source = Some("https://github.com/owner/name");
        let mut window = Window {
            ctx,
            keys: Keys::default(),
            wall: WallView::default(),
            about,
            saving: Saving::default(),
            choose: Choose::new(Places::default(), AskPath::new(true)),
            newer: Newer::default(),
            items: vec![item("one"), item("two")],
            had_focus: false,
            asked: Asked::default(),
            drawn: Vec::new(),
            busy: false,
            scene: false,
        };
        window.frame(Vec::new());
        window
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut raw = RawInput {
            screen_rect: Some(SCREEN),
            events,
            ..RawInput::default()
        };
        self.had_focus = self.ctx.memory(|m| m.focused()).is_some();
        self.keys.take(&self.ctx, &mut raw, true);
        let ctx = self.ctx.clone();
        let mut output = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            let (bar, _, room) = bar_rooms(SCREEN, ctx.pixels_per_point());
            self.asked = self.about.input(
                &ctx,
                &mut self.wall,
                &mut self.keys,
                &self.items,
                room,
                self.busy,
                self.had_focus,
            );
            self.drawn.clear();
            let (saving, newer) = (&mut self.saving, &mut self.newer);
            let drawn = &mut self.drawn;
            let choose = &mut self.choose;
            self.scene |= self
                .about
                .ui(ui, bar, self.busy, saving, newer, choose, drawn);
            self.keys.finish(&ctx, false);
        });
        // Nothing is painted, so the font textures are not wanted.
        output.textures_delta.clear();
    }

    /// Presses a key; returns what the frame of the press asked for.
    fn press(&mut self, key: Key) -> Asked {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![event(true)]);
        let asked = std::mem::take(&mut self.asked);
        self.frame(vec![event(false)]);
        asked
    }

    /// Clicks; returns what the frame of the release asked for.
    fn click(&mut self, at: Pos2) -> Asked {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)]);
        let asked = std::mem::take(&mut self.asked);
        self.frame(Vec::new());
        asked
    }

    fn name(&self) -> Pos2 {
        self.about.name.center()
    }

    /// Opens the panel by a click and waits for the size.
    fn opened(&mut self) {
        self.click(self.name());
        assert!(self.about.open);
        while self.about.reply.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.frame(Vec::new());
        }
    }

    /// Where the switch is: in the row above the folders' and the map cache's.
    fn switch(&self) -> Pos2 {
        let panel = self.about.panel;
        pos2(panel.right() - 40.0, panel.bottom() - 9.0 - ROW * 3.5)
    }

    fn says(&self, text: &str) -> bool {
        self.drawn.iter().any(|d| d == text)
    }

    fn focused(&self) -> Option<Id> {
        self.ctx.memory(|m| m.focused())
    }
}

#[test]
fn the_name_opens_the_panel_and_closes_it() {
    let mut window = Window::new(None);
    window.opened();
    for text in [
        "Source code",
        "GitHub",
        "Licence",
        "AGPL-3.0",
        "Library licences",
        "Look for updates at start",
        "Map cache",
        "Empty",
    ] {
        assert!(window.says(text), "{text}");
    }
    assert!(window.says(&format!("Version {VERSION}")));
    window.click(window.name());
    assert!(!window.about.open);
}

#[test]
fn a_problem_is_reported_in_the_row_after_the_source() {
    let mut window = Window::new(None);
    window.opened();
    let at = |words: &str| window.drawn.iter().position(|d| d == words).unwrap();
    assert_eq!(at(REPORT_WORDS), at("GitHub") + 1);
    assert!(at("Licence") > at(REPORT_WORDS));
}

#[test]
fn without_an_address_there_are_no_links() {
    let mut window = Window::new(None);
    window.about.source = None;
    window.opened();
    assert!(window.says("Map cache") && !window.says("Source code"));
    assert!(!window.says("Licence") && !window.says("Library licences"));
    assert!(!window.says(REPORT_WORDS));
    assert!(!window.says(UPDATES));
}

#[test]
fn a_click_elsewhere_closes_it_and_does_nothing_more() {
    let mut window = Window::new(None);
    window.opened();
    let panel = window.about.panel;
    // Inside it stays, also on what does nothing.
    window.click(panel.left_top() + vec2(20.0, 30.0));
    assert!(window.about.open);
    let (_, _, room) = bar_rooms(SCREEN, 1.0);
    let tile = layout(2, room.width(), room.height()).tiles[1];
    let at = tile.center() + room.min.to_vec2();
    assert!(!panel.contains(at));
    assert_eq!(window.click(at), Asked::default());
    assert!(!window.about.open);
    // Now the same click opens the world.
    let asked = window.click(at);
    assert_eq!((asked.open, asked.click), (Some(1), true));
}

#[test]
fn escape_closes_it_before_anything_else() {
    let mut window = Window::new(None);
    window.opened();
    assert_eq!(window.press(Key::Escape), Asked::default());
    assert!(!window.about.open);
    assert!(window.press(Key::Escape).escape);
}

#[test]
fn a_world_opened_by_keyboard_closes_it() {
    let mut window = Window::new(None);
    window.press(Key::ArrowDown);
    window.opened();
    assert_eq!(window.press(Key::Enter).open, Some(0));
    assert!(!window.about.open);
}

#[test]
fn tab_goes_from_the_name_to_the_worlds_and_through_the_open_panel() {
    let mut window = Window::new(None);
    window.press(Key::Tab);
    assert_eq!(window.focused(), Some(name_id()));
    window.press(Key::Tab);
    assert_eq!(window.focused(), Some(scene_id()));
    window.press(Key::Tab);
    assert_eq!((window.wall.focus(), window.focused()), (Some(0), None));
    window.press(Key::Tab);
    window.press(Key::Tab);
    assert_eq!(window.focused(), Some(name_id()));
    assert_eq!(window.wall.focus(), None);

    // Enter on the name opens the panel, and no world.
    assert_eq!(window.press(Key::Enter).open, None);
    assert!(window.about.open);
    while window.about.reply.is_some() {
        window.frame(Vec::new());
    }
    let order = [
        scene_id(),
        id(page::ROW_ID),
        id("Source code"),
        id(REPORT_WORDS),
        id("Licence"),
        id("Library licences"),
        Id::unique(("switch", UPDATES)),
        id("Bedrock game"),
        id("Bedrock worlds"),
        id("Java folder"),
        id("folder"),
        name_id(),
    ];
    for expected in order {
        window.press(Key::Tab);
        assert_eq!(window.focused(), Some(expected));
    }
    // The arrows leave the wall alone meanwhile.
    window.press(Key::ArrowDown);
    assert_eq!(window.wall.focus(), None);
    // Escape from inside the panel leaves the focus on the name.
    window.press(Key::Tab);
    window.press(Key::Escape);
    assert!(!window.about.open);
    assert_eq!(window.focused(), Some(name_id()));
}

#[test]
fn free_up_deletes_and_says_empty() {
    let dir = std::env::temp_dir().join(format!("lumlith-gui-about-{}", std::process::id()));
    let folder = dir.join("town-01234567").join("overworld");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("r.0.0.map"), vec![0; 3 << 20]).unwrap();
    let mut window = Window::new(Some(dir.clone()));
    window.opened();
    assert!(window.says("Free up 3 MB"));
    // The keyboard: the name, "Open scene", "What's new", four links, the switch, the three
    // folders, the cache's folder and the button.
    for _ in 0..13 {
        window.press(Key::Tab);
    }
    assert_eq!(window.focused(), Some(id("free")));
    assert!(window.says(FREE_HINT));
    window.press(Key::Enter);
    while window.about.reply.is_some() {
        window.frame(Vec::new());
    }
    window.frame(Vec::new());
    assert!(window.says("Empty"));
    assert!(!Path::new(&folder).exists());
    assert_eq!(window.focused(), Some(id("folder")));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_newer_version_shows_a_label_and_a_row() {
    let mut window = Window::new(None);
    let narrow = window.about.name.width();
    window.newer.answer("v99.1.0");
    window.frame(Vec::new());
    assert!(window.says(NEW_VERSION));
    assert!(window.about.name.width() > narrow);
    window.opened();
    assert!(window.says("Version 99.1.0 is available"));
    assert!(window.says(&format!("Version {VERSION}")));

    // Its row is the first place of the panel after "Open scene".
    window.press(Key::Tab);
    window.press(Key::Tab);
    if window.focused() != Some(id("release")) {
        window.press(Key::Tab);
    }
    assert_eq!(window.focused(), Some(id("release")));

    // The switch takes both away at once, and on again brings nothing back.
    let switch = window.switch();
    window.click(switch);
    assert!(!window.saving.updates());
    assert!(!window.says(NEW_VERSION) && !window.says("Version 99.1.0 is available"));
    assert_eq!(window.about.name.width(), narrow);
    let switch = window.switch();
    window.click(switch);
    assert!(window.saving.updates() && window.about.open);
    assert!(!window.says(NEW_VERSION));
}

#[test]
fn a_game_that_is_not_found_takes_the_label_and_fills_its_row() {
    let mut window = Window::new(None);
    window.newer.answer("v99.1.0");
    window.choose.game_missing = true;
    window.frame(Vec::new());
    assert!(window.says(NO_GAME) && !window.says(NEW_VERSION));
    window.opened();
    assert!(window.says(CHOOSE_GAME) && window.says("Version 99.1.0 is available"));
    // The worlds' row stays as it is.
    assert!(window.says("Automatic"));
    window.choose.game_missing = false;
    window.frame(Vec::new());
    assert!(window.says(NEW_VERSION) && !window.says(NO_GAME) && !window.says(CHOOSE_GAME));
}

#[test]
fn a_java_game_that_is_not_found_is_said_in_its_own_row() {
    let mut window = Window::new(None);
    window.choose.java_missing = true;
    window.frame(Vec::new());
    assert!(window.says(NO_GAME));
    window.opened();
    let rows = |w: &Window| w.drawn.iter().filter(|t| *t == CHOOSE_GAME).count();
    assert_eq!(rows(&window), 1);
    // The Bedrock rows stay as they are.
    let automatic = window.drawn.iter().filter(|t| *t == "Automatic").count();
    assert_eq!(automatic, 2);
    window.choose.game_missing = true;
    window.frame(Vec::new());
    assert_eq!(rows(&window), 2);
}

#[test]
fn up_to_date_and_unknown() {
    let mut window = Window::new(None);
    window.newer.answer(&format!("v{VERSION}"));
    window.opened();
    assert!(window.says(&format!("Version {VERSION}, up to date")));
    assert!(!window.says(NEW_VERSION));
    window.newer.answer("nightly");
    window.frame(Vec::new());
    assert!(window.says(&format!("Version {VERSION}")));
}

#[test]
fn sizes_as_text() {
    const MB: u64 = 1 << 20;
    assert_eq!(size_text(0), "1 MB");
    assert_eq!(size_text(1), "1 MB");
    assert_eq!(size_text(243 * MB), "243 MB");
    assert_eq!(size_text(243 * MB + MB / 2), "244 MB");
    assert_eq!(size_text(243 * MB + MB / 2 - 1), "243 MB");
    assert_eq!(size_text(9999 * MB), "9999 MB");
    assert_eq!(size_text(10_000 * MB), "9.8 GB");
    assert_eq!(size_text(20 << 30), "20.0 GB");
}

#[test]
fn tab_steps() {
    use Stop::{Name, Scene, Tab, Tile};
    let step = |at, back| tab_stop(at, 0, 3, false, back);
    assert_eq!(step(None, false), Name);
    assert_eq!(step(None, true), Tile(2));
    assert_eq!(step(Some(Name), false), Scene);
    assert_eq!(step(Some(Name), true), Tile(2));
    assert_eq!(step(Some(Scene), false), Tile(0));
    assert_eq!(step(Some(Scene), true), Name);
    assert_eq!(step(Some(Tile(2)), false), Name);
    assert_eq!(step(Some(Tile(0)), true), Scene);
    assert_eq!(step(Some(Tile(1)), false), Tile(2));
    assert_eq!(tab_stop(Some(Scene), 0, 0, false, false), Name);
    assert_eq!(tab_stop(Some(Name), 0, 0, false, true), Scene);
    for at in [None, Some(Name), Some(Tile(1))] {
        assert_eq!(tab_stop(at, 0, 3, true, false), Name);
        assert_eq!(tab_stop(at, 0, 3, true, true), Name);
    }
    // The tabs come between the name and "Open scene", also while a world opens.
    assert_eq!(tab_stop(Some(Name), 3, 3, false, false), Tab(0));
    assert_eq!(tab_stop(Some(Tab(2)), 3, 3, false, false), Scene);
    assert_eq!(tab_stop(Some(Scene), 3, 3, false, true), Tab(2));
    assert_eq!(tab_stop(Some(Tab(2)), 3, 3, true, false), Name);
    assert_eq!(tab_stop(Some(Name), 3, 3, true, false), Tab(0));
}

#[test]
fn a_tab_is_chosen_by_pointer_and_by_the_arrows() {
    use project::WorldsTab;
    let mut window = Window::new(None);
    assert!(!window.says("Java"));
    window.about.tab = Some(WorldsTab::All);
    window.frame(Vec::new());
    assert!(window.says("All") && window.says("Java") && window.says("Bedrock"));
    // Name, then the first tab.
    window.press(Key::Tab);
    window.press(Key::Tab);
    assert_eq!(window.focused(), Some(tab_id("All")));
    assert_eq!(window.about.take_tab(), None);
    window.press(Key::ArrowRight);
    assert_eq!(window.about.take_tab(), Some(WorldsTab::Java));
    assert_eq!(window.focused(), Some(tab_id("Java")));
    assert_eq!(window.wall.focus(), None, "the arrow is the tab's");
}

#[test]
fn open_scene_is_pressed_by_pointer_and_keys_and_closes_the_panel() {
    let mut window = Window::new(None);
    assert!(window.says("Open scene"));
    let (bar, ..) = bar_rooms(SCREEN, 1.0);
    let at = pos2(bar.right() - 40.0, bar.center().y);
    window.click(at);
    assert!(std::mem::take(&mut window.scene));

    window.opened();
    window.click(at);
    assert!(std::mem::take(&mut window.scene) && !window.about.open);

    window.press(Key::Tab);
    window.press(Key::Tab);
    if window.focused() != Some(scene_id()) {
        window.press(Key::Tab);
    }
    assert_eq!(window.focused(), Some(scene_id()));
    assert_eq!(window.press(Key::Enter).open, None);
    assert!(window.scene);
}

#[test]
fn open_scene_is_dead_while_a_world_opens() {
    let mut window = Window::new(None);
    window.busy = true;
    let (bar, ..) = bar_rooms(SCREEN, 1.0);
    window.click(pos2(bar.right() - 40.0, bar.center().y));
    for _ in 0..3 {
        window.press(Key::Tab);
        assert_eq!(window.focused(), Some(name_id()));
    }
    assert!(!window.scene);
}

#[test]
fn the_wall_lies_under_the_bar() {
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        for (w, h) in [(800.0, 500.0), (1600.0, 1000.0)] {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            let (bar, line, room) = bar_rooms(screen, ppp);
            assert_eq!((bar.height(), line.top()), (48.0, bar.bottom()));
            assert_eq!(room.top(), line.bottom());
            assert_eq!(room.max, screen.max);
            let wall = layout(8, room.width(), room.height());
            assert!(wall.height >= room.height());
            for tile in &wall.tiles {
                let tile = tile.translate(room.min.to_vec2());
                assert!(tile.top() >= room.top() && tile.right() <= w, "{tile:?}");
            }
        }
    }
}

/// A window with a newer release and its panel open; `can` when it can install it.
fn with_newer(can: bool) -> Window {
    let mut window = Window::new(None);
    window.newer.answer("v99.1.0");
    window.about.can_update = can;
    window.opened();
    window
}

/// Tabs to the button of the newer release and presses it.
fn press_release(window: &mut Window) {
    for _ in 0..3 {
        if window.focused() == Some(id("release")) {
            break;
        }
        window.press(Key::Tab);
    }
    assert_eq!(window.focused(), Some(id("release")));
    window.press(Key::Enter);
}

#[test]
fn update_closes_the_panel_and_download_does_not() {
    let mut window = with_newer(true);
    assert!(window.says("Update") && !window.says("Download"));
    press_release(&mut window);
    assert!(window.about.take_update() && !window.about.open);
    assert!(!window.about.take_update());

    let mut window = with_newer(false);
    assert!(window.says("Download") && !window.says("Update"));
    press_release(&mut window);
    assert!(!window.about.take_update() && window.about.open);
}

#[test]
fn a_failure_opens_the_panel_and_goes_when_it_closes() {
    let cases = [
        (
            Failure::NotFinished,
            "The download did not finish.",
            "Try again",
        ),
        (
            Failure::NoSpace("C:".to_string()),
            "Not enough space on drive C.",
            "Try again",
        ),
        (
            Failure::NotStarted,
            "The update could not be started.",
            "Try again",
        ),
        (
            Failure::NotVerified,
            "The file could not be verified, so it was not installed.",
            "Download",
        ),
    ];
    for (failure, text, button) in cases {
        let mut window = with_newer(true);
        window.about.close();
        let ctx = window.ctx.clone();
        window.about.fail(&ctx, failure);
        window.frame(Vec::new());
        assert!(window.says(text) && window.says(button), "{text}");
        // The whole panel is in the least window, with room below it.
        assert!(window.about.panel.bottom() <= SCREEN.bottom() - 6.0);
        window.press(Key::Escape);
        assert!(!window.about.open);
        window.opened();
        assert!(!window.says(text) && window.says("Update"), "{text}");
    }
}

#[test]
fn the_bar_says_how_the_update_went() {
    let mut window = Window::new(None);
    window.about.notice = Some(After::Updated);
    window.frame(Vec::new());
    assert!(window.says(&format!("Updated to version {VERSION}")));
    window.about.notice = Some(After::Failed);
    window.frame(Vec::new());
    assert!(window.says("The update did not work"));
}

/// Tabs to the row "What's new" and presses Enter.
fn turn_by_keys(window: &mut Window) {
    for _ in 0..4 {
        if window.focused() == Some(id(page::ROW_ID)) {
            break;
        }
        window.press(Key::Tab);
    }
    assert_eq!(window.focused(), Some(id(page::ROW_ID)));
    window.press(Key::Enter);
}

#[test]
fn whats_new_takes_the_panels_place_and_escape_or_the_arrow_go_back() {
    let mut window = Window::new(None);
    window.opened();
    turn_by_keys(&mut window);
    assert!(window.says(&format!("What's new in {VERSION}")));
    assert!(window.says("Loading") && !window.says("Map cache"));
    assert_eq!(window.focused(), Some(id(page::BACK_ID)));
    window.press(Key::Escape);
    assert!(window.about.open && window.says("Map cache"));
    assert_eq!(window.focused(), Some(id(page::ROW_ID)));

    window.press(Key::Enter);
    window.press(Key::Enter);
    assert!(window.about.open && window.says("Map cache"));
    assert_eq!(window.focused(), Some(id(page::ROW_ID)));

    // Closed and opened again, it is the panel.
    window.press(Key::Enter);
    window.click(window.name());
    assert!(!window.about.open);
    window.opened();
    assert!(window.says("Map cache") && !window.says("Loading"));
}

#[test]
fn tab_goes_through_the_page_and_its_links() {
    let mut window = Window::new(None);
    window.newer.answer("v99.1.0");
    window.about.can_update = true;
    let body = "## New\n- A [link](https://example.com/a) and [plain](http://example.com)";
    window.about.notes.give(Given::text(body));
    window.opened();
    turn_by_keys(&mut window);
    for text in ["What's new in 99.1.0", "New", "A link and plain", "Update"] {
        assert!(window.says(text), "{text}");
    }
    assert!(window.says("Earlier versions") && window.says("GitHub"));
    let link = egui::Id::unique(("link", 1_usize, 0_usize, 0_usize));
    for expected in [link, id("releases"), id("page release"), name_id()] {
        window.press(Key::Tab);
        assert_eq!(window.focused(), Some(expected));
    }
    // The hint of the link is its address.
    window.press(Key::Tab);
    window.press(Key::Tab);
    window.press(Key::Tab);
    assert_eq!(window.focused(), Some(link));
    assert!(window.says("https://example.com/a"));
    window.press(Key::Tab);
    window.press(Key::Tab);
    window.press(Key::Enter);
    assert!(window.about.take_update() && !window.about.open);
}

#[test]
fn a_failure_offers_another_try_and_a_long_text_ends_within_the_window() {
    let mut window = Window::new(None);
    window.about.notes.give(Given::Failed);
    window.opened();
    turn_by_keys(&mut window);
    assert!(window.says("The changes could not be loaded.") && window.says("Try again"));

    for newer in [None, Some("v99.1.0")] {
        if let Some(tag) = newer {
            window.newer.answer(tag);
        }
        let long = "## New\n".to_string() + &"- a change that takes a line\n".repeat(60);
        window.about.notes.give(Given::text(&long));
        window.frame(Vec::new());
        assert!(window.says("All changes and earlier versions"));
        assert!(window.drawn.iter().any(|d| d.ends_with('\u{2026}')));
        let bottom = window.about.panel.bottom();
        assert!(bottom <= SCREEN.bottom() - 6.0 && bottom > SCREEN.bottom() - 30.0);
    }
}
