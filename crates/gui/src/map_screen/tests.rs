use eframe::egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};

use super::places::{land_near, opening_centre, share, wheel_levels};
use super::*;

fn wheel(unit: MouseWheelUnit, y: f32) -> Event {
    Event::MouseWheel {
        unit,
        delta: vec2(0.0, y),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn wheel_and_pinch_add_up_to_levels() {
    let mut sum = 0.0;
    let line = |y| wheel(MouseWheelUnit::Line, y);
    let point = |y| wheel(MouseWheelUnit::Point, y);
    assert_eq!(wheel_levels(&mut sum, &[line(1.0)]), 1);
    // With Ctrl held egui zooms, but the wheel's own event still arrives and counts.
    let mut with_ctrl = line(1.0);
    if let Event::MouseWheel { modifiers, .. } = &mut with_ctrl {
        *modifiers = Modifiers::CTRL;
    }
    assert_eq!(wheel_levels(&mut sum, &[with_ctrl]), 1);
    assert_eq!(wheel_levels(&mut sum, &[line(-1.0), line(-1.0)]), -2);
    assert_eq!(wheel_levels(&mut sum, &[point(20.0), point(20.0)]), 0);
    assert_eq!(wheel_levels(&mut sum, &[point(20.0)]), 1);
    sum = 0.0;
    assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(1.5)]), 0);
    assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(1.5)]), 1);
    sum = 0.0;
    assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(0.25)]), -2);
}

#[test]
fn a_world_opens_at_its_spawn_or_nearest_chunk() {
    let chunks = [ChunkPos { x: 0, z: 0 }, ChunkPos { x: 9, z: 0 }];
    let bounds = [0, 0, 160, 16];
    let level = MapLevel::ONE;
    let centre = |spawn| opening_centre(spawn, bounds, &chunks, level, [100, 100]);
    assert_eq!(centre(Some([5, 6])), [5, 6]);
    assert_eq!(centre(Some([100_000, 0])), [152, 8]);
    assert_eq!(centre(Some([-100_000, 0])), [8, 8]);
    // Without a spawn point, the middle of the bounds if a chunk is in view there.
    let wide = opening_centre(None, bounds, &chunks, level, [200, 100]);
    assert_eq!(wide, [80, 8]);
    // Two chunks are equally near; the first one is taken.
    assert_eq!(centre(None), [8, 8]);
    assert_eq!(opening_centre(None, [0; 4], &[], level, [10, 10]), [0, 0]);
}

#[test]
fn a_world_opened_again_is_where_it_was() {
    let first = |resume| first_view(resume, Some([5, 6]), [0; 4], &[], [101, 80]);
    let mut left = first(None);
    left.drag([-333.0, 47.0]);
    left.zoom(2, [10.0, 20.0], 0.0);
    let again = first(Some((left.level(), left.centre())));
    assert_eq!(again.level(), left.level());
    assert_eq!(again.origin(), left.origin());
}

#[test]
fn a_box_without_a_click_is_made_on_land() {
    let chunks = [ChunkPos { x: 0, z: 0 }, ChunkPos { x: 9, z: 0 }];
    let bounds = [0, 0, 160, 16];
    let near = |area, middle, spawn| land_near(&chunks, area, middle, spawn, bounds);
    // The middle of the view itself.
    assert_eq!(near([0, 0, 100, 100], [3, 4], None), Some([3, 4]));
    // Else the nearest land in view, a block that is in view.
    assert_eq!(near([0, 0, 100, 100], [40, 4], None), Some([15, 4]));
    assert_eq!(near([10, 0, 150, 100], [60, 50], None), Some([15, 15]));
    assert_eq!(near([100, 0, 150, 16], [120, 4], None), Some([144, 4]));
    // Nothing in view: the spawn, if there is land, else the middle of the world's land.
    let away = [1000, 1000, 1100, 1100];
    assert_eq!(near(away, [1050, 1050], Some([150, 6])), Some([150, 6]));
    assert_eq!(near(away, [1050, 1050], Some([60, 6])), Some([8, 8]));
    assert_eq!(near(away, [1050, 1050], None), Some([8, 8]));
    assert_eq!(land_near(&[], away, [0, 0], None, [0; 4]), None);
}

#[test]
fn a_box_reads_with_its_heights() {
    let mut held = RenderBox::new(crate::render_box::drawn([-2, 3], [5, 9]));
    (held.bottom.y, held.top.y) = (-8, 70);
    assert_eq!(box_text(held.scene_box()), "-2 -8 3 6 71 10");
}

#[test]
fn progress_is_the_finished_share() {
    assert_eq!(share(None, 0), 0.0);
    assert_eq!(share(None, 8), 0.0);
    assert_eq!(share(Some(8), 8), 0.0);
    assert_eq!(share(Some(2), 8), 0.75);
    assert_eq!(share(Some(0), 0), 0.0);
}
