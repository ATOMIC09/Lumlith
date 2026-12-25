//! A render box of a world with everything a tracer needs, loaded once.

use bedrock::atlas::{self, WorldAtlas};
use bedrock::details::{self, DetailCounts, Details, Sources};
use bedrock::entities::BlockBox;
use bedrock::font::Font;
use bedrock::maps;
use bedrock::models;
use bedrock::packs::{PackStack, read_latest};
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::{ColumnTints, TintColours};
use scene::{BuildStats, RenderBox, Scene, drop_aside};
use std::collections::BTreeMap;
use trace::{PathSettings, Tracer, Watch};
use world::Dimension;

use crate::nether_fog::{self, FogGrid};
use crate::{
    Error, JobState, Mode, OpenWorld, Packs, SceneFile, Stage, column_tints::column_tints_watched,
    other,
};

/// A scene with its models, atlas and tints.
pub struct LoadedScene {
    scene: Scene,
    registry: Registry,
    atlas: WorldAtlas,
    tint_colours: TintColours,
    columns: Option<(ColumnTints, usize)>,
    stats: BuildStats,
    sky_pictures: Vec<u32>,
    /// The fog colours of the biomes; only in the Nether.
    fog: Option<FogGrid>,
    details: DetailCounts,
    missing: BTreeMap<String, usize>,
}

/// How far (in blocks) past the box the foot of an armor stand may be for it to reach in.
const STAND_REACH: i32 = 2;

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
        // What the block states do not say: bed colours, sign texts, banners, framed items, armor
        // stands.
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
        let sky_pictures = sky_pictures(stack, bbox.dim);
        let fog = match opened.bedrock() {
            Some(world) if bbox.dim == Dimension::Nether => {
                let grid = FogGrid::load(world, stack, &bbox, state).map_err(other)?;
                let Some(grid) = grid else {
                    drop_aside((scene, columns));
                    return Ok(None);
                };
                Some(grid)
            }
            _ => None,
        };
        state.set_loaded();
        Ok(Some(LoadedScene {
            scene,
            registry,
            atlas,
            tint_colours,
            columns,
            stats,
            sky_pictures,
            fog,
            details: counts,
            missing: found.missing,
        }))
    }

    /// A tracer of this scene with its column tints and aimed rays on.
    pub fn tracer(&self) -> Tracer<'_> {
        let tracer = Tracer::new(
            &self.scene,
            &self.registry,
            &self.atlas.atlas,
            &self.tint_colours,
        )
        .with_sky_pictures(self.sky_pictures.clone());
        match &self.columns {
            Some((grid, _)) => tracer.with_column_tints(grid.clone()),
            None => tracer,
        }
    }

    /// The path settings of `scene`, in the Nether with the fog colour of the biomes around its
    /// camera.
    pub fn path_settings(&self, scene: &SceneFile) -> PathSettings {
        nether_fog::path_settings(scene, self.fog.as_ref())
    }

    /// What is rendered of `scene`, lit by [`LoadedScene::path_settings`].
    pub fn mode(&self, scene: &SceneFile) -> Mode {
        match scene.mode() {
            Mode::Path(_) => Mode::Path(self.path_settings(scene)),
            Mode::Albedo => Mode::Albedo,
        }
    }

    /// The fog colours, for a holder that drops the scene.
    pub(crate) fn fog_grid(&self) -> Option<&FogGrid> {
        self.fog.as_ref()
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

    /// What details were left out, by what they are or their item's name.
    pub fn missing_details(&self) -> &BTreeMap<String, usize> {
        &self.missing
    }

    /// How many details (bed colours, sign texts, banners, items, chest halves, armor stands) are in the scene and how many were left out.
    pub fn details(&self) -> DetailCounts {
        self.details
    }

    /// The counts and timings of the scene build.
    pub fn stats(&self) -> &BuildStats {
        &self.stats
    }
}

/// The game's pictures of the sun, the full moon and (in the overworld) the clouds, as the tracer
/// takes them; in the End those of its sky's pattern and purple glow, and in the Nether none. A
/// picture that is not there or not square is left out.
fn sky_pictures(stack: &PackStack, dim: Dimension) -> Vec<u32> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::AtlasBuilder;
    use blocks::{Material, ModelFace, Opacity, Part};
    use trace::Camera;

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
            Err(e) if e.contains("no graphics card") => {
                eprintln!("no GPU adapter; skipping");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let uploaded = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
        let params = gpu::CameraParams::new(&camera, uploaded.box_min());
        whole(&gpu::render_albedo(&uploaded, &params).unwrap().rgb);
    }

    #[test]
    fn a_stand_on_the_border_of_four_cells_is_drawn_whole() {
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [2, 2, 2]).unwrap();
        let scene = Scene::from_cells(bbox, Vec::new(), |_, _, _| 0).unwrap();
        // One flat box from x -8 to 8 and y 8 to 24 sixteenths about the foot, which lies on a
        // corner of four cells.
        let geometry = r#"{"minecraft:geometry": [{"description": {
            "identifier": "geometry.armor_stand", "texture_width": 64, "texture_height": 64},
            "bones": [{"name": "body", "cubes": [
                {"origin": [-8, 8, -1], "size": [16, 16, 2], "uv": [0, 0]}]}]}]}"#;
        let read = |path: &str| {
            path.ends_with("armor_stand.geo.json")
                .then(|| geometry.into())
        };
        let image = |_: &str| {
            Some(bedrock::packs::RgbaImage {
                width: 64,
                height: 64,
                pixels: vec![255; 64 * 64 * 4],
            })
        };
        let mut font = Font::new(8, 0, |_| None);
        let sources = Sources {
            font: &mut font,
            has_image: &|_| false,
            image: &image,
            map: &|_| None,
            block_model: &|_| (blocks::Family::Unknown, blocks::Model::air()),
        };
        let mut found = Details::default();
        let stand = bedrock::entities::ArmorStand {
            pos: [1.0, 0.0, 1.0],
            yaw: 0.0,
            armor: [None, None, None, None],
            main_hand: None,
            off_hand: None,
            pose: 0,
        };
        details::armor_stands(&[stand], &read, &sources, &mut found, || false);
        let mut registry = Registry::new();
        let (scene, counts) = details::apply(scene, &mut registry, &found.list).unwrap();
        assert_eq!((counts.drawn, counts.left_out), (1, 0));
        // The picture is not in the atlas, so the stand shows magenta.
        let atlas = AtlasBuilder::new().build(atlas::PAD);
        let colours = TintColours::default();
        let tracer = Tracer::new(&scene, &registry, &atlas, &colours);
        // Parallel rays along -z, one pixel per sixteenth of the 32 x 32 around the box's middle.
        let camera = Camera {
            eye: [1.0, 1.0, 4.0],
            yaw: 180.0,
            pitch: 0.0,
            fov: 90.0,
            horizontal_fov: false,
            width: 32,
            height: 32,
            ortho: Some(2.0),
        };
        let cpu = trace::render(&tracer, &camera, &trace::Settings::default()).unwrap();
        for (i, p) in cpu.image.rgb.as_chunks::<3>().0.iter().enumerate() {
            let (x, row) = (i % 32, i / 32);
            let inside = (8..24).contains(&x) && (8..24).contains(&row);
            assert_eq!(*p == [255, 0, 255], inside, "pixel {x} {row}");
        }
    }
}
