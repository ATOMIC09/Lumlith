//! How the preview's camera moves.

use std::collections::HashSet;

use eframe::egui::Key;
use project::{Axis, Lens, SceneBox, SceneCamera};

/// The steepest the camera looks up or down, in degrees.
const PITCH_LIMIT: f64 = 89.9;
/// The least cosine of the pitch a sideways drag is divided by.
const LEAST_COSINE: f64 = 0.25;
/// Seconds the first speed takes to cross the box's longest side.
const CROSS_SECONDS: f64 = 4.0;
/// The least first speed, in blocks per second.
const LEAST_FIRST_SPEED: f64 = 4.0;
/// The least and most speed, in blocks per second.
const SPEEDS: (f64, f64) = (1.0, 2000.0);
/// What one notch of the wheel multiplies the speed by.
const NOTCH: f64 = 1.25;
/// The most seconds of one frame that count.
pub const MOST_STEP: f64 = 0.1;

/// The keys that move the camera, apart from Shift.
pub const KEYS: [Key; 5] = [Key::W, Key::A, Key::S, Key::D, Key::Space];

/// The degrees one pixel covers in the middle of an image of `size`.
pub fn pixel_degrees(lens: Lens, size: [u32; 2]) -> f64 {
    let Lens::Perspective { fov, axis } = lens else {
        return 0.0;
    };
    let pixels = match axis {
        Axis::Vertical => size[1],
        Axis::Horizontal => size[0],
    };
    (2.0 * (fov.to_radians() / 2.0).tan() / f64::from(pixels.max(1))).to_degrees()
}

/// Turns the camera so that the scene follows a pointer that moved `by` pixels.
pub fn look(camera: &mut SceneCamera, by: [f32; 2], degrees: f64) {
    // Away from level, a degree of yaw moves the middle of the picture by only the cosine of
    // the pitch; the floor keeps it calm when looking straight down.
    let level = camera.pitch.to_radians().cos().max(LEAST_COSINE);
    camera.yaw = (camera.yaw - f64::from(by[0]) * degrees / level).rem_euclid(360.0);
    camera.pitch = (camera.pitch - f64::from(by[1]) * degrees).clamp(-PITCH_LIMIT, PITCH_LIMIT);
}

/// How far the held keys move the camera in `seconds` of a frame at `speed`.
pub fn travel(held: &HashSet<Key>, shift: bool, yaw: f64, speed: f64, seconds: f64) -> [f64; 3] {
    let axis = |plus: bool, minus: bool| f64::from(i8::from(plus) - i8::from(minus));
    let along = axis(held.contains(&Key::W), held.contains(&Key::S));
    let across = axis(held.contains(&Key::D), held.contains(&Key::A));
    let up = axis(held.contains(&Key::Space), shift);
    let (sin, cos) = yaw.to_radians().sin_cos();
    // Level with the ground: forward is (-sin, cos), right is (-cos, -sin) in x and z.
    let way = [-sin * along - cos * across, up, cos * along - sin * across];
    let length = way.iter().map(|w| w * w).sum::<f64>().sqrt();
    if length < 1e-9 {
        return [0.0; 3];
    }
    let distance = speed * seconds.min(MOST_STEP);
    way.map(|w| w / length * distance)
}

/// The speed a box is first flown through with.
pub fn first_speed(bounds: SceneBox) -> f64 {
    let sides = [0, 1, 2].map(|k| f64::from(bounds.max[k] - bounds.min[k]));
    let longest = sides.into_iter().fold(0.0, f64::max);
    (longest / CROSS_SECONDS).clamp(LEAST_FIRST_SPEED, SPEEDS.1)
}

/// The speed after turning the wheel by `notches`; positive is faster.
pub fn turn_speed(speed: f64, notches: i32) -> f64 {
    (speed * NOTCH.powi(notches)).clamp(SPEEDS.0, SPEEDS.1)
}

#[cfg(test)]
mod tests {
    use project::SceneFile;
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

    #[test]
    fn angles_wrap_and_stop() {
        let mut camera = scene(10.0, 0.0).camera;
        // A drag to the right turns the view to the left, which is a smaller yaw.
        look(&mut camera, [20.0, 0.0], 1.0);
        assert_eq!((camera.yaw, camera.pitch), (350.0, 0.0));
        look(&mut camera, [-20.0, -500.0], 1.0);
        assert_eq!((camera.yaw, camera.pitch), (10.0, 89.9));
        look(&mut camera, [0.0, 500.0], 1.0);
        assert_eq!(camera.pitch, -89.9);
    }

    #[test]
    fn the_block_in_the_middle_follows_the_pointer() {
        for pitch in [0.0, 35.0, -60.0] {
            let mut scene = scene(30.0, pitch);
            let size = [1280, 720];
            (scene.image.width, scene.image.height) = (size[0], size[1]);
            let before = scene.camera();
            // A point straight ahead.
            let point = before.forward().map(|f| f * 100.0);
            let degrees = pixel_degrees(scene.camera.lens, size);
            look(&mut scene.camera, [8.0, -5.0], degrees);
            let after = scene.camera();
            let dot = |a: [f64; 3]| a[0] * point[0] + a[1] * point[1] + a[2] * point[2];
            let scale = f64::from(size[1]) / 2.0 / (after.fov.to_radians() / 2.0).tan();
            let pixels = |way| dot(way) / dot(after.forward()) * scale;
            let at = [pixels(after.right()), -pixels(after.up())];
            assert!((at[0] - 8.0).abs() < 0.1, "pitch {pitch}: {at:?}");
            assert!((at[1] + 5.0).abs() < 0.1, "pitch {pitch}: {at:?}");
        }
    }

    #[test]
    fn keys_move_level_and_evenly() {
        let held = |keys: &[Key]| keys.iter().copied().collect::<HashSet<Key>>();
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        let go = |keys: &[Key], shift, yaw| travel(&held(keys), shift, yaw, 10.0, 0.05);
        // Yaw 0 looks south, so the right is west.
        assert!(near(go(&[Key::W], false, 0.0), [0.0, 0.0, 0.5]));
        assert!(near(go(&[Key::D], false, 0.0), [-0.5, 0.0, 0.0]));
        assert!(near(go(&[Key::W], false, 90.0), [-0.5, 0.0, 0.0]));
        assert!(near(
            go(&[Key::S, Key::A], false, 180.0).map(|v| v * 2.0_f64.sqrt()),
            [-0.5, 0.0, 0.5]
        ));
        assert!(near(go(&[Key::Space], false, 33.0), [0.0, 0.5, 0.0]));
        assert!(near(go(&[], true, 33.0), [0.0, -0.5, 0.0]));
        // Several keys are not faster than one; opposite ones cancel.
        let all = go(&[Key::W, Key::D, Key::Space], false, 0.0);
        assert!((all.iter().map(|v| v * v).sum::<f64>() - 0.25).abs() < 1e-9);
        assert_eq!(go(&[Key::W, Key::S], false, 12.0), [0.0; 3]);
        // A long frame counts as a tenth of a second.
        assert!(near(
            travel(&held(&[Key::W]), false, 0.0, 10.0, 3.0),
            [0.0, 0.0, 1.0]
        ));
    }

    #[test]
    fn speed_follows_the_box_and_the_wheel() {
        assert_eq!(first_speed(BOUNDS), 40.0);
        let small = SceneBox {
            min: [0; 3],
            max: [8; 3],
        };
        assert_eq!(first_speed(small), 4.0);
        assert_eq!(turn_speed(40.0, 1), 50.0);
        assert_eq!(turn_speed(50.0, -1), 40.0);
        assert_eq!(turn_speed(1.0, -1), 1.0);
        assert_eq!(turn_speed(1900.0, 5), 2000.0);
    }
}
