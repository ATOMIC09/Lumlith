use super::*;

#[test]
fn the_box_has_room_in_the_smallest_window() {
    // 800 x 500 has a picture 416 points high, of which the box leaves 16.
    assert_eq!(rows_shown(400.0, 0), 0);
    assert_eq!(rows_shown(400.0, 3), 3);
    assert_eq!(rows_shown(400.0, 4), 4);
    assert_eq!(rows_shown(400.0, 5), 3);
    assert_eq!(rows_shown(400.0, 20), 3);
    assert_eq!(rows_shown(900.0, 20), 9);
    let highest = 3.0 * ROW + 2.0 * ARROW + FOOT + 2.0 * PAD;
    assert_eq!(highest, 364.0, "under the 400 there are");
}

#[test]
fn escape_and_a_press_beside_the_box_close_it_and_do_no_more() {
    let mut held = ViewsBox {
        open: true,
        rect: Rect::from_min_size(pos2(100.0, 100.0), vec2(300.0, 200.0)),
        button: Rect::from_min_size(pos2(350.0, 310.0), vec2(60.0, 28.0)),
        ..ViewsBox::default()
    };
    let press = |x, y, pressed| Event::PointerButton {
        pos: pos2(x, y),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let feed = |held: &mut ViewsBox, events: Vec<Event>| {
        let mut raw = egui::RawInput {
            events,
            ..egui::RawInput::default()
        };
        held.filter(&mut raw, false);
        raw.events.len()
    };
    let inside = vec![press(150.0, 150.0, true), press(150.0, 150.0, false)];
    assert_eq!(feed(&mut held, inside), 2);
    let button = vec![press(360.0, 320.0, true)];
    assert_eq!((feed(&mut held, button), held.closing), (1, None));
    let beside = vec![press(10.0, 10.0, true), press(10.0, 10.0, false)];
    assert_eq!((feed(&mut held, beside), held.closing), (0, Some(false)));
    assert_eq!(held.close(), None);
    assert!(!held.open);
}
