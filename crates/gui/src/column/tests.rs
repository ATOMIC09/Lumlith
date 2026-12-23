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
