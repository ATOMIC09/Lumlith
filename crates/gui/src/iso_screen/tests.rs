use map::TileKey;

use super::*;
use crate::map_layers::Draw;

#[test]
fn any_block_of_the_world_can_be_the_middle() {
    let range = column::range(Dimension::Overworld);
    for yaw in [45.0, 135.0, 225.0, 315.0] {
        let plane = IsoPlane::new(yaw);
        let [u0, v0, u1, v1] = plane_bounds(plane, [-100, 40, 300, 90], range);
        for y in [-64.0, -61.0, GROUND, 320.0] {
            for x in [-100.0, 100.0, 300.0] {
                for z in [40.0, 90.0] {
                    let [u, v] = plane.to_plane([x, y, z]);
                    assert!(f64::from(u0) <= u && u <= f64::from(u1));
                    assert!(f64::from(v0) <= v && v <= f64::from(v1));
                }
            }
        }
    }
}

#[test]
fn a_turn_of_the_sun_and_shading_off_make_their_pictures() {
    let at = |ticks, samples| IsoOf::new(Dimension::Overworld, None, 45, ticks, samples);
    assert_eq!(at(9000.0, 0).turned(360), at(9000.0, 0).turned(0));
    assert_eq!(at(9000.0, 0).turned(0), at(9000.0, 0));
    assert_ne!(at(9000.0, 0).turned(90), at(9000.0, 0));
    // Without shading the time, the turn and the samples are all the same picture.
    let flat = at(9000.0, 64).turned(90).flat();
    assert_eq!(flat, at(18000.0, 0).flat());
    assert!(flat.same_plane(&at(9000.0, 64)) && flat != at(6000.0, 0));
}

#[test]
fn drafts_lie_under_all_else() {
    let of = IsoOf::new(Dimension::Overworld, None, 45, 9000.0, 0);
    let key = |x| TileKey {
        level: MapLevel::new(1, 1).unwrap(),
        x,
        z: 0,
    };
    let tile = |x| Draw::Tile((of, key(x)));
    let mut order = vec![tile(0), Draw::Blank(key(1)), tile(1), tile(2)];
    draw::drafts_below(&mut order, |p| p.1 == key(2));
    assert_eq!(order, [tile(2), tile(0), Draw::Blank(key(1)), tile(1)]);
}
