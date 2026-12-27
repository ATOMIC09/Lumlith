use super::*;

const SIZE: [u32; 2] = [1001, 700];
const FRAME: f64 = 1.0 / 60.0;

fn flight(view: &MapView) -> Flight {
    match view.motion {
        Some(Motion::Flight(f)) => f,
        _ => panic!("no flight"),
    }
}

/// A view at a pixel a block that flies from the origin to `to`.
fn flown(to: [f64; 2]) -> MapView {
    let mut view = MapView::new(MapLevel::ONE, [0, 0], SIZE);
    view.fly_to(MapLevel::ONE, to, 1.0);
    view
}

fn middle(view: &MapView, now: f64) -> [f64; 2] {
    view.point_at([500.5, 350.0], now)
}

#[test]
fn a_flight_starts_and_ends_exactly_at_both_views() {
    let start = MapView::new(MapLevel::ALL[2], [-40, 90], SIZE);
    let mut view = start.clone();
    view.fly_to(MapLevel::ONE, [5000.0, -3000.0], 1.0);
    let end = MapView::new(MapLevel::ONE, [5000, -3000], SIZE);
    assert_eq!((view.level(), view.origin()), (end.level(), end.origin()));
    for at in [[0.0, 0.0], [1001.0, 700.0]] {
        let (a, b) = (view.point_at(at, 1.0), start.point_at(at, 1.0));
        assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
        assert_eq!(view.point_at(at, 3.0), end.point_at(at, 3.0));
    }
    // Just before the end it is there but for a pixel.
    let last = 1.0 + flight(&view).seconds - 1e-9;
    let (a, b) = (
        view.point_at([0.0, 0.0], last),
        end.point_at([0.0, 0.0], 0.0),
    );
    assert!((a[0] - b[0]).abs() < 1.0 && (a[1] - b[1]).abs() < 1.0);
    assert!(view.moving(last) && !view.moving(last + 1e-6));
}

/// The highest speed of the pan in views a second and of the zoom in levels a second.
fn speeds(view: &MapView) -> [f64; 2] {
    let mut most = [0.0f64; 2];
    let mut now = 1.0;
    while view.moving(now) {
        // Not past the end, where the resting view is rounded to whole pixels.
        let next = (now + FRAME).min(1.0 + flight(view).seconds - 1e-9);
        if next <= now {
            break;
        }
        let (was, is) = (view.shown(now), view.shown(next));
        let (a, b) = (middle(view, now), middle(view, next));
        let s = was.scale.min(is.scale);
        let pan = ((a[0] - b[0]) * s / 1001.0).hypot((a[1] - b[1]) * s / 700.0);
        let zoom = (is.scale / was.scale).log2().abs();
        most = [most[0].max(pan / FRAME), most[1].max(zoom / FRAME)];
        now = next;
    }
    most
}

#[test]
fn the_middle_of_a_far_flight_has_both_ends_on_screen() {
    for to in [[1800.0, 0.0], [-900.0, 1100.0]] {
        let view = flown(to);
        let halfway = 1.0 + flight(&view).seconds / 2.0;
        for end in [[0.0, 0.0], to] {
            let [x, z] = view.pixel_of(end, halfway);
            assert!((0.0..=1001.0).contains(&x), "{to:?} {x}");
            assert!((0.0..=700.0).contains(&z), "{to:?} {z}");
        }
    }
}

#[test]
fn no_flight_is_faster_than_the_limits_and_none_goes_far_out() {
    let mut most = [0.0f64; 2];
    for level in [MapLevel::ONE, MapLevel::ALL[2]] {
        for to in [30.0, 500.0, 900.0, 1500.0, 2500.0, 3500.0, 5000.0] {
            for way in [[to, 0.0], [-to / 2.0, to / 3.0]] {
                let mut view = MapView::new(level, [0, 0], SIZE);
                view.fly_to(level, way, 1.0);
                let f = flight(&view);
                if f.fade {
                    continue;
                }
                let [pan, zoom] = speeds(&view);
                assert!(pan <= MOST_PAN * 1.01, "{way:?} {pan}");
                assert!(zoom <= MOST_ZOOM * 1.01, "{way:?} {zoom}");
                most = [most[0].max(pan), most[1].max(zoom)];
                assert!(f.out <= MOST_OUT && f.seconds <= FAR[1], "{way:?}");
                for t in [0.0, 0.3, 0.5, 0.8] {
                    assert!(view.shown(1.0 + t * f.seconds).scale * 4.001 >= scale(level));
                }
            }
        }
    }
    println!("highest: {:.2} views/s, {:.2} levels/s", most[0], most[1]);
}

#[test]
fn a_flight_starts_and_ends_at_rest() {
    let view = flown([2500.0, 0.0]);
    let f = flight(&view);
    for (a, b) in [(0.0, 0.01), (0.99, 1.0)] {
        let (a, b) = (f.shown(a, SIZE), f.shown(b, SIZE));
        assert!((a.corner[0] - b.corner[0]).abs() * a.scale < 1.0);
        assert!((a.scale / b.scale).log2().abs() < 0.01);
    }
}

#[test]
fn a_way_too_long_to_look_at_fades_and_does_not_move() {
    let view = flown([30_000.0, 0.0]);
    assert!(flight(&view).fade && view.way(1.1).is_empty());
    let end = MapView::new(MapLevel::ONE, [30_000, 0], SIZE);
    let start = MapView::new(MapLevel::ONE, [0, 0], SIZE);
    for (now, at_rest, veil) in [(1.0, &start, 0.0), (1.1, &start, 0.5), (1.25, &end, 0.5)] {
        assert_eq!(middle(&view, now), middle(at_rest, 0.0));
        assert!(
            (view.veil(now) - veil).abs() < 0.15,
            "{now} {}",
            view.veil(now)
        );
    }
    assert!(!view.moving(1.0 + FADE + 0.001) && view.veil(2.0) == 0.0);
    // From far out to close: more levels than the zoom can go through in time.
    let mut view = MapView::new(MapLevel::ALL[MapLevel::ALL.len() - 1], [0, 0], SIZE);
    view.fly_to(MapLevel::ONE, [0.0, 0.0], 1.0);
    assert!(flight(&view).fade);
}

#[test]
fn a_near_flight_stays_at_its_zoom() {
    let view = flown([900.0, -500.0]);
    let f = flight(&view);
    assert!(!f.far && !f.fade && f.out == 0.0);
    for i in 0..=20 {
        assert!((view.shown(1.0 + f64::from(i) * 0.05).scale - 1.0).abs() < 1e-9);
    }
    assert!(view.way(1.1).is_empty());
}

#[test]
fn the_time_is_within_its_limits() {
    for x in [20.0, 500.0] {
        let seconds = flight(&flown([x, 0.0])).seconds;
        assert!((NEAR[0]..=NEAR[1]).contains(&seconds), "{x} {seconds}");
    }
    for x in [1700.0, 3000.0, 5000.0] {
        let f = flight(&flown([x, 0.0]));
        assert!(!f.fade && (FAR[0]..=FAR[1]).contains(&f.seconds), "{x}");
    }
    assert!(flight(&flown([1700.0, 0.0])).seconds < flight(&flown([3000.0, 0.0])).seconds);
    assert_eq!(flight(&flown([3e7, 0.0])).seconds, FADE);
}

#[test]
fn a_far_flight_has_a_few_coarse_tiles_over_its_way() {
    let view = flown([3000.0, 800.0]);
    let tiles = view.way(1.1);
    assert!(!tiles.is_empty() && tiles.len() <= WAY_TILES);
    assert!(tiles.iter().all(|k| scale(k.level) < 1.0));
    for point in [[0.0, 0.0], [2500.0, 400.0], [3000.0, 800.0]] {
        assert!(tiles.iter().any(|k| {
            let [x0, z0, x1, z1] = k.area().map(f64::from);
            (x0..x1).contains(&point[0]) && (z0..z1).contains(&point[1])
        }));
    }
    assert!(view.way(4.0).is_empty());
    assert!(flown([3e7, -3e7]).way(1.1).len() <= WAY_TILES);
}

#[test]
fn a_drag_in_the_middle_keeps_the_middle_that_was_shown() {
    let mut view = flown([3000.0, 0.0]);
    let now = 1.0 + flight(&view).seconds * 0.4;
    let (kept, was) = (middle(&view, now), view.shown(now).scale);
    view.halt(now);
    assert_eq!(view.level(), nearest_level(was));
    assert!((view.shown(now).scale - was).abs() < 1e-9);
    for later in [now, now + 0.06, now + 1.0] {
        let [x, z] = middle(&view, later);
        assert!((x - kept[0]).abs() * was < 4.0 && (z - kept[1]).abs() * was < 4.0);
    }
    view.drag([10.0, 0.0]);
    assert!(!view.moving(now + 0.01));
    assert!((view.centre()[0] - kept[0]).abs() < 30.0 / scale(view.level()));
}

#[test]
fn a_second_flight_begins_where_the_first_was() {
    let mut view = flown([3000.0, 0.0]);
    let (under, was) = (middle(&view, 1.3), view.shown(1.3).scale);
    view.fly_to(MapLevel::ONE, [-200.0, 900.0], 1.3);
    assert!((view.shown(1.3).scale - was).abs() < 1e-9);
    let [x, z] = middle(&view, 1.3);
    assert!((x - under[0]).abs() < 1e-6 && (z - under[1]).abs() < 1e-6);
}

#[test]
fn a_zoom_during_a_flight_goes_on_from_the_level_shown() {
    let mut view = flown([3000.0, 0.0]);
    let shown = view.shown_level(2.0);
    assert!(scale(shown) < 1.0);
    view.zoom(1, [10.0, 10.0], 2.0);
    assert!(scale(view.level()) > scale(shown));
    assert!(scale(view.level()) < 1.0 || scale(shown) >= 0.5);
}
