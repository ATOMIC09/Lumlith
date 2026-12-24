//! The tripwire hook: a plate on the wall, a wooden arm, a metal ring at its end and, when it is
//! tied, the string up to it. The sizes are measured in pixels of 16.
//!
//! Positions are written as `[d, h, w]`: away from the wall the hook hangs on, up, and sideways
//! from the middle (positive to the right when one looks from the wall outwards).

use blocks::{Face, Material, Model, ModelFace, Opacity, Part, Shape};
use world::BlockState;

use super::{bool_property, face_offset, flat_face, hook_side, int_property, slot_part, strand};
use crate::blockdata::{ResolvedBlock, TextureError};

/// Half the width of the arm, its length, and half the width and thickness of the ring.
const ARM_HALF: f32 = 0.75;
const ARM_LENGTH: f32 = 5.25;
const RING_HALF: f32 = 1.5;
const RING_THICK: f32 = 0.5;

/// Where the arm and the ring stand. Angles are in degrees above the level, outwards.
struct Pose {
    /// The middle of the arm's far end, `[d, h]`.
    arm: [f32; 2],
    arm_angle: f32,
    /// The middle of the ring, `[d, h]`.
    ring: [f32; 2],
    ring_angle: f32,
}

const UNTIED: Pose = Pose {
    arm: [5.2, 9.0],
    arm_angle: 38.0,
    ring: [5.95, 7.85],
    ring_angle: -50.6,
};
const TIED: Pose = Pose {
    arm: [5.95, 5.4],
    arm_angle: -15.8,
    ring: [7.4, 5.55],
    ring_angle: -9.1,
};
const ACTIVE: Pose = Pose {
    arm: [5.8, 3.35],
    arm_angle: -30.6,
    ring: [7.15, 3.75],
    ring_angle: 2.2,
};

/// A vector in `[d, h, w]`.
type V = [f32; 3];

/// `a + b * k`.
fn add(a: V, b: V, k: f32) -> V {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

/// The cross product; the frame is right-handed, as x, y, z is.
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The corners of a rectangle with middle `c`, half its width along `right` and half its height
/// along `up`, in the order of [`Shape::Quad`].
fn rect(c: V, right: V, up: V) -> [V; 4] {
    [
        add(add(c, right, -1.0), up, 1.0),
        add(add(c, right, 1.0), up, 1.0),
        add(add(c, right, 1.0), up, -1.0),
        add(add(c, right, -1.0), up, -1.0),
    ]
}

/// The quads of the arm: four long sides and the far end. The other end is inside the plate.
fn arm(pose: &Pose) -> Vec<([V; 4], [f32; 4])> {
    let (sin, cos) = pose.arm_angle.to_radians().sin_cos();
    let axis = [cos, sin, 0.0];
    let above = [-sin, cos, 0.0];
    let side = [0.0, 0.0, 1.0];
    let far = [pose.arm[0], pose.arm[1], 0.0];
    let middle = add(far, axis, -ARM_LENGTH / 2.0);
    let half = |v: V, k: f32| add([0.0; 3], v, k);
    let mut quads: Vec<_> = [(above, 1.0), (above, -1.0), (side, 1.0), (side, -1.0)]
        .into_iter()
        .map(|(v, sign)| {
            let out = half(v, sign);
            // Upright when seen from outside with the far end up.
            let right = half(cross(axis, out), ARM_HALF);
            let corners = rect(
                add(middle, out, ARM_HALF),
                right,
                half(axis, ARM_LENGTH / 2.0),
            );
            (corners, [7.0, 9.0, 9.0, 16.0])
        })
        .collect();
    let right = half(cross(above, axis), ARM_HALF);
    quads.push((
        rect(far, right, half(above, ARM_HALF)),
        [7.0, 10.0, 9.0, 12.0],
    ));
    quads
}

/// The quads of the ring: both broad sides and the four edges.
fn ring(pose: &Pose) -> Vec<([V; 4], [f32; 4])> {
    let (sin, cos) = pose.ring_angle.to_radians().sin_cos();
    let tip = [cos, sin, 0.0];
    let above = [-sin, cos, 0.0];
    let middle = [pose.ring[0], pose.ring[1], 0.0];
    let half = |v: V, k: f32| add([0.0; 3], v, k);
    let (right, thick) = ([0.0, 0.0, RING_HALF], half(above, RING_THICK / 2.0));
    // The upper side has the image's top at the tip. The lower side shows the same texel at
    // each point, so that the holes meet.
    let upper = rect(
        add(middle, above, RING_THICK / 2.0),
        right,
        half(tip, RING_HALF),
    );
    let lower = upper.map(|c| add(c, above, -RING_THICK));
    let whole = [5.0, 3.0, 11.0, 9.0];
    let mut quads = vec![(upper, whole), (lower, whole)];
    for (end, uv) in [(1.0, [5.0, 3.0, 11.0, 4.0]), (-1.0, [5.0, 8.0, 11.0, 9.0])] {
        quads.push((rect(add(middle, tip, end * RING_HALF), right, thick), uv));
    }
    for (end, uv) in [(-1.0, [5.0, 3.0, 6.0, 9.0]), (1.0, [10.0, 3.0, 11.0, 9.0])] {
        let c = add(middle, [0.0, 0.0, 1.0], end * RING_HALF);
        // The image's width runs across the thickness, its height from the tip back.
        quads.push((rect(c, half(thick, -1.0), half(tip, RING_HALF)), uv));
    }
    quads
}

/// The model of a tripwire hook state; `None` when its textures fail to resolve.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let cutout = Material::plain(Opacity::Cutout);
    let side = hook_side(int_property(state, "direction", 0));
    let (x, _, z) = face_offset(side);
    // Outwards and to the right, on the two level axes of the cell.
    let out = [-x as f32, -z as f32];
    let right = [-out[1], out[0]];
    let place = |[d, h, w]: V| {
        let at = |i: usize| 8.0 - 8.0 * out[i] + d * out[i] + w * right[i];
        [at(0), h, at(1)]
    };
    // The plate: 4 wide, 8 high and 2 deep.
    let corner = |p: V, q: V| {
        let (a, b) = (place(p), place(q));
        (
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        )
    };
    let plate = slot_part(
        name,
        &entry,
        corner([0.0, 0.8, -2.0], [2.0, 8.8, 2.0]),
        Face::Down,
        0,
        cutout,
    )?;
    let tied = bool_property(state, "attached_bit");
    let active = tied && bool_property(state, "powered_bit");
    let pose = match (tied, active) {
        (false, _) => &UNTIED,
        (true, false) => &TIED,
        (true, true) => &ACTIVE,
    };
    let (mut metal, _) = flat_face(&entry, Face::Up)?;
    metal.isotropic = false;
    let mut parts = vec![plate];
    for (corners, uv) in arm(pose).into_iter().chain(ring(pose)) {
        let mut face = metal.clone();
        face.uv = uv;
        parts.push(Part::quad(corners.map(place), face, cutout));
    }
    if tied {
        let (mut thread, _) = flat_face(&resolve("trip_wire").ok()?, Face::Up)?;
        thread.isotropic = false;
        thread.uv = [0.0, 2.0, 16.0, 4.0];
        parts.extend(thread_to_hook(&thread, out, active, cutout));
    }
    Some(Model {
        parts,
        fallback: false,
    })
}

/// The tied string in the hook's own cell: level from the cell's edge to 12 pixels from the
/// wall, then one quarter further, rising to the ring unless the hook is active.
fn thread_to_hook(face: &ModelFace, out: [f32; 2], active: bool, material: Material) -> Vec<Part> {
    let along_x = out[0] != 0.0;
    let out = if along_x { out[0] } else { out[1] };
    let ring = if active { 3.5 } else { 5.0 };
    [([12.0, 3.5], [16.0, 3.5]), ([8.0, ring], [12.0, 3.5])]
        .into_iter()
        .map(|(near, far)| {
            // The two ends on the axis of the cell, the lower coordinate first.
            let at = |[d, h]: [f32; 2]| [8.0 - 8.0 * out + d * out, h];
            let (mut a, mut b) = (at(near), at(far));
            if a[0] > b[0] {
                std::mem::swap(&mut a, &mut b);
            }
            let Shape::Quad { corners, face } = strand(along_x, a, b, face) else {
                unreachable!("a strand is a quad");
            };
            Part::quad(corners, face, material)
        })
        .collect()
}
