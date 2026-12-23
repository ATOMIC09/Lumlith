use super::*;

#[test]
fn the_bounds_on_the_plane_hold_the_ground() {
    for yaw in [45.0, 135.0, 225.0, 315.0] {
        let plane = IsoPlane::new(yaw);
        let [u0, v0, u1, v1] = plane_bounds(plane, [-100, 40, 300, 90]);
        for (x, z) in [(-100.0, 40.0), (300.0, 90.0), (100.0, 65.0)] {
            let [u, v] = plane.to_plane([x, GROUND, z]);
            assert!(f64::from(u0) <= u && u <= f64::from(u1));
            assert!(f64::from(v0) <= v && v <= f64::from(v1));
        }
    }
}
