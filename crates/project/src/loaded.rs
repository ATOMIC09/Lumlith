//! A render box of a world with everything a tracer needs, loaded once.

use bedrock::atlas::{self, WorldAtlas};
use bedrock::details::{self, DetailCounts, Details, Sources};
use bedrock::entities::BlockBox;
use bedrock::font::Font;
use bedrock::models;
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
    details: DetailCounts,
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
        // What the block states do not say: bed colours, sign texts, banners, framed items.
        let found = match opened.bedrock() {
            Some(world) => {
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
                    block_model: &|state| models::build_model(stack, state),
                };
                details::block_details(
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
                )
            }
            None => Details::default(),
        };
        if state.cancelled() {
            drop_aside(scene);
            return Ok(None);
        }
        let (scene, counts) = details::apply(scene, &mut registry, &found.list).map_err(other)?;
        if state.cancelled() {
            drop_aside(scene);
            return Ok(None);
        }
        state.set_stage(Stage::Textures);
        let keys = atlas::model_image_keys(&registry);
        let atlas = atlas::build_atlas_with(stack, &keys, &found.images);
        if state.cancelled() {
            drop_aside(scene);
            return Ok(None);
        }
        state.set_stage(Stage::Tints);
        let columns = match opened.bedrock() {
            Some(world) if world_tints => {
                let tints = column_tints_watched(world, &scene, biome_tints, &tint_colours, state)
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
        state.set_loaded();
        Ok(Some(LoadedScene {
            scene,
            registry,
            atlas,
            tint_colours,
            columns,
            stats,
            details: counts,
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

    /// How many details (bed colours, sign texts, banners, items, chest halves) are in the scene and how many were left out.
    pub fn details(&self) -> DetailCounts {
        self.details
    }

    /// The counts and timings of the scene build.
    pub fn stats(&self) -> &BuildStats {
        &self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::AtlasBuilder;
    use blocks::{Material, ModelFace, Opacity, Part};
    use trace::Camera;
    use world::Dimension;

    #[test]
    fn a_detail_reaching_into_the_next_cell_shows_whole_on_cpu_and_gpu() {
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [3, 1, 1]).unwrap();
        let scene = Scene::from_cells(bbox, Vec::new(), |_, _, _| 0).unwrap();
        let mut registry = Registry::new();
        // An upright quad from x 4 to 28 sixteenths, half of its second half in the next cell.
        // Its image is not in the atlas, so it shows magenta.
        let quad = Part::quad(
            [
                [4.0, 16.0, 8.0],
                [28.0, 16.0, 8.0],
                [28.0, 0.0, 8.0],
                [4.0, 0.0, 8.0],
            ],
            ModelFace::new("none"),
            Material::plain(Opacity::Cutout),
        );
        let detail = details::Detail {
            cell: [0; 3],
            replace: false,
            parts: vec![quad],
        };
        let (scene, counts) = details::apply(scene, &mut registry, &[detail]).unwrap();
        assert_eq!((counts.drawn, counts.left_out), (1, 0));
        let atlas = AtlasBuilder::new().build(atlas::PAD);
        let colours = TintColours::default();
        let tracer = Tracer::new(&scene, &registry, &atlas, &colours);
        // Parallel rays along -z, one pixel per sixteenth.
        let camera = Camera {
            eye: [1.5, 0.5, 3.0],
            yaw: 180.0,
            pitch: 0.0,
            fov: 90.0,
            horizontal_fov: false,
            width: 48,
            height: 16,
            ortho: Some(1.0),
        };
        let whole = |rgb: &[u8]| {
            for (i, p) in rgb.as_chunks::<3>().0.iter().enumerate() {
                let x = i % 48;
                assert_eq!(
                    *p == [255, 0, 255],
                    (4..28).contains(&x),
                    "pixel column {x}"
                );
            }
        };
        let cpu = trace::render(&tracer, &camera, &trace::Settings::default()).unwrap();
        whole(&cpu.image.rgb);

        let _guard = gpu::test_lock();
        let device = match gpu::Gpu::open(None) {
            Ok(device) => device,
            Err(e) if e.contains("no GPU adapter") => {
                eprintln!("no GPU adapter; skipping");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let uploaded = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
        let params = gpu::CameraParams::new(&camera, uploaded.box_min());
        whole(&gpu::render_albedo(&uploaded, &params).unwrap().rgb);
    }
}
