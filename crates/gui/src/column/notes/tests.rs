use eframe::egui::vec2;

use super::*;

#[test]
fn the_most_common_height() {
    assert_eq!(most_common(&[1, 5, 2], -64), Some(-63));
    assert_eq!(most_common(&[5, 1, 5, 0], -64), Some(-62));
    assert_eq!(most_common(&[0, 0, 0], -64), None);
    assert_eq!(most_common(&[], 0), None);
    let mut nether = vec![0; 128];
    nether[127] = 3;
    nether[31] = 2;
    assert_eq!(most_common(&nether, 0), Some(127));
}

#[test]
fn the_words_of_a_bar() {
    let part = |columns, total| share(86, columns, total);
    assert_eq!(part(0, 100), None);
    assert_eq!(part(0, 0), None);
    let says = |part: &str| Some(format!("Height 86: {part} of the land in view"));
    // Of 10 000, so a column is 0.01%.
    for (columns, words) in [
        (4, "less than 0.1%"),
        (5, "0.1%"),
        (60, "0.6%"),
        (200, "2.0%"),
        (994, "9.9%"),
        (995, "10%"),
        (1000, "10%"),
        (1449, "14%"),
        (10_000, "100%"),
    ] {
        assert_eq!(part(columns, 10_000), says(words), "{columns}");
    }
}

#[test]
fn a_row_is_about_its_fullest_height() {
    // A row for each height and more: from the top, 2 then 1 then 0.
    let counts = [4, 0, 2];
    let got: Vec<_> = (0..6).map(|row| pointed(&counts, 6, row)).collect();
    assert_eq!(got, [Some(2), Some(2), None, None, Some(0), Some(0)]);
    assert_eq!(pointed(&counts, 6, 6), None);
    // Several heights to a row.
    let counts = [4, 1, 0, 16, 5, 5];
    assert_eq!(pointed(&counts, 3, 0), Some(5));
    assert_eq!(pointed(&counts, 3, 1), Some(3));
    assert_eq!(pointed(&counts, 3, 2), Some(0));
    assert_eq!(pointed(&[0, 0], 1, 0), None);
    assert_eq!(pointed(&[], 10, 0), None);
}

/// The texts of a scale `height` high from 100 down, its field at the top and the longest bar
/// at the part `bar` of it.
fn shown(height: f32, bar: f32) -> [Option<f32>; 2] {
    let scale = Rect::from_min_size(pos2(0.0, 100.0), vec2(120.0, height));
    places(scale, [117.0, 134.0], Some(100.0 + bar * height))
}

#[test]
fn a_low_scale_leaves_out_the_second_text_and_then_the_first() {
    let both = |height| shown(height, 0.67).map(|t| t.is_some());
    assert_eq!(both(384.0), [true, true]);
    assert_eq!(both(120.0), [true, false]);
    assert_eq!(both(78.0), [true, false]);
    assert_eq!(both(77.0), [false, false]);
    // It touches the first text, then it does not.
    assert_eq!(shown(400.0, 96.0 / 400.0)[1], None);
    assert_eq!(shown(400.0, 97.0 / 400.0)[1], Some(197.0));
    // Without the first it may not touch the field.
    assert_eq!(shown(74.0, 1.0), [None, Some(156.0)]);
    assert_eq!(shown(70.0, 1.0), [None, None]);
}

#[test]
fn the_second_text_stays_within_the_scale() {
    assert_eq!(shown(384.0, 0.5)[1], Some(292.0));
    assert_eq!(shown(384.0, 1.0)[1], Some(466.0));
    // At the top it would cover what is there, so it is not moved below.
    assert_eq!(shown(384.0, 0.0)[1], None);
    let scale = Rect::from_min_size(pos2(0.0, 100.0), vec2(120.0, 384.0));
    let free = places(scale, [20.0, 37.0], Some(100.0));
    assert_eq!(free[1], Some(118.0));
}

#[test]
fn a_hint_leaves_the_label_and_the_field_free() {
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::fonts::system_fonts().unwrap());
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 500.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..egui::RawInput::default()
    };
    let mut moved = 0;
    let mut output = ctx.run_ui(raw, |ui| {
        let painter = ui.painter();
        // The field at the top, in the middle, at the bottom and at the window's end.
        for middle in [39.0, 250.0, 420.0, 483.0] {
            let field = Rect::from_center_size(pos2(347.0, middle), vec2(66.0, 34.0));
            let label = Rect::from_min_max(pos2(236.0, middle - 9.0), pos2(306.0, middle + 9.0));
            for down in -40..=40 {
                let at = pos2(60.0, middle + down as f32);
                if !screen.contains(at) {
                    continue;
                }
                let under = anchor(painter, at, 380.0, [label, field], CUT_HINT);
                let (plate, _) = tip_plate(painter, under, CUT_HINT);
                assert!(!plate.intersects(label), "{middle} {down}");
                assert!(!plate.intersects(field), "{middle} {down}");
                assert!(screen.contains_rect(plate), "{middle} {down}");
                if under == field {
                    moved += 1;
                    let below = plate.top() > field.bottom();
                    assert_eq!(below, middle < 450.0, "{middle} {down}");
                }
            }
        }
    });
    // Nothing is painted, so the font textures are not wanted.
    output.textures_delta.clear();
    assert!(moved > 0);
}
