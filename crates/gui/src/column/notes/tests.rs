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
    assert_eq!(part(1, 101), says("less than 1%"));
    assert_eq!(part(1, 100), says("1%"));
    assert_eq!(part(3, 100), says("3%"));
    assert_eq!(part(7, 7), says("100%"));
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
