//! Which bricks of a scene can be seen by parallel rays looking down at a pitch of 30 degrees
//! from four sides (yaw 45, 135, 225 and 315), and the scene with all other bricks covered.
//!
//! [`scan_region`] keeps what a region shows as a [`Region`], which [`IsoCache`] puts in a file and
//! [`scene_of`] turns back into a scene without the world.

mod bits;
mod cache;
mod pass;
mod region;
#[cfg(test)]
mod region_tests;
mod scan;
#[cfg(test)]
mod tests;

pub use bits::{BrickSet, Volume};
pub use cache::{FORMAT_VERSION, IsoCache, decode, encode};
pub use pass::{ALL_SIDES, DIRECTIONS, Direction, bricks_near, visited_cells};
pub use region::{
    Counts, Entry, MARGIN, REGION_SIDE, Region, RegionBrick, column_tints, heights, scene_of,
};
pub use scan::{ScanParams, ScanTimes, Seen, scan_region, scan_region_while};

use blocks::{
    Face, Family, Material, Model, ModelFace, ModelId, Opacity, Registry, Rgb, Shape, Tint,
};
use scene::{Scene, SceneError};
use world::BlockState;

/// The image of the cover cube; its tint makes every texel black.
const COVER_IMAGE: &str = "textures/blocks/stone";

/// True when the model is one full cube of six opaque faces, which no ray gets through.
pub fn is_occluding(model: &Model) -> bool {
    let [part] = model.parts.as_slice() else {
        return false;
    };
    match &part.shape {
        Shape::Box { min, max, faces } => {
            part.material.opacity == Opacity::Opaque
                && *min == [0.0; 3]
                && *max == [16.0; 3]
                && faces.iter().all(Option::is_some)
        }
        Shape::Quad { .. } | Shape::Liquid { .. } => false,
    }
}

/// Per scene id (0 is air): true when the cell stops every ray.
pub fn occluding_ids(scene: &Scene, registry: &Registry) -> Vec<bool> {
    std::iter::once(false)
        .chain(
            scene
                .models()
                .iter()
                .map(|&id| is_occluding(registry.get(id))),
        )
        .collect()
}

/// The bricks of `scene` that any of the four directions can see, with a cell to spare.
pub fn visible_bricks(scene: &Scene, occluding: &[bool]) -> BrickSet {
    bricks_near(&visited_cells(scene, occluding, &DIRECTIONS))
}

/// Adds the opaque black cube that covers hidden bricks to `registry`.
pub fn cover_model(registry: &mut Registry) -> ModelId {
    registry.model(&BlockState::new("chunkray:hidden", Vec::new()), |_| {
        let faces = Face::ALL.map(|_| {
            let mut face = ModelFace::new(COVER_IMAGE);
            face.tint = Tint::Fixed(Rgb([0, 0, 0]));
            face
        });
        (
            Family::Cube,
            Model::cube(faces, Material::plain(Opacity::Opaque)),
        )
    })
}

/// `scene` with every brick that is not in `keep` made a uniform brick of `cover`.
pub fn hide_bricks(scene: &Scene, keep: &BrickSet, cover: ModelId) -> Result<Scene, SceneError> {
    scene.with_bricks_covered(|x, y, z| !keep.get(x, y, z), cover)
}
