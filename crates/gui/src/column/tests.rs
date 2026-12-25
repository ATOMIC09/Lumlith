use super::*;
use map::MapLevel;

const OVERWORLD: (i32, i32) = (-64, 319);

#[test]
fn the_ranges() {
    assert_eq!(range(Dimension::Overworld), OVERWORLD);
    assert_eq!(range(Dimension::Nether), (0, 127));
    assert_eq!(range(Dimension::End), (0, 255));
}

#[test]
fn a_height_has_a_place_and_back() {
    for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
        let range = range(dim);
        for height in [96.0, 307.0, 384.0, 871.5] {
            for y in range.0..=range.1 {
                let at = place(y, range, height);
                assert!(at > 0.0 && at < height);
                assert_eq!(height_at(at, range, height), y);
            }
            assert_eq!(height_at(0.0, range, height), range.1);
            assert_eq!(height_at(height, range, height), range.0);
            assert_eq!(height_at(-8.0, range, height), range.1);
            assert_eq!(height_at(height + 8.0, range, height), range.0);
        }
    }
}

#[test]
fn bars_take_the_root_of_the_share() {
    let got = bars(&[1, 0, 4], 10, 6);
    let bar = |top, bottom, y, length| Bar {
        top,
        bottom,
        y,
        length,
    };
    assert_eq!(got, [bar(0.0, 2.0, 12, 1.0), bar(4.0, 6.0, 10, 0.5)]);
    assert!(bars(&[0, 0], 0, 10).is_empty());
}

#[test]
fn a_pixel_row_takes_the_largest_of_its_heights() {
    let got = bars(&[4, 1, 0, 16, 0, 0], 0, 3);
    let rows: Vec<_> = got.iter().map(|b| (b.top, b.y, b.length)).collect();
    // From the top: heights 5 and 4, then 3 and 2, then 1 and 0.
    assert_eq!(rows, [(1.0, 2, 1.0), (2.0, 0, 0.5)]);
    // Rows that share a height both show it.
    let got = bars(&[0, 9, 0], 0, 2);
    assert_eq!(got.len(), 2);
}

#[test]
fn counts_the_tops_in_view() {
    let mut columns = vec![NO_TOP; 512 * 512];
    columns[0] = 5;
    columns[1] = 5;
    columns[512] = 7;
    columns[513] = 400;
    let columns: Arc<[i16]> = columns.into();
    let mut asked = Vec::new();
    let counts = heights([-2, 0, 2, 2], OVERWORLD, |region| {
        asked.push(region.x);
        (region.x == 0).then(|| Arc::clone(&columns))
    });
    assert_eq!(asked, [-1, 0]);
    assert_eq!(counts[64 + 5], 2);
    assert_eq!(counts[64 + 7], 1);
    assert_eq!(counts.iter().sum::<u32>(), 3);
    // A wide view is sampled.
    let all: Arc<[i16]> = vec![0; 512 * 512].into();
    let counts = heights([0, 0, 4000, 4000], OVERWORLD, |_| Some(Arc::clone(&all)));
    assert_eq!(counts[64], 128 * 128);
}

#[test]
fn a_height_rests_before_it_is_shown() {
    let mut pending = None;
    choose(&mut pending, 70, 319, 1.0);
    choose(&mut pending, 70, 319, 1.2);
    assert_eq!(due(&mut pending, false, 1.24), None);
    assert_eq!(due(&mut pending, false, 1.25), Some(70));
    assert_eq!(pending, None);
    choose(&mut pending, 71, 70, 2.0);
    choose(&mut pending, 72, 70, 2.2);
    assert_eq!(due(&mut pending, false, 2.3), None);
    assert_eq!(due(&mut pending, true, 2.3), Some(72));
    choose(&mut pending, 73, 72, 3.0);
    choose(&mut pending, 72, 72, 3.1);
    assert_eq!(due(&mut pending, true, 4.0), None);
}

#[test]
fn the_field_takes_whole_numbers() {
    assert_eq!(entry("104", OVERWORLD), Some(104));
    assert_eq!(entry(" -12 ", OVERWORLD), Some(-12));
    assert_eq!(entry("1000", OVERWORLD), Some(319));
    assert_eq!(entry("-1000", OVERWORLD), Some(-64));
    assert_eq!(entry("99999999999999999999", OVERWORLD), Some(319));
    assert_eq!(entry("-99999999999999999999", OVERWORLD), Some(-64));
    for bad in ["", "-", "1.5", "12a", "+-1", "--1"] {
        assert_eq!(entry(bad, OVERWORLD), None, "{bad}");
    }
}

fn boxed(top: i32, bottom: i32) -> RenderBox {
    let mut held = RenderBox::new(crate::render_box::drawn([0, 0], [9, 9]));
    held.top.y = top;
    held.bottom.y = bottom;
    held
}

#[test]
fn a_line_is_held_only_near_it() {
    let lines = Some([100.0, 200.0]);
    let at = |y| held_line(y, 50.0, lines);
    assert_eq!(at(40.0), Some(Line::Cut));
    assert_eq!(at(60.0), Some(Line::Cut));
    assert_eq!(at(61.0), None);
    assert_eq!(at(150.0), None);
    assert_eq!(at(91.0), Some(Line::Top));
    assert_eq!(at(209.0), Some(Line::Bottom));
    assert_eq!(held_line(61.0, 50.0, None), None);
    assert_eq!(held_line(55.0, 50.0, None), Some(Line::Cut));
    // The nearest wins.
    assert_eq!(held_line(56.0, 50.0, Some([60.0, 200.0])), Some(Line::Top));
    // Hide above and a box line at one place.
    let same = |y| held_line(y, 100.0, lines);
    assert_eq!(same(97.0), Some(Line::Cut));
    assert_eq!(same(103.0), Some(Line::Top));
    let low = |y| held_line(y, 200.0, lines);
    assert_eq!(low(197.0), Some(Line::Cut));
    assert_eq!(low(203.0), Some(Line::Bottom));
    // Top and bottom at one place.
    let flat = |y| held_line(y, 0.0, Some([80.0, 80.0]));
    assert_eq!(flat(77.0), Some(Line::Top));
    assert_eq!(flat(83.0), Some(Line::Bottom));
    // All three.
    let all = |y| held_line(y, 80.0, Some([80.0, 80.0]));
    assert_eq!(all(77.0), Some(Line::Cut));
    assert_eq!(all(83.0), Some(Line::Bottom));
}

#[test]
fn box_heights_stop_at_each_other_and_at_the_range() {
    let mut held = boxed(100, 20);
    set_line(Line::Top, &mut held, -5, OVERWORLD);
    assert_eq!(held.top, Height { y: 20, set: true });
    assert!(!held.bottom.set);
    set_line(Line::Top, &mut held, 999, OVERWORLD);
    assert_eq!(held.top.y, 319);
    set_line(Line::Bottom, &mut held, 999, OVERWORLD);
    assert_eq!(held.bottom, Height { y: 319, set: true });
    set_line(Line::Bottom, &mut held, -999, OVERWORLD);
    assert_eq!(held.bottom.y, -64);
}

#[test]
fn a_typed_box_height_goes_to_the_nearest_allowed() {
    let edit = |line, text: &str, old| Cut {
        edit: Some(Edit {
            line,
            text: text.to_string(),
            old: Height { y: old, set: false },
            fresh: false,
        }),
        ..Cut::default()
    };
    let mut held = boxed(100, 20);
    assert_eq!(
        edit(Line::Top, "5", 100).finish(OVERWORLD, Some(&mut held)),
        None
    );
    assert_eq!(held.top, Height { y: 20, set: true });
    // Unchanged or not a number: not the user's choice.
    for text in ["20", "x"] {
        let mut held = boxed(100, 20);
        edit(Line::Bottom, text, 20).finish(OVERWORLD, Some(&mut held));
        assert_eq!(held, boxed(100, 20), "{text}");
    }
    // Escape takes back what the arrows did.
    let mut held = boxed(101, 20);
    held.top.set = true;
    edit(Line::Top, "101", 100).commit(OVERWORLD, Some(&mut held), true);
    assert_eq!(held, boxed(100, 20));
    assert_eq!(
        edit(Line::Cut, "999", 70).finish(OVERWORLD, None),
        Some(319)
    );
}

#[test]
fn fields_are_pushed_apart_the_least() {
    let got = |wanted: &[f32]| apart(wanted, 20.0, 400.0);
    assert_eq!(got(&[100.0]), [100.0]);
    assert_eq!(got(&[100.0, 200.0, 300.0]), [100.0, 200.0, 300.0]);
    assert_eq!(got(&[100.0, 100.0]), [81.0, 119.0]);
    // Equal places keep the order given.
    assert_eq!(got(&[100.0, 100.0, 100.0]), [62.0, 100.0, 138.0]);
    assert_eq!(got(&[200.0, 100.0, 110.0]), [200.0, 86.0, 124.0]);
    assert_eq!(got(&[20.0, 20.0, 25.0]), [20.0, 58.0, 96.0]);
    assert_eq!(got(&[400.0, 400.0, 390.0]), [362.0, 400.0, 324.0]);
    // One alone is held inside.
    assert_eq!(got(&[5.0]), [20.0]);
    assert_eq!(got(&[500.0]), [400.0]);
}

#[test]
fn dimensions_keep_their_places() {
    use Dimension::{End, Nether, Overworld};
    let mut places = Places::default();
    assert_eq!(
        places.go(Overworld, [800.0, -100.0], Nether),
        [100.0, -12.5]
    );
    assert_eq!(places.go(Nether, [-20.0, 4.0], Overworld), [-160.0, 32.0]);
    assert_eq!(places.go(Overworld, [640.0, -8.0], End), [0.0, 0.0]);
    assert_eq!(places.go(End, [50.0, 60.0], Overworld), [640.0, -8.0]);
    assert_eq!(places.go(Overworld, [640.0, -8.0], End), [50.0, 60.0]);
    assert_eq!(places.go(End, [50.0, 60.0], Nether), [80.0, -1.0]);
    let mut from_end = Places::default();
    assert_eq!(from_end.go(End, [5.0, 5.0], Nether), [0.0, 0.0]);
}

/// A scale of one point a height, from the top at 22 down.
struct Scale {
    ctx: egui::Context,
    cut: Cut,
    applied: i32,
    held: Option<RenderBox>,
    range: (i32, i32),
    counts: Vec<u32>,
    drawn: Vec<String>,
    follows: bool,
    time: f64,
}

/// Where the middle of a height lies on the test's scale.
fn on_scale(y: i32) -> Pos2 {
    pos2(60.0, 22.5 + (319 - y) as f32)
}

impl Scale {
    fn new(follows: bool) -> Scale {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut scale = Scale {
            ctx,
            cut: Cut::default(),
            applied: 319,
            held: None,
            range: OVERWORLD,
            counts: Vec::new(),
            drawn: Vec::new(),
            follows,
            time: 1.0,
        };
        scale.frame(Vec::new());
        scale
    }

    /// The height a frame with these events gives the map.
    fn frame(&mut self, events: Vec<egui::Event>) -> Option<i32> {
        self.time += 0.02;
        let raw = egui::RawInput {
            events,
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 500.0))),
            ..egui::RawInput::default()
        };
        let mut got = None;
        let ctx = self.ctx.clone();
        self.drawn.clear();
        let mut output = ctx.run_ui(raw, |root| {
            let region = Rect::from_min_size(Pos2::ZERO, vec2(260.0, 428.0));
            let held = self.held.as_mut();
            got = self.cut.ui(
                root,
                region,
                self.range,
                self.applied,
                &self.counts,
                held,
                self.follows,
                &mut self.drawn,
            );
        });
        // Nothing is painted, so the font textures are not wanted.
        output.textures_delta.clear();
        self.applied = got.unwrap_or(self.applied);
        got
    }

    fn point(&mut self, at: Pos2) -> Option<i32> {
        self.frame(vec![egui::Event::PointerMoved(at)])
    }

    fn button(&mut self, at: Pos2, pressed: bool) -> Option<i32> {
        self.frame(vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    fn wheel(&mut self, lines: f32, shift: bool) -> Option<i32> {
        self.frame(vec![turn(lines, shift)])
    }
}

fn turn(lines: f32, shift: bool) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: if shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        },
    }
}

#[test]
fn a_notch_is_one_height_and_ten_with_shift() {
    let mut sum = 0.0;
    assert_eq!(notches(&mut sum, &[turn(1.0, false)], false), 1);
    assert_eq!(notches(&mut sum, &[turn(-1.0, true)], false), -10);
    assert_eq!(notches(&mut sum, &[turn(-2.0, false)], true), -20);

    let mut scale = Scale::new(true);
    scale.point(on_scale(200));
    assert_eq!(scale.wheel(1.0, false), None, "already at the highest");
    assert_eq!(scale.wheel(-1.0, false), Some(318));
    assert!(scale.cut.changing() && scale.cut.used());
    assert_eq!(scale.wheel(-1.0, true), Some(308));
    assert_eq!(scale.wheel(1.0, false), Some(309));
    for _ in 0..50 {
        scale.wheel(-1.0, true);
    }
    assert_eq!(scale.applied, -64);
    // A moment later it is no longer being changed.
    scale.time += 1.0;
    scale.frame(Vec::new());
    assert!(!scale.cut.changing() && scale.cut.used());
    // Beside the scale the wheel does nothing to it.
    scale.point(pos2(200.0, 200.0));
    assert_eq!(scale.wheel(1.0, false), None);
    assert!(!scale.cut.used());
}

#[test]
fn the_wheel_moves_the_line_near_the_pointer() {
    let mut scale = Scale::new(true);
    scale.held = Some(boxed(100, 20));
    scale.point(on_scale(103));
    assert_eq!(scale.wheel(1.0, false), None);
    scale.point(on_scale(17));
    assert_eq!(scale.wheel(-1.0, true), None);
    let held = scale.held.unwrap();
    assert_eq!((held.top.y, held.bottom.y), (101, 10));
    assert!(!scale.cut.changing(), "a box line is not the map's height");
    // Away from all lines it is "Hide above".
    scale.point(on_scale(200));
    assert_eq!(scale.wheel(-1.0, false), Some(318));
}

#[test]
fn a_drag_gives_each_height_once_and_at_once() {
    let mut scale = Scale::new(true);
    let mut got = Vec::new();
    scale.point(on_scale(319));
    got.extend(scale.button(on_scale(319), true));
    for y in [300, 300, 290, 290, 250, 260] {
        got.extend(scale.point(on_scale(y)));
        assert!(scale.cut.changing());
    }
    got.extend(scale.button(on_scale(260), false));
    got.extend(scale.frame(Vec::new()));
    assert_eq!(got, [300, 290, 250, 260]);
    assert!(!scale.cut.changing());
}

#[test]
fn a_view_that_does_not_follow_waits_for_the_rest() {
    let mut scale = Scale::new(false);
    scale.point(on_scale(200));
    assert_eq!(scale.wheel(-1.0, false), None);
    assert_eq!(scale.wheel(-1.0, false), None);
    scale.time += REST;
    assert_eq!(scale.frame(Vec::new()), Some(317));
    assert!(!scale.cut.changing());
}

#[test]
fn the_wheel_over_the_scale_is_not_over_the_map() {
    let below = Rect::from_min_size(pos2(0.0, 40.0), vec2(1280.0, 760.0));
    let areas = crate::areas::Areas::of(below, 1.0);
    let left = areas.side.shrink(theme::SIDE_PADDING).left() - GRAB;
    assert!(left > areas.main.right());
}

#[test]
fn a_held_arrow_key_follows_at_once() {
    let mut scale = Scale::new(true);
    let field = egui::Id::unique(("cut field", "Hide above"));
    scale.ctx.memory_mut(|m| m.request_focus(field));
    scale.frame(Vec::new());
    let down = |pressed, repeat, modifiers| egui::Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed,
        repeat,
        modifiers,
    };
    let plain = egui::Modifiers::NONE;
    assert_eq!(scale.frame(vec![down(true, false, plain)]), Some(318));
    assert_eq!(scale.frame(vec![down(true, true, plain)]), Some(317));
    let big = egui::Modifiers::SHIFT;
    assert_eq!(scale.frame(vec![down(true, true, big)]), Some(307));
    // Still held before the next repeat: still being changed.
    scale.time += 2.0 * SETTLE;
    assert_eq!(scale.frame(Vec::new()), None);
    assert!(scale.cut.changing() && scale.cut.used());
    scale.frame(vec![down(false, false, plain)]);
    assert!(!scale.cut.changing());
}

#[test]
fn home_on_the_map_is_where_each_dimension_first_showed() {
    let level = |p| MapLevel::new(1, p).unwrap();
    let mut places = Places::default();
    let first = (level(1), [10.0, -4.0]);
    assert_eq!(places.home(Dimension::Overworld, first), first);
    let later = (level(8), [500.0, 500.0]);
    assert_eq!(places.home(Dimension::Overworld, later), first);
    assert_eq!(places.home(Dimension::End, later), later);
}

/// The middle of a control that is there now.
fn control(scale: &mut Scale, id: egui::Id) -> Option<Pos2> {
    // What egui tells of may be two frames old.
    scale.frame(Vec::new());
    scale.frame(Vec::new());
    scale.ctx.read_response(id).map(|r| r.rect.center())
}

#[test]
fn a_handle_takes_its_line_at_every_display_scale() {
    let scale = Rect::from_min_size(pos2(16.0, 40.0), vec2(120.0, 384.0));
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        let held = |x, y, cut, boxed| handles::held_at(pos2(x, y), ppp, scale, cut, boxed);
        let [left, right] = [scale.left(), scale.right()];
        let same = Some([100.0, 100.0]);
        for y in [96.0, 100.0, 104.0] {
            assert_eq!(held(left, y, 100.0, same), Some(Line::Cut));
            assert_ne!(held(right, y, 100.0, same), Some(Line::Cut));
        }
        // Another line is nearer.
        assert_eq!(
            held(left, 104.0, 100.0, Some([104.0, 200.0])),
            Some(Line::Cut)
        );
        assert_eq!(
            held(right, 104.0, 104.0, Some([100.0, 200.0])),
            Some(Line::Top)
        );
        // Two handles of the box that overlap: the nearer, or by the side of their middle.
        assert_eq!(held(right, 97.0, 300.0, same), Some(Line::Top));
        assert_eq!(held(right, 103.0, 300.0, same), Some(Line::Bottom));
        assert_eq!(
            held(right, 99.0, 300.0, Some([98.0, 102.0])),
            Some(Line::Top)
        );
        // Away from the handles nothing is different.
        for y in [97.0, 103.0, 150.0] {
            assert_eq!(held(70.0, y, 100.0, same), held_line(y, 100.0, same));
        }
    }
}

#[test]
fn both_handles_can_be_taken_at_one_height() {
    for (x, moved) in [(1.0, Line::Cut), (119.0, Line::Top)] {
        let mut scale = Scale::new(true);
        scale.applied = 100;
        scale.held = Some(boxed(100, 100));
        let from = pos2(x, on_scale(101).y);
        let to = pos2(x, on_scale(150).y);
        scale.point(from);
        scale.button(from, true);
        scale.point(to);
        scale.button(to, false);
        let held = scale.held.unwrap();
        let cut = if moved == Line::Cut { 150 } else { 100 };
        let top = if moved == Line::Top { 150 } else { 100 };
        assert_eq!((scale.applied, held.top.y, held.bottom.y), (cut, top, 100));
    }
    // The wheel over a handle moves its line, though another is as near.
    let mut scale = Scale::new(true);
    scale.applied = 100;
    scale.held = Some(boxed(100, 20));
    scale.point(pos2(119.0, on_scale(100).y - 3.0));
    scale.wheel(1.0, false);
    assert_eq!((scale.applied, scale.held.unwrap().top.y), (100, 101));
}

#[test]
fn the_x_shows_all_blocks() {
    for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
        let range = range(dim);
        let mut scale = Scale::new(true);
        scale.range = range;
        scale.applied = range.1;
        scale.frame(Vec::new());
        assert_eq!(
            control(&mut scale, handles::cross_id()),
            None,
            "nothing hidden"
        );
        scale.applied = 40;
        scale.held = Some(boxed(60, 20));
        scale.frame(Vec::new());
        let at = control(&mut scale, handles::cross_id()).unwrap();
        assert_eq!(scale.point(at), None);
        assert!(scale.drawn.iter().any(|d| d == "Show all blocks"));
        scale.button(at, true);
        assert_eq!(scale.button(at, false), Some(range.1));
        assert_eq!(control(&mut scale, handles::cross_id()), None);
        assert_eq!(scale.held, Some(boxed(60, 20)), "the box stays");
    }
}

#[test]
fn the_x_is_reached_by_the_keyboard_and_not_there_while_editing() {
    let number = egui::Id::unique(("cut field", "Hide above"));
    for key in [Key::Enter, Key::Space] {
        let mut scale = Scale::new(true);
        scale.applied = 40;
        scale.frame(Vec::new());
        scale
            .ctx
            .memory_mut(|m| m.request_focus(handles::cross_id()));
        scale.frame(Vec::new());
        let press = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(scale.frame(vec![press]), Some(319), "{key:?}");
        assert!(scale.ctx.memory(|m| m.has_focus(number)));
    }
    let mut scale = Scale::new(true);
    scale.applied = 40;
    scale.frame(Vec::new());
    let at = control(&mut scale, number).unwrap();
    scale.point(at);
    scale.button(at, true);
    scale.button(at, false);
    scale.frame(Vec::new());
    assert!(scale.cut.editing());
    assert_eq!(control(&mut scale, handles::cross_id()), None);
}

const DRAG_TEXT: &str = "Drag the line down to look under roofs";
const COMMON_TEXT: &str = "Most common height in view: 62";

/// A scale with 97 columns at height 62 and 3 at height 86.
fn with_land() -> Scale {
    let mut scale = Scale::new(true);
    scale.counts = vec![0; 384];
    scale.counts[64 + 62] = 97;
    scale.counts[64 + 86] = 3;
    scale.frame(Vec::new());
    scale
}

fn says(scale: &Scale, words: &str) -> bool {
    scale.drawn.iter().any(|d| d == words)
}

#[test]
fn the_texts_are_there_only_while_nothing_is_hidden_and_without_a_box() {
    let mut scale = with_land();
    assert!(says(&scale, DRAG_TEXT) && says(&scale, COMMON_TEXT));
    scale.applied = 318;
    scale.frame(Vec::new());
    assert!(!says(&scale, DRAG_TEXT) && !says(&scale, COMMON_TEXT));
    scale.applied = 319;
    scale.held = Some(boxed(100, 20));
    scale.frame(Vec::new());
    assert!(!says(&scale, DRAG_TEXT) && !says(&scale, COMMON_TEXT));
    // Nothing counted: only the first.
    let mut scale = Scale::new(true);
    scale.frame(Vec::new());
    assert!(says(&scale, DRAG_TEXT));
    assert!(!scale.drawn.iter().any(|d| d.starts_with("Most common")));
}

#[test]
fn a_bar_says_its_share_where_no_line_would_be_taken() {
    let bar = "Height 86: 3.0% of the land in view";
    let mut scale = with_land();
    scale.point(on_scale(86));
    assert!(says(&scale, bar));
    assert!(!says(&scale, notes::CUT_HINT));
    // No land there.
    scale.point(on_scale(200));
    assert!(!scale.drawn.iter().any(|d| d.starts_with("Height ")));
    // The line is taken there.
    scale.applied = 86;
    scale.point(on_scale(86));
    assert!(!says(&scale, bar) && says(&scale, notes::CUT_HINT));
    // A line of the box too, which has no hint.
    scale.applied = 319;
    scale.held = Some(boxed(86, 20));
    scale.point(on_scale(86));
    assert!(!says(&scale, bar) && !says(&scale, notes::CUT_HINT));
    // A button is held.
    scale.held = None;
    scale.point(on_scale(200));
    scale.button(on_scale(200), true);
    scale.point(on_scale(86));
    assert!(!says(&scale, bar));
}

#[test]
fn the_line_and_its_label_say_what_they_do() {
    let mut scale = with_land();
    scale.point(on_scale(319));
    assert!(says(&scale, notes::CUT_HINT));
    // On the label, left of the field in the test's region of 260.
    scale.point(pos2(260.0 - FIELD.x - 20.0, 22.0 + FIELD.y / 2.0));
    assert!(says(&scale, notes::CUT_HINT));
    scale.button(on_scale(319), true);
    assert!(!says(&scale, notes::CUT_HINT), "held");
}
