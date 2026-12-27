//! Where the sharp plane of a blurring lens goes when no point was chosen.

use trace::{Camera, Tracer};

/// The rows looked at below the middle before the search narrows down.
const STEPS: u32 = 36;
/// Halvings between the last row of sky and the first that meets something: under a pixel.
const HALVINGS: u32 = 10;

/// How far along the view the sharp plane lies: at what the middle of the picture shows, or,
/// with sky there, at the first thing met going down the middle column; infinite with neither.
pub(crate) fn depth(camera: &Camera, tracer: &Tracer<'_>) -> f64 {
    let middle = camera.middle_depth(tracer);
    if middle.is_finite() {
        return middle;
    }
    // `down` is the share of the way from the middle to the lower edge.
    let at = |down: f64| {
        let (w, h) = (f64::from(camera.width), f64::from(camera.height));
        let ray = camera.ray(w / 2.0, h / 2.0 * (1.0 + down));
        let forward = camera.forward();
        let along: f64 = (0..3).map(|k| ray[k] * forward[k]).sum();
        // The same ray is the middle one of a camera tipped down to it.
        let tipped = Camera {
            pitch: camera.pitch + along.min(1.0).acos().to_degrees(),
            ..*camera
        };
        tipped.middle_depth(tracer) * along
    };
    let step = 1.0 / f64::from(STEPS);
    let Some(first) = (1..=STEPS).find(|&n| at(f64::from(n) * step).is_finite()) else {
        return f64::INFINITY;
    };
    let (mut sky, mut hit) = (f64::from(first - 1) * step, f64::from(first) * step);
    for _ in 0..HALVINGS {
        let half = (sky + hit) / 2.0;
        if at(half).is_finite() {
            hit = half;
        } else {
            sky = half;
        }
    }
    at(hit)
}

#[cfg(test)]
mod tests {
    use blocks::atlas::AtlasBuilder;
    use blocks::surface::TintColours;
    use blocks::{Family, Material, Model, ModelFace, Opacity, Registry};
    use scene::{RenderBox, Scene};
    use world::Dimension;

    use super::*;

    /// A level camera over a floor of one block's height, in the open.
    fn camera(pitch: f64) -> Camera {
        Camera {
            eye: [8.0, 5.0, 0.5],
            yaw: 0.0,
            pitch,
            fov: 70.0,
            horizontal_fov: false,
            width: 160,
            height: 90,
            ortho: None,
            blur: 0.4,
            sharp: f64::INFINITY,
            panorama: false,
        }
    }

    #[test]
    fn with_sky_in_the_middle_the_first_thing_below_is_sharp() {
        let mut registry = Registry::new();
        let faces = std::array::from_fn(|_| ModelFace::new("test"));
        let model = Model::cube(faces, Material::plain(Opacity::Opaque));
        let cube = registry.add(Family::Cube, model, Vec::new());
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [16, 16, 16]).unwrap();
        let floor = Scene::from_cells(bbox, vec![cube], |_, y, _| u16::from(y == 0)).unwrap();
        let atlas = AtlasBuilder::new().build(blocks::atlas::PAD);
        let tints = TintColours::default();
        let tracer = Tracer::new(&floor, &registry, &atlas, &tints);
        // Looking level over the floor, whose far edge is 15.5 blocks on, 4 below the eye.
        let level = camera(0.0);
        assert!(level.middle_depth(&tracer).is_infinite());
        let found = depth(&level, &tracer);
        assert!((found - 15.5).abs() < 0.2, "{found}");
        // With the floor in the middle, the middle counts.
        let down = camera(40.0);
        assert_eq!(depth(&down, &tracer), down.middle_depth(&tracer));
        // Nothing below either.
        assert!(depth(&camera(-60.0), &tracer).is_infinite());
    }
}
