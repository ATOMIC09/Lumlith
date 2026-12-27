//! Which edition a world and its game files belong to. Everything that opens, draws or names a
//! world asks here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ::bedrock::BedrockWorld;
use ::bedrock::atlas::{self, WorldAtlas};
use ::bedrock::biome_names::biome_name;
use ::bedrock::biomes::{ChunkBiomes, read_chunk_biomes};
use ::bedrock::chest_halves::{ChunkEntities, ViewSource};
use ::bedrock::details::Details;
use ::bedrock::packs::{PackStack, RgbaImage};
use ::bedrock::scene_cells::{BedrockCells, BedrockRules};
use ::bedrock::shown_names;
use ::bedrock::tints::BiomeTints;
use ::java::{JavaCells, JavaRules, JavaWorld};
use blocks::atlas::pack_images;
use blocks::surface::TintColours;
use blocks::{Context, Registry};
use map::{BiomeGrid, BiomeSource};
use scene::{CellModel, CellModels, CellRules, RenderBox, Scene};
use world::{BlockState, Bounds, Chunk, ChunkPos, Dimension, WorldError, WorldSource};

use crate::{Error, JobState, Kind, OpenWorld, other};

mod bedrock;
mod java;
mod stamp;
#[cfg(test)]
mod stamp_tests;

#[cfg(test)]
pub(crate) use self::bedrock::BIOMES;
pub(crate) use self::java::{JavaFiles, jar as java_jar};

/// Bedrock Edition or Java Edition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
    Bedrock,
    Java,
}

impl Edition {
    /// The name for people.
    pub fn name(self) -> &'static str {
        match self {
            Edition::Bedrock => "Bedrock",
            Edition::Java => "Java",
        }
    }
}

/// The game's opened files and where they came from.
pub struct Packs {
    dir: PathBuf,
    files: Files,
    /// The game's part of [`Packs::cache_stamp`].
    stamp: Vec<u8>,
}

/// The files, by edition.
enum Files {
    Bedrock(Box<PackStack>),
    Java(Box<JavaFiles>),
}

impl Packs {
    /// The opened Bedrock resource packs of the folder `dir`.
    pub(crate) fn from_bedrock(dir: PathBuf, stack: PackStack) -> Packs {
        let stamp = stamp::bedrock(&dir, &stack);
        Packs {
            dir,
            stamp,
            files: Files::Bedrock(Box::new(stack)),
        }
    }

    /// The opened files of the Java game in the jar `jar`.
    pub(crate) fn from_java(jar: PathBuf, files: JavaFiles) -> Packs {
        let stamp = stamp::java(&jar, files.game.version());
        Packs {
            dir: jar,
            stamp,
            files: Files::Java(Box::new(files)),
        }
    }

    /// The edition the files belong to.
    pub fn edition(&self) -> Edition {
        match &self.files {
            Files::Bedrock(_) => Edition::Bedrock,
            Files::Java(_) => Edition::Java,
        }
    }

    /// The version of the Java game these files are, if they are Java's.
    pub fn java_version(&self) -> Option<&crate::JavaVersion> {
        match &self.files {
            Files::Bedrock(_) => None,
            Files::Java(java) => Some(java.game.version()),
        }
    }

    /// The resource packs folder; for Java the game's jar.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The opened pack stack, if these are Bedrock's files.
    pub fn bedrock(&self) -> Option<&PackStack> {
        match &self.files {
            Files::Bedrock(stack) => Some(stack),
            Files::Java(_) => None,
        }
    }

    /// Cell models that add to `registry`, built from these files.
    pub fn cells<'a>(&'a self, registry: &'a mut Registry) -> Cells<'a> {
        match &self.files {
            Files::Bedrock(stack) => Cells::Bedrock(BedrockCells::new(stack, registry)),
            Files::Java(java) => Cells::Java(Box::new(JavaCells::new(&java.game, registry))),
        }
    }

    /// Like [`Packs::cells`], for the plain map: what moves a little beside the middle of its
    /// block in a scene stays in the middle.
    pub fn map_cells<'a>(&'a self, registry: &'a mut Registry) -> Cells<'a> {
        match &self.files {
            Files::Bedrock(stack) => Cells::Bedrock(BedrockCells::centred(stack, registry)),
            Files::Java(java) => Cells::Java(Box::new(JavaCells::centred(&java.game, registry))),
        }
    }

    /// The edition's rules of which cells depend on their neighbours.
    pub fn rules(&self) -> Box<dyn CellRules + '_> {
        match &self.files {
            Files::Bedrock(_) => Box::new(BedrockRules),
            Files::Java(java) => Box::new(JavaRules::new(&java.game)),
        }
    }

    /// The image of `key` as the atlas takes it.
    pub fn texture(&self, key: &str) -> Result<RgbaImage, String> {
        match &self.files {
            Files::Bedrock(stack) => atlas::load_texture(stack, key),
            Files::Java(java) => java.game.texture(key),
        }
    }

    /// The atlas of the images of `keys`.
    pub fn atlas(&self, keys: &BTreeSet<String>) -> WorldAtlas {
        self.atlas_with(keys, &BTreeMap::new())
    }

    /// Like [`Packs::atlas`], with the image of a key in `generated` taken from there.
    pub fn atlas_with(
        &self,
        keys: &BTreeSet<String>,
        generated: &BTreeMap<String, RgbaImage>,
    ) -> WorldAtlas {
        match &self.files {
            Files::Bedrock(stack) => atlas::build_atlas_with(stack, keys, generated),
            Files::Java(java) => pack_images(keys, &mut |key| match generated.get(key) {
                Some(image) => Ok(image.clone()),
                None => java.game.texture(key),
            }),
        }
    }

    /// Loads the biome tints.
    pub fn load_tints(&self) -> Result<Tints, Error> {
        match &self.files {
            Files::Bedrock(stack) => BiomeTints::load(&self.dir, stack)
                .map(Tints::Bedrock)
                .map_err(other),
            Files::Java(java) => ::java::BiomeTints::load(&java.game)
                .map(Tints::Java)
                .map_err(other),
        }
    }

    /// The pictures of the sky of `dim`, as the tracer takes them.
    pub fn sky_pictures(&self, dim: Dimension) -> Vec<u32> {
        match &self.files {
            Files::Bedrock(stack) => self::bedrock::sky_pictures(stack, dim),
            Files::Java(java) => self::java::sky_pictures(&java.game, dim),
        }
    }

    /// The Nether's fog colour per biome id.
    pub fn nether_fogs(&self) -> Vec<(i32, [u8; 3])> {
        match &self.files {
            Files::Bedrock(stack) => self::bedrock::nether_fogs(stack),
            Files::Java(java) => ::java::sky::nether_fogs(&java.game),
        }
    }

    /// The name of a block for people.
    pub fn block_name(&self, state: &BlockState) -> String {
        match &self.files {
            Files::Bedrock(_) => shown_names::block(state),
            Files::Java(java) => java.names.block(state),
        }
    }

    /// The name of a numeric biome id for people, `None` for an unknown id.
    pub fn biome_name(&self, id: i32) -> Option<String> {
        match &self.files {
            Files::Bedrock(_) => shown_names::biome(id),
            Files::Java(java) => java.names.biome(id),
        }
    }

    /// The identifier, without `minecraft:`, of a numeric biome id; `None` for an unknown id.
    pub fn biome_identifier(&self, id: i32) -> Option<&str> {
        match &self.files {
            Files::Bedrock(_) => biome_name(id),
            Files::Java(java) => java.names.biome_identifier(id),
        }
    }
}

/// The pictures of the sky as the tracer takes them: the sun, moon and clouds, or in the End its
/// pattern and glow.
fn traced_pictures([first, second, third]: [Option<RgbaImage>; 3]) -> Vec<u32> {
    fn part(image: &Option<RgbaImage>) -> Option<(u32, &[u8])> {
        image.as_ref().map(|i| (i.width, &i.pixels[..]))
    }
    trace::sky_pictures(part(&first), part(&second), part(&third))
}

/// The cell models of one edition and the registry they are in.
pub enum Cells<'a> {
    /// Bedrock's models.
    Bedrock(BedrockCells<'a>),
    /// Java's models.
    Java(Box<JavaCells<'a>>),
}

impl Cells<'_> {
    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        match self {
            Cells::Bedrock(cells) => cells.registry(),
            Cells::Java(cells) => cells.registry(),
        }
    }
}

impl CellModels for Cells<'_> {
    fn rules(&self) -> &dyn CellRules {
        match self {
            Cells::Bedrock(cells) => cells.rules(),
            Cells::Java(cells) => cells.rules(),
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
            Cells::Java(cells) => cells.model(layer0, layer1, ctx),
        }
    }
}

/// The biome tints of a world.
pub enum Tints {
    /// Bedrock's tints.
    Bedrock(BiomeTints),
    /// Java's tints.
    Java(::java::BiomeTints),
}

impl Tints {
    /// The colours of the biome `name`, or a text saying that there is none.
    pub fn colours(&self, name: &str) -> Result<TintColours, String> {
        match self {
            Tints::Bedrock(tints) => tints.colours(name),
            Tints::Java(tints) => tints.colours(name),
        }
    }

    /// The colours of the biome with the numeric id `id`, `None` when it is not known.
    pub fn of_id(&self, id: i32) -> Option<TintColours> {
        match self {
            Tints::Bedrock(tints) => biome_name(id).and_then(|name| tints.colours(name).ok()),
            Tints::Java(tints) => tints.of_id(id),
        }
    }

    /// The water coverages the biomes have (three in Bedrock, one in Java), each once, smallest
    /// first.
    pub fn coverages(&self) -> Vec<f32> {
        match self {
            Tints::Bedrock(tints) => {
                let mut coverages: Vec<f32> = tints.iter().map(|t| t.transparency).collect();
                coverages.sort_by(f32::total_cmp);
                coverages.dedup();
                coverages
            }
            Tints::Java(tints) => tints.coverages(),
        }
    }
}

/// The biomes of a world.
pub enum WorldBiomes<'a> {
    /// The biomes of a Bedrock world.
    Bedrock(&'a BedrockWorld),
    /// The biomes of a Java world.
    Java(&'a JavaWorld),
}

/// The biome ids of one Bedrock chunk.
struct Grid(ChunkBiomes);

impl BiomeGrid for Grid {
    fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32> {
        self.0.id_at(x, y, z)
    }
}

/// The biome ids of one Java chunk.
struct JavaGrid(::java::ChunkBiomes);

impl BiomeGrid for JavaGrid {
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
            WorldBiomes::Java(world) => Ok(world
                .chunk_biomes(dim, pos)?
                .map(|b| Box::new(JavaGrid(b)) as Box<dyn BiomeGrid>)),
        }
    }
}

/// A world passed on as it is.
struct AsIs<'a>(&'a dyn WorldSource);

impl WorldSource for AsIs<'_> {
    fn dimensions(&self) -> Vec<Dimension> {
        self.0.dimensions()
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        self.0.chunks(dim)
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        self.0.read_chunk(dim, pos)
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        self.0.bounds(dim)
    }

    fn stamp(&self) -> Option<Vec<u8>> {
        self.0.stamp()
    }
}

impl OpenWorld {
    /// The biomes of the world, if it has any.
    pub fn biomes(&self) -> Option<WorldBiomes<'_>> {
        match &self.kind {
            Kind::Synthetic(_) => None,
            Kind::Bedrock(world, _) => Some(WorldBiomes::Bedrock(world)),
            Kind::Java(world) => Some(WorldBiomes::Java(world)),
        }
    }

    /// The world as the map and the isometric view read it. In a Bedrock world, chests of a pair
    /// say which half they are, and armor stands are built from `packs` (see [`ViewSource`]); the
    /// states of a Java world say all that is known.
    pub fn view_source<'a>(&'a self, packs: &'a Packs) -> Box<dyn WorldSource + 'a> {
        match (&self.kind, &packs.files) {
            (Kind::Java(_), _) | (_, Files::Java(_)) => Box::new(AsIs(self.source())),
            (_, Files::Bedrock(stack)) => {
                let entities = self.bedrock().map(|w| w as &dyn ChunkEntities);
                Box::new(ViewSource::new(self.source(), entities).with_stands(stack))
            }
        }
    }
}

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
            self::bedrock::details(world, packs, stack, bbox, scene, registry, state)
        }
        _ => Details::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Folders;

    /// A scene of the chunks around the origin of the world `name` under the files of `packs`.
    fn build(folders: &Folders, data: &Path, name: &str, packs: &Packs) -> Scene {
        let world = data.join(name);
        let world = folders.open_world(world.to_str().unwrap()).unwrap();
        let bbox = RenderBox::new(Dimension::Overworld, [-32, -64, -32], [32, 128, 32]).unwrap();
        let mut registry = Registry::new();
        let mut cells = packs.cells(&mut registry);
        scene::build(world.source(), bbox, &mut cells).unwrap().0
    }

    #[test]
    fn the_other_editions_files_do_not_panic() {
        let set = |name| std::env::var_os(name).map(PathBuf::from);
        let (Some(data), Some(packs_dir), Some(java_dir)) = (
            set("LUMLITH_DATA"),
            set("LUMLITH_PACKS"),
            set("LUMLITH_JAVA"),
        ) else {
            eprintln!("LUMLITH_DATA, LUMLITH_PACKS or LUMLITH_JAVA is not set; skipping");
            return;
        };
        let folders = Folders {
            packs_dir: Some(packs_dir),
            java_dir: Some(java_dir),
            ..Folders::default()
        };
        let world = |name: &str| {
            let spec = data.join(name);
            folders.open_world(spec.to_str().unwrap()).unwrap()
        };
        let (bedrock, java) = (world("4-chunks"), world("java-test"));
        let bedrock_packs = folders.packs_for(&bedrock).unwrap();
        let java_packs = folders.packs_for(&java).unwrap();
        assert_eq!(bedrock_packs.edition(), Edition::Bedrock);
        assert_eq!(java_packs.edition(), Edition::Java);
        assert!(!java_packs.sky_pictures(Dimension::Overworld).is_empty());
        assert_eq!(java_packs.nether_fogs().len(), 5);
        let tints = java_packs.load_tints().unwrap();
        assert!(tints.colours("plains").is_ok());
        build(&folders, &data, "java-test", &bedrock_packs);
        build(&folders, &data, "4-chunks", &java_packs);
        build(&folders, &data, "java-test", &java_packs);
    }
}
