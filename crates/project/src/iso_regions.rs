//! Turns regions of the isometric view into what a [`gpu::RegionScene`] takes: the models, texture
//! images and biome colours that all regions share are kept here.

use std::collections::{BTreeSet, HashMap};

use blocks::atlas::{Atlas, models_image_keys};
use blocks::light::{SOLID, light_of};
use blocks::surface::TintColours;
use blocks::{ModelId, Registry};
use iso::{Region, RegionBrick};
use scene::{BRICK, CellModels};

use crate::{Packs, Tints};

/// One region made ready, with what it adds to the shared tables.
pub struct IsoPrepared {
    /// The models no region before this one had, as [`gpu::RegionScene::add_models`] takes them.
    pub models: trace::ModelWords,
    /// What each of those models does to light, as [`gpu::RegionScene::add_model_flags`] takes it.
    pub flags: Vec<u32>,
    /// The images no region before this one had.
    pub images: Vec<gpu::Image>,
    /// The directions the region holds, as [`iso::Region::sides`].
    pub sides: u8,
    /// The top blocks of the region, as [`crate::IsoTops`] holds them.
    pub(crate) tops: Box<[i16]>,
    /// The region itself.
    pub region: gpu::PreparedRegion,
    /// The identifiers of the blocks without files in the region.
    pub(crate) missing: Vec<String>,
}

/// The models and images of all regions of one scene; it needs no GPU, so a worker can own it.
///
/// The `models` and `images` of every [`IsoPrepared`] must reach the scene in the order they were
/// made, whether or not the region is added.
pub struct IsoLibrary<'a> {
    packs: &'a Packs,
    biome_tints: &'a Tints,
    /// The colours of the models, and of columns without a biome.
    default: TintColours,
    registry: Registry,
    /// The models in scene id order (id 1 first) and the id of each.
    models: Vec<ModelId>,
    ids: HashMap<ModelId, u16>,
    /// How many of `models` were handed out.
    sent: usize,
    /// Per scene id from 1 on of the models handed out: it gives light.
    emits: Vec<bool>,
    images: HashMap<String, u32>,
    colours: HashMap<u16, Option<TintColours>>,
}

impl<'a> IsoLibrary<'a> {
    /// An empty library; the cover of hidden bricks is scene id 1.
    pub fn new(packs: &'a Packs, biome_tints: &'a Tints) -> Result<IsoLibrary<'a>, String> {
        let default = biome_tints.colours("plains")?;
        let mut registry = Registry::new();
        let cover = iso::cover_model(&mut registry);
        Ok(IsoLibrary {
            packs,
            biome_tints,
            default,
            registry,
            models: vec![cover],
            ids: HashMap::from([(cover, 1)]),
            sent: 0,
            emits: Vec::new(),
            images: HashMap::new(),
            colours: HashMap::new(),
        })
    }

    /// Packs `region`: its palette as scene ids, its bricks and its column tints.
    pub fn prepare(&mut self, region: &Region) -> Result<IsoPrepared, String> {
        let mut missing = Vec::new();
        let lut = self.ids_of(region, &mut missing)?;
        let flags = self.new_flags();
        let (models, images) = self.new_models()?;

        let bbox = region.bbox();
        let tints = self.column_tints(region);
        let [_, bricks_y, _] = region.grid();
        let mut prepared = gpu::PreparedRegion::new(
            [region.pos().x, region.pos().z],
            bricks_y,
            top_of(region),
            |x, y, z, out| match region.brick(x, y, z) {
                RegionBrick::Empty => Some(0),
                RegionBrick::Hidden => Some(1),
                RegionBrick::Uniform(c) => Some(lut[usize::from(c)]),
                RegionBrick::Stored(cells) => {
                    for (o, &c) in out.iter_mut().zip(cells) {
                        *o = lut[usize::from(c)];
                    }
                    None
                }
            },
            |x, z| trace::column_words(&tints.columns[z * bbox.size()[0] + x]),
        );
        let emits = &self.emits;
        prepared.find_lamps(|id| emits[usize::from(id) - 1]);
        Ok(IsoPrepared {
            models,
            flags,
            images,
            sides: region.sides(),
            tops: crate::iso_pick::column_tops(region),
            region: prepared,
            missing,
        })
    }

    /// The scene id of every palette entry of `region` (0 is air); unknown models get new ids.
    fn ids_of(&mut self, region: &Region, missing: &mut Vec<String>) -> Result<Vec<u16>, String> {
        let mut cells = self.packs.cells(&mut self.registry);
        let mut lut = vec![0u16];
        for e in region.palette() {
            let found = cells.model(&e.layer0, e.layer1.as_ref(), e.ctx);
            let model = found.id;
            if found.fallback {
                for name in scene::missing_names(&mut cells, &e.layer0, e.layer1.as_ref()) {
                    if !missing.iter().any(|n| n == name) {
                        missing.push(name.to_string());
                    }
                }
            }
            let id = match self.ids.get(&model) {
                Some(&id) => id,
                None => {
                    self.models.push(model);
                    let id = u16::try_from(self.models.len())
                        .map_err(|_| "more than 65535 models in one scene".to_string())?;
                    self.ids.insert(model, id);
                    id
                }
            };
            lut.push(id);
        }
        Ok(lut)
    }

    /// The light flags of the models not handed out yet.
    fn new_flags(&self) -> Vec<u32> {
        self.models[self.sent..]
            .iter()
            .map(|&id| {
                let kind = light_of(self.registry.get(id), self.registry.states(id));
                let solid = u32::from(kind.loss >= SOLID) * trace::SOLID_CELL;
                solid | (u32::from(kind.darkens) * trace::DARK_CELL)
            })
            .collect()
    }

    /// The words of the models not handed out yet, with face places turned into image numbers,
    /// and the images not handed out yet.
    fn new_models(&mut self) -> Result<(trace::ModelWords, Vec<gpu::Image>), String> {
        let ids = &self.models[self.sent..];
        if ids.is_empty() {
            return Ok(Default::default());
        }
        // An atlas of these models' images alone, to compile them against.
        let keys: BTreeSet<String> = models_image_keys(&self.registry, ids);
        let atlas = self.packs.atlas(&keys).atlas;
        let mut words = trace::model_words(&self.registry, ids, &atlas, &self.default);
        self.emits.extend((0..ids.len()).map(|i| words.emits(i)));
        let mut images = Vec::new();
        let mut numbers: HashMap<[u32; 2], u32> = HashMap::new();
        for (key, &id) in &atlas.ids {
            let place = atlas.place(id);
            let next = self.images.len() as u32;
            let number = *self.images.entry(key.clone()).or_insert_with(|| {
                images.push(cut(&atlas, place));
                next
            });
            numbers.insert([place.x, place.y], number);
        }
        for face in words.faces.chunks_mut(trace::FACE_WORDS) {
            if face[0] != trace::NO_TEXTURE {
                let number = numbers.get(&[face[0], face[1]]);
                face[0] = *number.ok_or("a face lies outside its atlas")?;
                face[1] = 0;
            }
        }
        self.sent = self.models.len();
        Ok((words, images))
    }

    /// The tints of the region's own columns, blended as for a render.
    fn column_tints(&mut self, region: &Region) -> blocks::surface::ColumnTints {
        let (biome_tints, colours) = (self.biome_tints, &mut self.colours);
        iso::column_tints(
            std::slice::from_ref(region),
            region.bbox(),
            |id| {
                *colours
                    .entry(id)
                    .or_insert_with(|| biome_tints.of_id(i32::from(id)))
            },
            &self.default,
        )
    }
}

/// The pixels of one image of an atlas.
fn cut(atlas: &Atlas, place: blocks::atlas::Place) -> gpu::Image {
    let row = place.w as usize * 4;
    let mut rgba = Vec::with_capacity(row * place.h as usize);
    for y in place.y..place.y + place.h {
        let at = (y as usize * atlas.width as usize + place.x as usize) * 4;
        rgba.extend_from_slice(&atlas.levels[0][at..at + row]);
    }
    gpu::Image {
        width: place.w,
        height: place.h,
        rgba,
    }
}

/// The block y just above the highest brick a ray can see, the lowest y when there is none.
fn top_of(region: &Region) -> i32 {
    let [gx, gy, gz] = region.grid();
    let seen = |y| {
        (0..gz).any(|z| {
            (0..gx).any(|x| match region.brick(x, y, z) {
                RegionBrick::Empty | RegionBrick::Hidden => false,
                RegionBrick::Uniform(c) => c != 0,
                RegionBrick::Stored(_) => true,
            })
        })
    };
    let used = (0..gy).rev().find(|&y| seen(y)).map_or(0, |y| y + 1);
    region.bbox().min[1] + (used * BRICK) as i32
}
