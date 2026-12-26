//! Which edition a world and its game files belong to. Everything that opens, draws or names a
//! world asks here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bedrock::BedrockWorld;
use bedrock::atlas::{self, WorldAtlas};
use bedrock::biome_names::biome_name;
use bedrock::biomes::{ChunkBiomes, read_chunk_biomes};
use bedrock::chest_halves::{ChunkEntities, ViewSource};
use bedrock::details::{self, Details, Sources};
use bedrock::entities::BlockBox;
use bedrock::fogs::fog_colours;
use bedrock::font::Font;
use bedrock::maps;
use bedrock::models;
use bedrock::packs::{PackStack, RgbaImage, read_latest};
use bedrock::scene_cells::{BedrockCells, BedrockRules};
use bedrock::shown_names;
use bedrock::tints::BiomeTints;
use blocks::surface::TintColours;
use blocks::{Context, Registry};
use map::{BiomeGrid, BiomeSource};
use scene::{CellModel, CellModels, CellRules, RenderBox, Scene, Watch};
use world::{BlockState, ChunkPos, Dimension, WorldError, WorldSource};

use crate::{Error, JobState, Kind, OpenWorld, other};

/// The game's opened files and the folder they came from.
pub struct Packs {
    dir: PathBuf,
    files: Files,
}

/// The files, by edition.
enum Files {
    Bedrock(Box<PackStack>),
}

impl Packs {
    /// The opened Bedrock resource packs of the folder `dir`.
    pub(crate) fn from_bedrock(dir: PathBuf, stack: PackStack) -> Packs {
        Packs {
            dir,
            files: Files::Bedrock(Box::new(stack)),
        }
    }

    /// The resource packs folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The opened pack stack, if these are Bedrock's files.
    pub fn bedrock(&self) -> Option<&PackStack> {
        match &self.files {
            Files::Bedrock(stack) => Some(stack),
        }
    }

    /// Cell models that add to `registry`, built from these files.
    pub fn cells<'a>(&'a self, registry: &'a mut Registry) -> Cells<'a> {
        match &self.files {
            Files::Bedrock(stack) => Cells::Bedrock(BedrockCells::new(stack, registry)),
        }
    }

    /// The edition's rules of which cells depend on their neighbours.
    pub fn rules(&self) -> &'static dyn CellRules {
        match &self.files {
            Files::Bedrock(_) => &BedrockRules,
        }
    }

    /// The image of `key` as the atlas takes it.
    pub fn texture(&self, key: &str) -> Result<RgbaImage, String> {
        match &self.files {
            Files::Bedrock(stack) => atlas::load_texture(stack, key),
        }
    }

    /// The atlas of the images of `keys`.
    pub fn atlas(&self, keys: &BTreeSet<String>) -> WorldAtlas {
        match &self.files {
            Files::Bedrock(stack) => atlas::build_atlas(stack, keys),
        }
    }

    /// Like [`Packs::atlas`], with the image of a key in `generated` taken from there.
    pub fn atlas_with(
        &self,
        keys: &BTreeSet<String>,
        generated: &BTreeMap<String, RgbaImage>,
    ) -> WorldAtlas {
        match &self.files {
            Files::Bedrock(stack) => atlas::build_atlas_with(stack, keys, generated),
        }
    }

    /// Loads the biome tints.
    pub fn load_tints(&self) -> Result<Tints, Error> {
        match &self.files {
            Files::Bedrock(stack) => BiomeTints::load(&self.dir, stack)
                .map(Tints::Bedrock)
                .map_err(other),
        }
    }

    /// The pictures of the sky of `dim`, as the tracer takes them.
    pub fn sky_pictures(&self, dim: Dimension) -> Vec<u32> {
        match &self.files {
            Files::Bedrock(stack) => bedrock_sky_pictures(stack, dim),
        }
    }

    /// The Nether's fog colour per biome id.
    pub fn nether_fogs(&self) -> Vec<(i32, [u8; 3])> {
        match &self.files {
            Files::Bedrock(stack) => {
                let identifiers = BIOMES.map(|b| b.1);
                let read = fog_colours(stack, &identifiers);
                BIOMES
                    .iter()
                    .zip(read)
                    .map(|(&(id, _, fallback), c)| (id, c.unwrap_or(fallback)))
                    .collect()
            }
        }
    }

    /// The name of a block for people.
    pub fn block_name(&self, state: &BlockState) -> String {
        match &self.files {
            Files::Bedrock(_) => shown_names::block(state),
        }
    }

    /// The name of a numeric biome id for people, `None` for an unknown id.
    pub fn biome_name(&self, id: i32) -> Option<String> {
        match &self.files {
            Files::Bedrock(_) => shown_names::biome(id),
        }
    }
}

/// The Nether's biomes: the id, the identifier of the fog settings and the colour without them.
pub(crate) const BIOMES: [(i32, &str, [u8; 3]); 5] = [
    (8, "minecraft:fog_hell", [0x33, 0x08, 0x08]),
    (178, "minecraft:fog_soulsand_valley", [0x1B, 0x47, 0x45]),
    (179, "minecraft:fog_crimson_forest", [0x33, 0x03, 0x03]),
    (180, "minecraft:fog_warped_forest", [0x1A, 0x05, 0x1A]),
    (181, "minecraft:fog_basalt_deltas", [0x68, 0x5F, 0x70]),
];

/// The cell models of one edition and the registry they are in.
pub enum Cells<'a> {
    /// Bedrock's models.
    Bedrock(BedrockCells<'a>),
}

impl Cells<'_> {
    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        match self {
            Cells::Bedrock(cells) => cells.registry(),
        }
    }
}

impl CellModels for Cells<'_> {
    fn rules(&self) -> &dyn CellRules {
        match self {
            Cells::Bedrock(cells) => cells.rules(),
        }
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        match self {
            Cells::Bedrock(cells) => cells.model(layer0, layer1, ctx),
        }
    }
}

/// The biome tints of a world.
pub enum Tints {
    /// Bedrock's tints.
    Bedrock(BiomeTints),
}

impl Tints {
    /// The colours of the biome `name`, or a text saying that there is none.
    pub fn colours(&self, name: &str) -> Result<TintColours, String> {
        match self {
            Tints::Bedrock(tints) => tints.colours(name),
        }
    }

    /// The colours of the biome with the numeric id `id`, `None` when it is not known.
    pub fn of_id(&self, id: i32) -> Option<TintColours> {
        match self {
            Tints::Bedrock(tints) => biome_name(id).and_then(|name| tints.colours(name).ok()),
        }
    }

    /// The water coverages the biomes have (three in the game), each once, smallest first.
    pub fn coverages(&self) -> Vec<f32> {
        match self {
            Tints::Bedrock(tints) => {
                let mut coverages: Vec<f32> = tints.iter().map(|t| t.transparency).collect();
                coverages.sort_by(f32::total_cmp);
                coverages.dedup();
                coverages
            }
        }
    }
}

/// The biomes of a world.
pub enum WorldBiomes<'a> {
    /// The biomes of a Bedrock world.
    Bedrock(&'a BedrockWorld),
}

/// The biome ids of one Bedrock chunk.
struct Grid(ChunkBiomes);

impl BiomeGrid for Grid {
    fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32> {
        self.0.id_at(x, y, z)
    }
}

impl BiomeSource for WorldBiomes<'_> {
    fn chunk_biomes(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<Box<dyn BiomeGrid>>, WorldError> {
        match self {
            WorldBiomes::Bedrock(world) => Ok(read_chunk_biomes(world, dim, pos)?
                .map(|b| Box::new(Grid(b)) as Box<dyn BiomeGrid>)),
        }
    }
}

impl OpenWorld {
    /// The biomes of the world, if it has any.
    pub fn biomes(&self) -> Option<WorldBiomes<'_>> {
        self.bedrock().map(WorldBiomes::Bedrock)
    }

    /// The world as the map and the isometric view read it: chests of a pair say which half they
    /// are, and armor stands are built from `packs` (see [`ViewSource`]).
    pub fn view_source<'a>(&'a self, packs: &'a Packs) -> Box<dyn WorldSource + 'a> {
        match &packs.files {
            Files::Bedrock(stack) => {
                let entities = self.bedrock().map(|w| w as &dyn ChunkEntities);
                Box::new(ViewSource::new(self.source(), entities).with_stands(stack))
            }
        }
    }
}

/// How far (in blocks) past the box the foot of an armor stand may be for it to reach in.
const STAND_REACH: i32 = 2;

/// What the block states of `scene` do not say: bed colours, sign texts, banners, framed items,
/// armor stands. Empty unless both the world and the files are Bedrock's.
pub(crate) fn world_details(
    opened: &OpenWorld,
    packs: &Packs,
    bbox: RenderBox,
    scene: &Scene,
    registry: &Registry,
    state: &JobState,
) -> Details {
    match (&opened.kind, &packs.files) {
        (Kind::Bedrock(world, _), Files::Bedrock(stack)) => {
            let area = BlockBox {
                min: bbox.min,
                max: bbox.max,
            };
            let entities = world.block_entities(bbox.dim, &area);
            let mut font = Font::from_packs(packs.dir(), stack);
            let mut sources = Sources {
                font: &mut font,
                has_image: &|key| stack.files.contains_key(key),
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
        (Kind::Synthetic(_), _) => Details::default(),
    }
}

/// The game's pictures of the sun, the full moon and (in the overworld) the clouds, as the tracer
/// takes them; in the End those of its sky's pattern and purple glow, and in the Nether none. A
/// picture that is not there or not square is left out.
fn bedrock_sky_pictures(stack: &PackStack, dim: Dimension) -> Vec<u32> {
    let square = |key: &str| {
        let image = stack.image(&format!("textures/environment/{key}")).ok();
        image.filter(|i| i.width == i.height)
    };
    match dim {
        Dimension::Nether => return Vec::new(),
        Dimension::End => {
            let (pattern, glow) = (square("end_sky"), square("end_flash"));
            return trace::sky_pictures(
                pattern.as_ref().map(|i| (i.width, &i.pixels[..])),
                glow.as_ref().map(|i| (i.width, &i.pixels[..])),
                None,
            );
        }
        Dimension::Overworld => {}
    }
    let clouds = square("clouds");
    let sun = square("sun");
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
        (i.height == 2 * side).then_some((side, full))
    });
    trace::sky_pictures(
        sun.as_ref().map(|i| (i.width, &i.pixels[..])),
        full.as_ref().map(|(side, rgba)| (*side, &rgba[..])),
        clouds.as_ref().map(|i| (i.width, &i.pixels[..])),
    )
}
