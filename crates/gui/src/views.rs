//! The saved views of a scene: their names, the camera of one, the way there and what their
//! small pictures show. Nothing is drawn here.

use project::{Axis, Lens, SceneCamera, SceneFile, SceneMode, SceneView};

/// The most views a scene file takes.
pub const MOST: usize = 100;
/// The most characters of a view's name.
pub const MOST_LETTERS: usize = 60;
/// The seconds the camera glides to a view.
pub const GLIDE: f64 = 0.4;
/// Past this many blocks the camera jumps: a glide would only rush through the town.
const FAR: f64 = 200.0;

/// "View n" with the lowest number no view has.
pub fn free_name(views: &[SceneView]) -> String {
    (1..)
        .map(|n| format!("View {n}"))
        .find(|name| views.iter().all(|view| &view.name != name))
        .unwrap_or_default()
}

/// The view from `camera` with the vertical field of view `fov`.
pub fn view_from(name: String, camera: &SceneCamera, fov: f64) -> SceneView {
    SceneView {
        name,
        position: camera.eye,
        yaw: camera.yaw,
        pitch: camera.pitch,
        field_of_view: fov,
        sharp_at: camera.sharp_at,
    }
}

/// The vertical field of view of `flat`, a scene with a perspective lens, in degrees.
pub fn fov_of(flat: &SceneFile) -> f64 {
    match flat.camera.lens {
        Lens::Perspective {
            fov,
            axis: Axis::Vertical,
        } => fov,
        Lens::Perspective { fov, .. } => {
            let shape = f64::from(flat.image.height) / f64::from(flat.image.width.max(1));
            2.0 * ((fov.to_radians() / 2.0).tan() * shape).atan().to_degrees()
        }
        _ => 70.0,
    }
}

/// The view the camera of a scene stands in, the first of several; `fov` is `None` where the
/// lens has no field of view to compare.
pub fn standing_in(views: &[SceneView], camera: &SceneCamera, fov: Option<f64>) -> Option<usize> {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    views.iter().position(|view| {
        (0..3).all(|k| near(view.position[k], camera.eye[k]))
            && near(turn(view.yaw, camera.yaw), 0.0)
            && near(view.pitch, camera.pitch)
            && fov.is_none_or(|fov| near(view.field_of_view, fov))
    })
}

/// The shorter turn from the yaw `from` to `to`, in degrees.
fn turn(from: f64, to: f64) -> f64 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// Where the camera is and its field of view.
pub type Pose = (SceneCamera, f64);

/// Whether the camera glides from `from` to `to`, or else jumps.
pub fn glides(from: [f64; 3], to: [f64; 3]) -> bool {
    let squared: f64 = (0..3).map(|k| (to[k] - from[k]).powi(2)).sum();
    squared <= FAR * FAR
}

/// The camera after the share `t` of the way from `from` to `to`, slow at both ends.
pub fn between(from: Pose, to: Pose, t: f64) -> Pose {
    if t >= 1.0 {
        return to;
    }
    let t = t.max(0.0);
    let s = t * t * (3.0 - 2.0 * t);
    let mix = |a: f64, b: f64| a + (b - a) * s;
    let mut camera = to.0;
    camera.eye = [0, 1, 2].map(|k| mix(from.0.eye[k], to.0.eye[k]));
    camera.yaw = (from.0.yaw + turn(from.0.yaw, to.0.yaw) * s).rem_euclid(360.0);
    camera.pitch = mix(from.0.pitch, to.0.pitch);
    (camera, mix(from.1, to.1))
}

/// What the small picture of view `n` of `scene` shows: two scenes that give one picture are
/// equal. It is flat and sharp also where the scene's is not.
pub fn small_scene(scene: &SceneFile, n: usize) -> Option<SceneFile> {
    let mut small = scene.view_scene(n)?;
    small.camera.lens = Lens::Perspective {
        fov: scene.views[n].field_of_view,
        axis: Axis::Vertical,
    };
    small.camera.blur = 0.0;
    small.camera.sharp_at = None;
    // The quick light has none.
    small.render.sunbeams = 0.0;
    small.views.clear();
    small.world.clear();
    (small.image.width, small.image.height) = (16, 9);
    small.render.samples = 1;
    small.render.mode = SceneMode::Preview;
    Some(small)
}

/// The name a render of a view is numbered after: that of the scene, or else of the world,
/// then the view's without the characters a file cannot have.
pub fn render_name(scene: &str, view: &str) -> String {
    let kept: String = view
        .chars()
        .filter(|&c| !c.is_control() && !"<>:\"/\\|?*".contains(c))
        .collect();
    format!("{scene} {}", kept.trim())
}

/// The render of each view, in the order of the list, with the name its file is numbered
/// after; `base` is that of the scene, or else of the world.
pub fn renders(scene: &SceneFile, base: &str) -> Vec<(usize, SceneFile, String)> {
    let views = scene.views.iter().enumerate();
    views
        .filter_map(|(n, view)| Some((n, scene.view_scene(n)?, render_name(base, &view.name))))
        .collect()
}

#[cfg(test)]
mod tests {
    use project::{SceneBox, file_stem};
    use world::Dimension;

    use super::*;
    use crate::box_settings::BoxSettings;

    fn scene() -> SceneFile {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [32, 64, 32],
        };
        BoxSettings::default().scene("Town", Dimension::Overworld, bounds)
    }

    fn named(name: &str) -> SceneView {
        view_from(name.to_string(), &scene().camera, 70.0)
    }

    #[test]
    fn a_new_view_takes_the_lowest_free_number() {
        assert_eq!(free_name(&[]), "View 1");
        let views = [named("View 1"), named("Bridge"), named("View 3")];
        assert_eq!(free_name(&views), "View 2");
        assert_eq!(free_name(&[named("View 2")]), "View 1");
    }

    #[test]
    fn the_view_the_camera_stands_in_is_found() {
        let mut camera = scene().camera;
        camera.yaw = 10.0;
        let mut other = camera;
        other.eye[0] += 5.0;
        let views = [
            view_from("a".into(), &other, 70.0),
            view_from("b".into(), &camera, 70.0),
        ];
        assert_eq!(standing_in(&views, &camera, Some(70.0)), Some(1));
        camera.yaw = 370.0;
        assert_eq!(standing_in(&views, &camera, None), Some(1), "a full turn");
        assert_eq!(standing_in(&views, &camera, Some(60.0)), None);
        camera.pitch += 1.0;
        assert_eq!(standing_in(&views, &camera, None), None);
    }

    #[test]
    fn the_glide_ends_on_the_view_and_turns_the_short_way() {
        let mut from = scene().camera;
        from.yaw = 350.0;
        let mut to = from;
        to.yaw = 30.0;
        to.eye[0] += 10.0;
        assert_eq!(between((from, 70.0), (to, 40.0), 1.0), (to, 40.0));
        let (half, fov) = between((from, 70.0), (to, 40.0), 0.5);
        assert!((half.yaw - 10.0).abs() < 1e-9, "{}", half.yaw);
        assert_eq!((half.eye[0], fov), (from.eye[0] + 5.0, 55.0));
        assert!(glides(from.eye, to.eye));
        assert!(!glides(from.eye, [from.eye[0] + 500.0, 0.0, 0.0]));
    }

    #[test]
    fn a_small_picture_changes_with_the_scene_not_with_the_camera() {
        let mut scene = scene();
        scene.views.push(named("View 1"));
        let before = small_scene(&scene, 0).unwrap();
        scene.camera.eye[0] += 3.0;
        scene.views[0].name = "Bridge".to_string();
        (scene.image.width, scene.render.samples) = (333, 7);
        assert_eq!(small_scene(&scene, 0), Some(before.clone()));
        scene.render.exposure = 1.0;
        assert_ne!(small_scene(&scene, 0), Some(before));
        assert_eq!(small_scene(&scene, 1), None);
    }

    #[test]
    fn the_renders_follow_the_list() {
        let mut scene = scene();
        scene.views.push(named("Bridge"));
        scene.views.push(named("View 1"));
        scene.views[1].position = [1.0, 2.0, 3.0];
        let got = renders(&scene, "scene");
        let names: Vec<&str> = got.iter().map(|r| r.2.as_str()).collect();
        assert_eq!(names, ["scene Bridge", "scene View 1"]);
        assert_eq!(got[1].1.camera.eye, [1.0, 2.0, 3.0]);
        assert_eq!(got[0].1.image, scene.image);
    }

    #[test]
    fn a_render_is_named_after_the_scene_and_the_view() {
        assert_eq!(render_name("scene", "Clock tower"), "scene Clock tower");
        assert_eq!(render_name("scene", "a/b: c?"), "scene ab c");
        assert_eq!(file_stem(&render_name("scene", "***")), "scene");
    }
}
