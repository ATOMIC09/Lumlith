//! What is Bedrock's alone in opening, naming and drawing.

use bedrock::BedrockWorld;
use bedrock::atlas;
use bedrock::details::{self, Details, Sources};
use bedrock::entities::BlockBox;
use bedrock::fogs::fog_colours;
use bedrock::font::Font;
use bedrock::maps;
use bedrock::models;
use bedrock::packs::{PackStack, read_latest};
use blocks::Registry;
use scene::{RenderBox, Scene, Watch};
use world::Dimension;

use super::traced_pictures;
use crate::{JobState, Packs};

/// The Nether's biomes: the id, the identifier of the fog settings and the colour without them.
pub(crate) const BIOMES: [(i32, &str, [u8; 3]); 5] = [
    (8, "minecraft:fog_hell", [0x33, 0x08, 0x08]),
    (178, "minecraft:fog_soulsand_valley", [0x1B, 0x47, 0x45]),
    (179, "minecraft:fog_crimson_forest", [0x33, 0x03, 0x03]),
    (180, "minecraft:fog_warped_forest", [0x1A, 0x05, 0x1A]),
    (181, "minecraft:fog_basalt_deltas", [0x68, 0x5F, 0x70]),
];

/// The Nether's fog colour per biome id.
pub(super) fn nether_fogs(stack: &PackStack) -> Vec<(i32, [u8; 3])> {
    let identifiers = BIOMES.map(|b| b.1);
    let read = fog_colours(stack, &identifiers);
    BIOMES
        .iter()
        .zip(read)
        .map(|(&(id, _, fallback), c)| (id, c.unwrap_or(fallback)))
        .collect()
}

/// How far (in blocks) past the box the foot of an armor stand may be for it to reach in.
const STAND_REACH: i32 = 2;

/// What the block states of `scene` do not say: bed colours, sign texts, banners, framed items,
/// armor stands.
pub(super) fn details(
    world: &BedrockWorld,
    packs: &Packs,
    stack: &PackStack,
    bbox: RenderBox,
    scene: &Scene,
    registry: &Registry,
    state: &JobState,
) -> Details {
    let area = BlockBox {
        min: bbox.min,
        max: bbox.max,
    };
    let entities = world.block_entities(bbox.dim, &area);
    let mut font = Font::from_packs(packs.dir(), stack);
    let mut sources = Sources {
        font: &mut font,
        has_image: &|key| stack.files.contains_key(key),
        read: &|path| read_latest(packs.dir(), stack, path),
        image: &|key| atlas::load_texture(stack, key).ok(),
        map: &|id| maps::map_image_name(world, id),
        block_model: &|state| models::build_model(stack, state),
    };
    let mut found = details::block_details(
        &entities.values,
        |[x, y, z]| {
            // Asked for partners of chests too, which may lie outside the box.
            if !bbox.contains(x, y, z) {
                return None;
            }
            let id = scene.model_id(scene.cell(x, y, z))?;
            Some((registry.states(id), registry.get(id)))
        },
        &mut sources,
        || state.cancelled(),
    );
    let near = BlockBox {
        min: bbox.min.map(|v| v.saturating_sub(STAND_REACH)),
        max: bbox.max.map(|v| v.saturating_add(STAND_REACH)),
    };
    let stands = world.armor_stands(bbox.dim, &near);
    details::armor_stands(
        &stands.values,
        &|path| read_latest(packs.dir(), stack, path),
        &sources,
        &mut found,
        || state.cancelled(),
    );
    found
}

/// The game's pictures of the sun, the full moon and (in the overworld) the clouds, as the tracer
/// takes them; in the End those of its sky's pattern and purple glow, and in the Nether none. A
/// picture that is not there or not square is left out.
pub(super) fn sky_pictures(stack: &PackStack, dim: Dimension) -> Vec<u32> {
    let square = |key: &str| {
        let image = stack.image(&format!("textures/environment/{key}")).ok();
        image.filter(|i| i.width == i.height)
    };
    match dim {
        Dimension::Nether => Vec::new(),
        Dimension::End => traced_pictures([square("end_sky"), square("end_flash"), None]),
        Dimension::Overworld => {
            // Four phases across and two down; the first is the full moon.
            let moon = stack.image("textures/environment/moon_phases").ok();
            let full = moon.and_then(|i| {
                let side = i.width / 4;
                let rows = i.pixels.chunks_exact(i.width as usize * 4);
                let full: Vec<u8> = rows
                    .take(side as usize)
                    .flat_map(|row| &row[..side as usize * 4])
                    .copied()
                    .collect();
                (i.height == 2 * side).then_some(blocks::image::RgbaImage {
                    width: side,
                    height: side,
                    pixels: full,
                })
            });
            traced_pictures([square("sun"), full, square("clouds")])
        }
    }
}
