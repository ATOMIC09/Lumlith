//! A render box of a world with everything a tracer needs, loaded once.

use bedrock::atlas::{self, WorldAtlas};
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::{ColumnTints, TintColours};
use scene::{BuildStats, RenderBox, Scene, drop_aside};
use trace::{Tracer, Watch};

use crate::{Error, JobState, OpenWorld, Packs, Stage, column_tints::column_tints_watched, other};

/// A scene with its models, atlas and tints.
pub struct LoadedScene {
    scene: Scene,
    registry: Registry,
    atlas: WorldAtlas,
    tint_colours: TintColours,
    columns: Option<(ColumnTints, usize)>,
    stats: BuildStats,
}

impl LoadedScene {
    /// Loads `bbox` of the world; `None` when `state` was cancelled.
    ///
    /// With `world_tints` each block column of a Bedrock world is tinted by its own biome,
    /// otherwise every column takes `tint_colours`.
    pub fn load(
        opened: &OpenWorld,
        packs: &Packs,
        biome_tints: &BiomeTints,
        tint_colours: TintColours,
        world_tints: bool,
        bbox: RenderBox,
        state: &JobState,
    ) -> Result<Option<LoadedScene>, Error> {
        let stack = packs.stack();
        if state.cancelled() {
            return Ok(None);
        }
        state.set_stage(Stage::World);
        let mut registry = Registry::new();
        let mut cells = BedrockCells::new(stack, &mut registry);
        let built = scene::build_watched(opened.source(), bbox, &mut cells, state);
        let Some((scene, stats)) = built.map_err(other)? else {
            return Ok(None);
        };
        state.set_stage(Stage::Textures);
        let keys = atlas::model_image_keys(&registry);
        let atlas = atlas::build_atlas(stack, &keys);
        if state.cancelled() {
            drop_aside(scene);
            return Ok(None);
        }
        state.set_stage(Stage::Tints);
        let columns = match opened.bedrock() {
            Some(world) if world_tints => {
                let tints = column_tints_watched(
                    world,
                    scene.bbox(),
                    stack,
                    biome_tints,
                    &tint_colours,
                    state,
                )
                .map_err(Error::Other)?;
                let Some(tints) = tints else {
                    drop_aside(scene);
                    return Ok(None);
                };
                Some(tints)
            }
            _ => None,
        };
        if state.cancelled() {
            drop_aside((scene, columns));
            return Ok(None);
        }
        Ok(Some(LoadedScene {
            scene,
            registry,
            atlas,
            tint_colours,
            columns,
            stats,
        }))
    }

    /// A tracer of this scene with its column tints and aimed rays on.
    pub fn tracer(&self) -> Tracer<'_> {
        let tracer = Tracer::new(
            &self.scene,
            &self.registry,
            &self.atlas.atlas,
            &self.tint_colours,
        );
        match &self.columns {
            Some((grid, _)) => tracer.with_column_tints(grid.clone()),
            None => tracer,
        }
    }

    /// The scene.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The models of the scene.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The texture atlas and the textures it is missing.
    pub fn atlas(&self) -> &WorldAtlas {
        &self.atlas
    }

    /// The tint colours used where no column tint applies.
    pub fn tint_colours(&self) -> &TintColours {
        &self.tint_colours
    }

    /// The column tints, if the columns take the world's own.
    pub fn column_tints(&self) -> Option<&ColumnTints> {
        self.columns.as_ref().map(|(grid, _)| grid)
    }

    /// How many distinct biomes the column tints come from.
    pub fn column_biomes(&self) -> Option<usize> {
        self.columns.as_ref().map(|(_, count)| *count)
    }

    /// The counts and timings of the scene build.
    pub fn stats(&self) -> &BuildStats {
        &self.stats
    }
}
