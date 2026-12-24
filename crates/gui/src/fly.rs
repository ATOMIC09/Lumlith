//! How the preview's camera moves.

use std::collections::HashSet;

use eframe::egui::Key;
use project::SceneCamera;

/// The degrees one physical pixel of pointer movement turns the camera.
const LOOK_DEGREES: f64 = 0.15;
/// The steepest the camera looks up or down, in degrees.
const PITCH_LIMIT: f64 = 89.0;
/// The speed every box is first flown through with, in blocks per second.
pub const FIRST_SPEED: f64 = 8.0;
/// The least and most speed, in blocks per second.
const SPEEDS: (f64, f64) = (0.1, 2000.0);
/// What one notch of the wheel multiplies the speed by.
const NOTCH: f64 = 1.25;
/// What holding Ctrl multiplies the speed by.
pub const FASTER: f64 = 5.0;
/// The most seconds of one frame that count.
pub const MOST_STEP: f64 = 0.1;

/// The keys that move the camera, apart from Shift: W A S D, then E or Space up and Q down.
pub const KEYS: [Key; 7] = [Key::W, Key::A, Key::S, Key::D, Key::Space, Key::E, Key::Q];

/// Turns the camera for a pointer that moved `by` physical pixels: right turns right and down
/// looks down.
pub fn look(camera: &mut SceneCamera, by: [f32; 2]) {
    camera.yaw = (camera.yaw + f64::from(by[0]) * LOOK_DEGREES).rem_euclid(360.0);
    camera.pitch =
        (camera.pitch + f64::from(by[1]) * LOOK_DEGREES).clamp(-PITCH_LIMIT, PITCH_LIMIT);
}

/// The share of the distance to the block turned around that a notch of the wheel covers.
const CLOSER: f64 = 0.1;
/// The least distance the wheel brings the eye to that block, in blocks.
const NEAREST: f64 = 1.0;

/// The middle of a block.
pub fn middle(block: [i32; 3]) -> [f64; 3] {
    block.map(|c| f64::from(c) + 0.5)
}

/// The unit vectors to the right, to the top and ahead of a camera, as the picture has them.
fn axes(camera: &SceneCamera) -> [[f64; 3]; 3] {
    let (sy, cy) = camera.yaw.to_radians().sin_cos();
    let (sp, cp) = camera.pitch.to_radians().sin_cos();
    [
        [-cy, 0.0, -sy],
        [-sy * sp, cp, cy * sp],
        [-sy * cp, -sp, cy * cp],
    ]
}

/// Turns the camera around `point`: the angles change as when looking, and the eye moves so
/// that the point keeps its place in the picture and its distance.
pub fn turn_around(camera: &mut SceneCamera, point: [f64; 3], by: [f32; 2]) {
    let to = [0, 1, 2].map(|k| point[k] - camera.eye[k]);
    // How far the point is to the right, up and ahead.
    let parts = axes(camera).map(|axis| (0..3).map(|k| to[k] * axis[k]).sum::<f64>());
    look(camera, by);
    let new = axes(camera);
    camera.eye = [0, 1, 2].map(|k| point[k] - (0..3).map(|a| parts[a] * new[a][k]).sum::<f64>());
}

/// Moves the eye along the line to `point` for `notches` of the wheel; positive is nearer.
pub fn approach(camera: &mut SceneCamera, point: [f64; 3], notches: i32) {
    let from = [0, 1, 2].map(|k| camera.eye[k] - point[k]);
    let distance = from.iter().map(|v| v * v).sum::<f64>().sqrt();
    if distance == 0.0 {
        return;
    }
    let share = if notches > 0 {
        1.0 - CLOSER
    } else {
        1.0 + CLOSER
    };
    let mut wanted = distance * share.powi(notches.abs());
    if notches > 0 {
        // An eye already nearer stays where it is.
        wanted = wanted.max(NEAREST.min(distance));
    }
    camera.eye = [0, 1, 2].map(|k| point[k] + from[k] * wanted / distance);
}

/// How far the held keys move a camera that looks along `yaw` and `pitch` in `seconds` of a
/// frame at `speed`. E or Space goes up, Q or Shift goes down and Ctrl makes it faster.
pub fn travel(
    held: &HashSet<Key>,
    [shift, ctrl]: [bool; 2],
    [yaw, pitch]: [f64; 2],
    speed: f64,
    seconds: f64,
) -> [f64; 3] {
    let axis = |plus: bool, minus: bool| f64::from(i8::from(plus) - i8::from(minus));
    let along = axis(held.contains(&Key::W), held.contains(&Key::S));
    let across = axis(held.contains(&Key::D), held.contains(&Key::A));
    let up = axis(
        held.contains(&Key::Space) || held.contains(&Key::E),
        shift || held.contains(&Key::Q),
    );
    let (sin, cos) = yaw.to_radians().sin_cos();
    let (fall, level) = pitch.to_radians().sin_cos();
    // Forward is where the camera looks; right stays level; up is the world's.
    let way = [
        -sin * level * along - cos * across,
        up - fall * along,
        cos * level * along - sin * across,
    ];
    // Several keys are not faster than one. Ones that partly cancel stay slower, so that what
    // is left of them is not blown up to full speed.
    let length = way.iter().map(|w| w * w).sum::<f64>().sqrt().max(1.0);
    let faster = if ctrl { FASTER } else { 1.0 };
    let distance = speed * faster * seconds.min(MOST_STEP);
    way.map(|w| w / length * distance)
}

/// The speed after turning the wheel by `notches`; positive is faster.
pub fn turn_speed(speed: f64, notches: i32) -> f64 {
    (speed * NOTCH.powi(notches)).clamp(SPEEDS.0, SPEEDS.1)
}

#[cfg(test)]
mod tests {
    use project::{SceneBox, SceneFile};
    use world::Dimension;

    use super::*;

    const BOUNDS: SceneBox = SceneBox {
        min: [0, -8, 0],
        max: [160, 70, 32],
    };

    fn scene(yaw: f64, pitch: f64) -> SceneFile {
        let mut scene = SceneFile::for_box("w".to_string(), Dimension::Overworld, BOUNDS);
        (scene.camera.yaw, scene.camera.pitch) = (yaw, pitch);
        scene
    }

    fn held(keys: &[Key]) -> HashSet<Key> {
        keys.iter().copied().collect()
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    fn length(a: [f64; 3]) -> f64 {
        a.iter().map(|v| v * v).sum::<f64>().sqrt()
    }

    #[test]
    fn right_turns_right_and_down_looks_down() {
        let mut camera = scene(10.0, 0.0).camera;
        look(&mut camera, [200.0, 100.0]);
        assert_eq!((camera.yaw, camera.pitch), (40.0, 15.0));
        // The same for any lens or size, at any pitch.
        look(&mut camera, [200.0, 0.0]);
        assert_eq!((camera.yaw, camera.pitch), (70.0, 15.0));

        // The point the camera then looks at was to the right and below before.
        let mut scene = scene(30.0, 0.0);
        let before = scene.camera();
        look(&mut scene.camera, [40.0, 40.0]);
        let ahead = scene.camera().forward();
        let dot = |a: [f64; 3]| a[0] * ahead[0] + a[1] * ahead[1] + a[2] * ahead[2];
        assert!(dot(before.right()) > 0.0);
        assert!(dot(before.up()) < 0.0);
    }

    /// Where a point is in a picture of 1920 x 1080 of the scene's camera, and its distance.
    fn seen(scene: &SceneFile, point: [f64; 3]) -> ([f64; 2], f64) {
        let mut camera = scene.camera();
        (camera.width, camera.height) = (1920, 1080);
        let to = [0, 1, 2].map(|k| point[k] - camera.eye[k]);
        let dot = |a: [f64; 3]| a[0] * to[0] + a[1] * to[1] + a[2] * to[2];
        let ahead = dot(camera.forward());
        let half = (camera.fov.to_radians() / 2.0).tan();
        let (tx, ty) = if camera.horizontal_fov {
            (half, half * 1080.0 / 1920.0)
        } else {
            (half * 1920.0 / 1080.0, half)
        };
        let x = (dot(camera.right()) / ahead / tx + 1.0) * 960.0;
        let y = (1.0 - dot(camera.up()) / ahead / ty) * 540.0;
        ([x, y], length(to))
    }

    #[test]
    fn a_turned_around_block_keeps_its_place_and_distance() {
        let point = middle([20, 30, -4]);
        let mut scene = scene(40.0, 25.0);
        scene.camera.eye = [-3.0, 55.0, -30.0];
        let (place, distance) = seen(&scene, point);
        for by in [
            [200.0, 0.0],
            [0.0, 120.0],
            [-333.0, -77.0],
            [50.0, 9000.0],
            [0.0, -9000.0],
        ] {
            let mut looked = scene.camera;
            look(&mut looked, by);
            turn_around(&mut scene.camera, point, by);
            // The angles change as when looking, limits and all.
            assert_eq!(
                (scene.camera.yaw, scene.camera.pitch),
                (looked.yaw, looked.pitch)
            );
            let (now, far) = seen(&scene, point);
            assert!((now[0] - place[0]).abs() < 0.01, "{now:?} {place:?}");
            assert!((now[1] - place[1]).abs() < 0.01, "{now:?} {place:?}");
            assert!((far - distance).abs() < 1e-9);
        }
        assert_eq!(scene.camera.pitch, -89.0);
    }

    #[test]
    fn the_wheel_nears_the_block_by_tenths() {
        let point = [0.0, 0.0, 0.0];
        let mut camera = scene(0.0, 0.0).camera;
        camera.eye = [0.0, 0.0, -100.0];
        approach(&mut camera, point, 1);
        assert!(near(camera.eye, [0.0, 0.0, -90.0]));
        approach(&mut camera, point, -2);
        assert!(near(camera.eye, [0.0, 0.0, -108.9]));
        approach(&mut camera, point, 1000);
        assert!(near(camera.eye, [0.0, 0.0, -1.0]));
        camera.eye = [0.0, 0.5, 0.0];
        approach(&mut camera, point, 1);
        assert!(near(camera.eye, [0.0, 0.5, 0.0]));
    }

    #[test]
    fn angles_wrap_and_stop() {
        let mut camera = scene(350.0, 0.0).camera;
        look(&mut camera, [200.0, 10_000.0]);
        assert_eq!((camera.yaw, camera.pitch), (20.0, 89.0));
        look(&mut camera, [-200.0, -20_000.0]);
        assert_eq!((camera.yaw, camera.pitch), (350.0, -89.0));
    }

    #[test]
    fn w_goes_where_the_camera_looks() {
        for (yaw, pitch) in [(0.0, 30.0), (125.0, 30.0), (300.0, -70.0)] {
            let ahead = scene(yaw, pitch).camera().forward();
            let go = |key| travel(&held(&[key]), [false; 2], [yaw, pitch], 10.0, 0.05);
            assert!(near(go(Key::W), ahead.map(|f| f * 0.5)), "{yaw} {pitch}");
            assert!(near(go(Key::S), ahead.map(|f| f * -0.5)), "{yaw} {pitch}");
        }
    }

    #[test]
    fn sideways_is_level_and_keys_are_even() {
        let go =
            |keys: &[Key], shift, angles| travel(&held(keys), [shift, false], angles, 10.0, 0.05);
        // Yaw 0 looks south, so the right is west.
        for pitch in [0.0, 30.0, -89.0] {
            assert!(near(go(&[Key::D], false, [0.0, pitch]), [-0.5, 0.0, 0.0]));
            assert!(near(go(&[Key::A], false, [0.0, pitch]), [0.5, 0.0, 0.0]));
            assert!(near(
                go(&[Key::Space], false, [33.0, pitch]),
                [0.0, 0.5, 0.0]
            ));
            assert!(near(go(&[], true, [33.0, pitch]), [0.0, -0.5, 0.0]));
            for keys in [
                &[Key::W, Key::Space][..],
                &[Key::W, Key::D],
                &[Key::W, Key::D, Key::Space],
                &[Key::S, Key::A, Key::Space],
            ] {
                assert!(length(go(keys, false, [0.0, pitch])) <= 0.5 + 1e-9);
            }
        }
        assert!((length(go(&[Key::W, Key::Space], false, [0.0, 0.0])) - 0.5).abs() < 1e-9);
        assert_eq!(go(&[Key::W, Key::S], false, [12.0, 40.0]), [0.0; 3]);
        // A long frame counts as a tenth of a second.
        assert!(near(
            travel(&held(&[Key::W]), [false; 2], [0.0, 0.0], 10.0, 3.0),
            [0.0, 0.0, 1.0]
        ));
    }

    #[test]
    fn ctrl_is_five_times_faster_and_does_not_move() {
        let go = |keys: &[Key], ctrl| travel(&held(keys), [false, ctrl], [70.0, 20.0], 10.0, 0.05);
        assert!(near(
            go(&[Key::W], true),
            go(&[Key::W], false).map(|v| v * 5.0)
        ));
        assert_eq!(go(&[], true), [0.0; 3]);
    }

    #[test]
    fn e_and_q_fly_up_and_down() {
        let go = |keys: &[Key], shift, ctrl| {
            travel(&held(keys), [shift, ctrl], [70.0, 20.0], 10.0, 0.05)
        };
        let up = go(&[Key::E], false, false);
        assert!(near(up, [0.0, 0.5, 0.0]));
        assert_eq!(up, go(&[Key::Space], false, false));
        assert_eq!(go(&[Key::Q], false, false), go(&[], true, false));
        assert_eq!(go(&[Key::E, Key::Space], false, false), up);
        assert_eq!(go(&[Key::Q], true, false), go(&[Key::Q], false, false));
        assert_eq!(go(&[Key::E, Key::Q], false, false), [0.0; 3]);
        let level = |keys: &[Key]| travel(&held(keys), [false; 2], [0.0, 0.0], 10.0, 0.05);
        assert!((length(level(&[Key::W, Key::E])) - length(level(&[Key::W]))).abs() < 1e-9);
        assert!(near(go(&[Key::E], false, true), up.map(|v| v * 5.0)));
    }

    #[test]
    fn speed_follows_the_wheel() {
        assert_eq!(FIRST_SPEED, 8.0);
        assert_eq!(turn_speed(8.0, 1), 10.0);
        assert_eq!(turn_speed(10.0, -1), 8.0);
        assert_eq!(turn_speed(0.11, -1), 0.1);
        assert_eq!(turn_speed(1900.0, 5), 2000.0);
    }
}
