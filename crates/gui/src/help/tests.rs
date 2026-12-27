use eframe::egui::{Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase};

use super::*;

const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 500.0));
/// Where "?" is in a bar 800 wide.
const BUTTON: Rect = Rect::from_min_max(pos2(752.0, 8.0), pos2(784.0, 40.0));

fn context() -> Context {
    let ctx = Context::default();
    ctx.set_fonts(crate::fonts::system_fonts().unwrap());
    ctx
}

fn help() -> Help {
    let mut help = Help {
        source: Some("https://github.com/owner/name"),
        ..Help::default()
    };
    help.set_button(Some(BUTTON));
    help
}

/// Draws the panel twice, as egui shows a new area from its second frame on.
fn draw(ctx: &Context, help: &mut Help, tab: Tab) -> Vec<String> {
    let mut drawn = Vec::new();
    for _ in 0..2 {
        drawn.clear();
        let raw = RawInput {
            screen_rect: Some(SCREEN),
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(raw, |ui| help.paint(ui.ctx(), tab, &mut drawn));
        output.textures_delta.clear();
    }
    drawn
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn button(at: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// The events the window still gets.
fn feed(help: &mut Help, events: Vec<Event>, typing: bool) -> usize {
    let mut raw = RawInput {
        events,
        ..RawInput::default()
    };
    help.filter(&mut raw, typing);
    raw.events.len()
}

/// The row of the key that copies.
const COPY: &str = if cfg!(target_os = "macos") {
    "Copy the picture Cmd C"
} else {
    "Copy the picture Ctrl C"
};

#[test]
fn each_tab_lists_its_own_keys() {
    let ctx = context();
    let mut help = help();
    help.toggle();
    assert_eq!(
        draw(&ctx, &mut help, Tab::Preview),
        [
            "Keys in 3D",
            "Look around Drag",
            "Fly W A S D",
            "Up and down E Q",
            "Five times faster Ctrl",
            "Flying speed Wheel",
            "Turn around a block Right click",
            "Screenshot P",
            COPY,
            "Report a problem",
        ]
    );
    assert_eq!(
        draw(&ctx, &mut help, Tab::Map),
        [
            "Keys on the map",
            "Move the map Drag or W A S D",
            "Zoom Wheel",
            "Find Ctrl F",
            "Menu for a block Right click",
            "Back to the start Home",
            "Screenshot P",
            COPY,
            "Report a problem",
        ]
    );
    assert_eq!(
        draw(&ctx, &mut help, Tab::Iso),
        [
            "Keys in isometric",
            "Move the view Drag or W A S D",
            "Zoom Wheel",
            "Turn left and right Q E",
            "Find Ctrl F",
            "Menu for a block Right click",
            "Back to the start Home",
            "Screenshot P",
            COPY,
            "Report a problem",
        ]
    );
}

#[test]
fn the_panel_stays_inside_a_small_window_under_its_button() {
    let ctx = context();
    let mut help = help();
    help.toggle();
    for tab in [Tab::Map, Tab::Iso, Tab::Preview] {
        draw(&ctx, &mut help, tab);
        assert!(SCREEN.contains_rect(help.panel), "{tab:?} {:?}", help.panel);
        assert_eq!(help.panel.right(), BUTTON.right());
        assert!(help.panel.width() >= WIDTH);
        assert!(help.panel.contains_rect(help.row));
    }
}

#[test]
fn f1_opens_and_closes_and_escape_closes() {
    let mut help = help();
    // Not while a field is typed in.
    assert_eq!(feed(&mut help, vec![key(Key::F1, true)], true), 1);
    assert!(!help.is_open());
    assert_eq!(feed(&mut help, vec![key(Key::F1, true)], false), 0);
    assert!(help.is_open());
    assert_eq!(feed(&mut help, vec![key(Key::F1, true)], false), 0);
    assert!(!help.is_open());
    help.toggle();
    assert_eq!(feed(&mut help, vec![key(Key::Escape, true)], false), 0);
    assert!(!help.is_open());
    // Closed, Escape is the window's.
    assert_eq!(feed(&mut help, vec![key(Key::Escape, true)], false), 1);
    // "?" toggles, and a press on it is left to it.
    help.toggle();
    let on = button(BUTTON.center(), PointerButton::Primary, true);
    assert_eq!(feed(&mut help, vec![on], false), 1);
    assert!(help.is_open());
    help.toggle();
    assert!(!help.is_open());
    // Without "?" on screen F1 does nothing.
    help.set_button(None);
    assert_eq!(feed(&mut help, vec![key(Key::F1, true)], false), 1);
    assert!(!help.is_open());
}

#[test]
fn a_click_beside_reaches_nothing() {
    let ctx = context();
    for which in [PointerButton::Primary, PointerButton::Secondary] {
        let mut help = help();
        help.toggle();
        draw(&ctx, &mut help, Tab::Map);
        let at = pos2(100.0, 300.0);
        assert_eq!(feed(&mut help, vec![button(at, which, true)], false), 0);
        assert!(!help.is_open());
        // The release, a frame later, is taken too; the next press is not.
        assert_eq!(feed(&mut help, vec![button(at, which, false)], false), 0);
        assert_eq!(feed(&mut help, vec![button(at, which, true)], false), 1);
        assert_eq!(help.take_report(), None);
    }
}

#[test]
fn listed_keys_and_the_wheel_rest_while_it_is_open() {
    let mut help = help();
    help.toggle();
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    };
    let mut events = vec![wheel];
    events.extend(LISTED.map(|k| key(k, true)));
    assert_eq!(feed(&mut help, events, false), 0);
    assert!(help.is_open());
    // Releases pass, so that nothing stays held.
    let released = LISTED.map(|k| key(k, false)).to_vec();
    assert_eq!(feed(&mut help, released, false), LISTED.len());
    assert_eq!(feed(&mut help, vec![key(Key::Enter, true)], false), 1);
}

#[test]
fn the_report_row_opens_by_a_click() {
    let ctx = context();
    let mut help = help();
    help.toggle();
    draw(&ctx, &mut help, Tab::Map);
    let at = help.row.center();
    let click = vec![
        button(at, PointerButton::Primary, true),
        button(at, PointerButton::Primary, false),
    ];
    assert_eq!(feed(&mut help, click, false), 0);
    let expected = report_address("https://github.com/owner/name", CURRENT);
    assert_eq!(help.take_report(), Some(expected));
}

#[test]
fn the_address_holds_the_version_and_nothing_else() {
    assert_eq!(
        report_address("https://github.com/owner/name", "1.2.3"),
        "https://github.com/owner/name/issues/new?body=Lumlith%201.2.3%0A%0A"
    );
    assert_eq!(
        report_address("s", "1&a=#+"),
        "s/issues/new?body=Lumlith%201%26a%3D%23%2B%0A%0A"
    );
}

#[test]
fn a_build_without_a_source_has_no_report_row() {
    let ctx = context();
    let mut help = help();
    help.source = None;
    help.toggle();
    let drawn = draw(&ctx, &mut help, Tab::Map);
    assert_eq!(drawn.last().unwrap(), COPY);
    assert_eq!(help.row, Rect::NOTHING);
}
