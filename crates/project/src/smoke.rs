//! The smoke of lit campfires in a 3D box: still puffs that rise above them.

use std::collections::BTreeMap;

use bedrock::details::{self, Detail};
use blocks::image::RgbaImage;
use blocks::{Material, Model, ModelFace, Opacity, Part, Registry};
use rayon::prelude::*;
use scene::{BRICK, BRICK_CELLS, Brick, Scene, SceneError};
use world::{BlockState, PropValue};

use crate::Packs;

/// The pictures of a puff: it grows and fades through them.
const FRAMES: usize = 12;

/// The first of them that a puff shows; the last are only a few dots and look like dirt.
const SHOWN: usize = 9;

/// How many different plumes there are, so that equal cells share a model.
const COLUMNS: u64 = 8;

/// How much a puff hides in the lower half of its plume and at the top.
const DENSE: f32 = 0.9;
const THIN: f32 = 0.15;

/// How many steps of alpha a made picture has between [`THIN`] and [`DENSE`].
const STEPS: u32 = 5;

/// The height of the lowest puff above the foot of the campfire's cell, in blocks.
const LOWEST: f32 = 0.6;

/// The puffs of one plume and the height of the highest.
struct Plume {
    puffs: u32,
    top: f32,
}

const PLAIN: Plume = Plume {
    puffs: 14,
    top: 9.0,
};

/// The signal smoke of a campfire on a hay bale.
const TALL: Plume = Plume {
    puffs: 40,
    top: 22.0,
};

/// The game's pictures of a puff; `None` when they are not all there.
pub(crate) fn frames(packs: &Packs) -> Option<Vec<RgbaImage>> {
    match packs.bedrock() {
        Some(stack) => {
            // One strip, the frames one below the other.
            let strip = stack.image("textures/particle/campfire_smoke").ok()?;
            (0..FRAMES as u32).map(|i| strip.frame(i)).collect()
        }
        None => (0..FRAMES)
            .map(|i| packs.texture(&format!("particle/big_smoke_{i}")).ok())
            .collect(),
    }
}

/// Puts the smoke of every lit campfire of the box into the scene and the pictures it shows into
/// `images`. `frames` is only asked when the scene has a model of a lit campfire.
pub(crate) fn add(
    scene: Scene,
    registry: &mut Registry,
    java: bool,
    frames: impl FnOnce() -> Option<Vec<RgbaImage>>,
    images: &mut BTreeMap<String, RgbaImage>,
) -> Result<Scene, SceneError> {
    let cells = campfires(&scene, registry, java);
    if cells.is_empty() {
        return Ok(scene);
    }
    let Some(frames) = frames().filter(|f| !f.is_empty()) else {
        return Ok(scene);
    };
    let smoke: Vec<Detail> = cells
        .into_iter()
        .map(|cell| plume(&scene, registry, java, cell, &frames, images))
        .collect();
    // A see-through block (glass, water) would show a seam to its neighbours with a model of its
    // own, so it gets no smoke.
    let solid = |model: &Model| {
        let mut parts = model.parts.iter();
        parts.all(|p| p.material.opacity != Opacity::Blend)
    };
    Ok(details::apply_where(scene, registry, &smoke, solid)?.0)
}

fn lit(state: &BlockState, java: bool) -> bool {
    let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    if name != "campfire" && name != "soul_campfire" {
        return false;
    }
    if java {
        is_set(state, "lit")
    } else {
        !is_set(state, "extinguished")
    }
}

fn is_set(state: &BlockState, key: &str) -> bool {
    state.properties.iter().any(|(k, v)| {
        k == key
            && match v {
                PropValue::Bool(b) => *b,
                PropValue::Int(n) => *n != 0,
                PropValue::Str(s) => s == "true",
            }
    })
}

/// The block states of the cell at `[x, y, z]`, which lies in the box; none for an empty cell.
fn states<'a>(scene: &Scene, registry: &'a Registry, [x, y, z]: [i32; 3]) -> &'a [BlockState] {
    match scene.model_id(scene.cell(x, y, z)) {
        Some(id) => registry.states(id),
        None => &[],
    }
}

/// The cells of the lit campfires, by y, z and x.
fn campfires(scene: &Scene, registry: &Registry, java: bool) -> Vec<[i32; 3]> {
    // Whether a scene id is a lit campfire. A table, as a big box has many cells to ask for.
    let mut wanted = vec![false; scene.models().len() + 1];
    for (i, wanted) in wanted.iter_mut().enumerate() {
        let id = u16::try_from(i).ok().and_then(|i| scene.model_id(i));
        *wanted = id.is_some_and(|id| registry.states(id).iter().any(|s| lit(s, java)));
    }
    if !wanted.contains(&true) {
        return Vec::new();
    }
    let (min, size, grid) = (scene.bbox().min, scene.size(), scene.grid());
    let mut found: Vec<[i32; 3]> = (0..grid[0] * grid[1] * grid[2])
        .into_par_iter()
        .flat_map_iter(|brick| {
            let (bx, bz, by) = (
                brick % grid[0],
                brick / grid[0] % grid[2],
                brick / grid[0] / grid[2],
            );
            let ids: &[u16] = match scene.brick(bx, by, bz) {
                Brick::Stored(stored) => stored,
                Brick::Uniform(id) if wanted[usize::from(id)] => &[id; BRICK_CELLS],
                _ => &[],
            };
            let mut cells = Vec::new();
            for (at, &id) in ids.iter().enumerate() {
                let local = [
                    bx * BRICK + (at & 7),
                    by * BRICK + (at >> 6),
                    bz * BRICK + ((at >> 3) & 7),
                ];
                if wanted[usize::from(id)] && (0..3).all(|a| local[a] < size[a]) {
                    cells.push(std::array::from_fn(|a| min[a] + local[a] as i32));
                }
            }
            cells
        })
        .collect();
    found.sort_by_key(|&[x, y, z]| [y, z, x]);
    found
}

/// A well mixed number of `n`.
fn mix(n: u64) -> u64 {
    let mut z = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Numbers from 0 up to 1 that follow from a seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(1);
        (mix(self.0) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The smoke of the campfire at `cell`: what of its plume fits under the first block above it.
fn plume(
    scene: &Scene,
    registry: &Registry,
    java: bool,
    cell: [i32; 3],
    frames: &[RgbaImage],
    images: &mut BTreeMap<String, RgbaImage>,
) -> Detail {
    let [x, y, z] = cell;
    let below = if y > scene.bbox().min[1] {
        states(scene, registry, [x, y - 1, z])
    } else {
        &[]
    };
    let hay = below.iter().any(|s| s.name.ends_with(":hay_block"))
        || java
            && states(scene, registry, cell)
                .iter()
                .any(|s| is_set(s, "signal_fire"));
    let kind = if hay { TALL } else { PLAIN };

    let open = |y: i32| {
        let mut states = states(scene, registry, [x, y, z]).iter();
        states.all(|s| s.is_air() || s.is_only_parts())
    };
    // The height of the roof above the foot of the cell, when there is one in reach.
    let roof = (y + 1..scene.bbox().max[1])
        .take(kind.top as usize + 1)
        .find(|&up| !open(up))
        .map_or(f32::MAX, |up| (up - y) as f32);

    let place = cell
        .iter()
        .fold(0, |seed, &v| mix(seed ^ u64::from(v as u32)));
    let mut random = Random(mix(place % COLUMNS) ^ u64::from(kind.puffs));
    let spacing = (kind.top - LOWEST) / (kind.puffs - 1) as f32;
    let mut parts = Vec::new();
    for i in 0..kind.puffs {
        // All numbers of a puff are drawn before it may be left out, so that a roof does not
        // change the puffs under it.
        let [a, b, c, d, e, f] = std::array::from_fn(|_| random.next());
        let height = LOWEST + spacing * i as f32;
        let part_up = i as f32 / (kind.puffs - 1) as f32;
        let height = height + (a - 0.5) * spacing * 0.8;
        // The puff fills about three quarters of its picture: 0.6 to 1.2 blocks, small over the
        // fire.
        let width = (0.6 + b * (0.25 + 0.35 * (part_up * 3.0).min(1.0))) / 0.75;
        if height + width / 2.0 > roof {
            continue;
        }
        let spread = (1.0 / 3.0 + (0.7 - 1.0 / 3.0) * part_up) * c.sqrt();
        let (sin, cos) = (d * std::f32::consts::TAU).sin_cos();
        let middle = [
            8.0 + 16.0 * spread * cos,
            16.0 * height,
            8.0 + 16.0 * spread * sin,
        ];
        let shown = frames.len().min(SHOWN);
        let frame = ((e * shown as f32) as usize).min(shown - 1);
        let thinner = ((part_up - 0.5) * 2.0).clamp(0.0, 1.0);
        let step = ((1.0 - thinner) * STEPS as f32).round() as u32;
        let key = picture(frames, frame, step, images);
        let turn = f * std::f32::consts::FRAC_PI_2;
        parts.extend(crossed(middle, 8.0 * width, turn, &key));
    }
    Detail {
        cell,
        replace: false,
        parts,
    }
}

/// The key of frame `frame` at alpha step `step`, made when it is first used.
fn picture(
    frames: &[RgbaImage],
    frame: usize,
    step: u32,
    images: &mut BTreeMap<String, RgbaImage>,
) -> String {
    let key = format!("generated/smoke/{frame}_{step}");
    images.entry(key.clone()).or_insert_with(|| {
        let hides = THIN + (DENSE - THIN) * step as f32 / STEPS as f32;
        // A ray meets both pictures of the cross, so each takes a part of it. This also keeps
        // the shadow one picture casts on the other light.
        let alpha = 1.0 - (1.0 - hides).sqrt();
        let mut image = frames[frame].clone();
        for pixel in image.pixels.as_chunks_mut::<4>().0 {
            pixel[3] = (f32::from(pixel[3]) * alpha).round() as u8;
        }
        image
    });
    key
}

/// Two upright squares of half side `half` about `middle`, crossed at a right angle.
fn crossed(middle: [f32; 3], half: f32, turn: f32, key: &str) -> [Part; 2] {
    let mut material = Material::plain(Opacity::Blend);
    material.shade_up = true;
    let (sin, cos) = turn.sin_cos();
    [[cos, sin], [-sin, cos]].map(|[dx, dz]| {
        let corner = |side: f32, up: f32| {
            [
                middle[0] + side * half * dx,
                middle[1] + up * half,
                middle[2] + side * half * dz,
            ]
        };
        Part::quad(
            [
                corner(-1.0, 1.0),
                corner(1.0, 1.0),
                corner(1.0, -1.0),
                corner(-1.0, -1.0),
            ],
            ModelFace::new(key),
            material,
        )
    })
}

#[cfg(test)]
#[path = "smoke_tests.rs"]
mod tests;
