//! The isometric view as tiles for a view that moves: regions are loaded by threads of their own,
//! and the tiles are drawn in short steps, first a quick picture of one ray per pixel, then path
//! samples, or without them the quick picture of more rays.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use map::{BiomeSource, TILE_PIXELS, TileKey};
use world::{Dimension, RegionPos, WorldSource};

mod draw;
mod plan;
mod swing;

pub use swing::IsoView;

use crate::iso_levels::LevelCache;
use crate::iso_loader::{LoadJob, Loader};
use crate::iso_pick::IsoTops;
use crate::iso_plane::{ISO_PITCH, IsoPlane};
use crate::iso_scene::{IsoScene, Limits};
use crate::{Error, OpenWorld, Packs, Tints, other};

/// The graphics memory used when nothing else is asked for.
pub const ISO_BUDGET: u64 = 3 << 29;
/// The samples of a finished tile when nothing else is asked for.
pub const ISO_SAMPLES: u32 = 64;
/// The longest a step waits for a region in one go.
const LONGEST_WAIT: Duration = Duration::from_millis(10);
/// About what it takes to draw the sums of one tile into its image.
const SHOWING: Duration = Duration::from_millis(5);
/// The game's brightness setting of the game's own light, which this view has no slider for.
const BRIGHTNESS: f32 = 0.5;
/// The samples all wanted tiles get before any gets more.
const FIRST_SAMPLES: u32 = 4;
/// The pixels around a tile that are traced with it for the noise filter and then left out, and
/// the filter's rounds, which reach about as far.
const MARGIN: u32 = 16;
const ROUNDS: usize = 3;
/// The most light a pixel gets back of what the filter cut off dots, in its own smoothed light:
/// the view is for looking around, where a place a little too dark is better than a soft spot.
const GIVEN_BACK: f32 = 0.5;
/// A tile's picture is filtered again when it has this many times the samples of the last one.
const CLEAN_AGAIN: u32 = 2;
/// Finished tiles kept that nobody took or wants.
const KEPT: usize = 64;
/// The bytes of a tile's image (its texture and pixel words), and of its sums and flags.
const IMAGE_BYTES: u64 = (TILE_PIXELS * TILE_PIXELS * 8) as u64;
const SUM_BYTES: u64 = (TILE_PIXELS * TILE_PIXELS * 16) as u64;

/// What isometric tiles are made of.
#[derive(Clone, Debug)]
pub struct IsoSettings {
    /// The dimension.
    pub dim: Dimension,
    /// The highest block that is there; `None` for all of them.
    pub cut: Option<i32>,
    /// The side the view looks from: 45, 135, 225 or 315 degrees.
    pub yaw: f64,
    /// The light, which holds the time of day.
    pub light: trace::PathSettings,
    /// The degrees the sun is turned from the direction of `light`, clockwise seen from above.
    pub sun_turn: u16,
    /// Flat light ([`gpu::flat_light`]) in place of `light`: the plain colours of the blocks. No
    /// samples are taken then.
    pub flat: bool,
    /// The game's own light in place of quick light, at the brightness of the middle. No samples
    /// are taken then; flat light goes before it.
    pub fancy: bool,
    /// The samples of a finished tile; 0 draws quick pictures only.
    pub samples: u32,
    /// Takes the noise out of the pictures of path samples.
    pub clean: bool,
    /// Where region files are kept; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    /// The graphics memory to stay below, in bytes.
    pub budget: u64,
    /// The CPU threads that load regions; `None` for all cores.
    pub threads: Option<usize>,
}

/// How far one tile is.
#[derive(Clone, Debug)]
pub enum IsoTile {
    /// Nothing is drawn, or the tile was never wanted or was dropped.
    Waiting,
    /// A picture of one ray per pixel from the regions that are there so far; transparent where
    /// a missing one could show. Its texture changes as more regions come.
    Draft(gpu::SharedImage),
    /// The quick picture, not yet the finished one.
    Quick(gpu::SharedImage),
    /// Path samples so far; in the middle of a pass some rows have more.
    Sampled(gpu::SharedImage, u32),
    /// All samples are in; no image when no region shows in the tile.
    Finished(Option<gpu::SharedImage>),
    /// The regions of the tile do not fit in the graphics memory.
    TooLarge,
}

/// What one [`IsoTiles::step`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IsoStep {
    /// The regions the wanted tiles still lack on the card.
    pub missing: usize,
    /// The wanted tiles that are not finished (too large ones do not count).
    pub unfinished: usize,
    /// The wanted tiles whose picture or state changed.
    pub changed: Vec<TileKey>,
    /// Finished tiles that were drawn once more, now from complete regions, to be taken again.
    pub redone: Vec<TileKey>,
}

/// What [`IsoTiles`] has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IsoStats {
    /// Region files read.
    pub read: u64,
    /// Regions scanned.
    pub scanned: u64,
    /// Regions put on the card, and taken off it.
    pub added: u64,
    pub removed: u64,
    /// Tiles drawn with their first quick picture.
    pub quick: u64,
    /// Batches of path samples.
    pub batches: u64,
    /// The graphics memory now, and the most it was.
    pub bytes: u64,
    pub peak_bytes: u64,
}

/// What the view has measured of the look it draws, each in seconds as time goes by; `None`
/// where nothing was measured yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IsoPace {
    /// To draw one finished tile.
    pub tile: Option<f64>,
    /// To scan a region, to read its file, and to make its light levels.
    pub scan: Option<f64>,
    pub read: Option<f64>,
    pub lit: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Waiting,
    Shown,
    Finished,
    /// Finished with nothing to show.
    Empty,
    TooLarge,
}

impl State {
    /// 0 without a picture, 1 with one, 2 when it is final.
    fn level(self) -> u8 {
        match self {
            State::Waiting | State::TooLarge => 0,
            State::Shown => 1,
            State::Finished | State::Empty => 2,
        }
    }

    fn is_open(self) -> bool {
        matches!(self, State::Waiting | State::Shown)
    }
}

/// A tile that is wanted or kept.
#[derive(Default)]
struct Entry {
    state: State,
    image: Option<gpu::ViewImage>,
    /// The sums of a tile being sampled.
    session: Option<gpu::PathSession>,
    samples: u32,
    /// The samples of the filtered picture in `image`; 0 before the first.
    cleaned: u32,
    /// For a far tile: how far each of its four parts is in `rgba`, and their samples.
    seen: [u8; 4],
    part_samples: [u32; 4],
    part_empty: [bool; 4],
    rgba: Vec<u8>,
    changed: bool,
    /// The step that last wanted it.
    used: u64,
    /// The drafts drawn into `image` while waiting, and the regions that showed in the last one.
    drafts: u32,
    drafted: usize,
    drafted_at: Option<Instant>,
    /// For a far tile: the draft of each part that is in `rgba`.
    part_drafts: [u32; 4],
    /// The picture has shading and was drawn from regions that lacked sides.
    rough: bool,
    /// Being drawn once more: nothing of it is shown until it is finished.
    quiet: bool,
    /// In the game's own light: the regions of the tile whose levels the picture was drawn with,
    /// and whether it has all rays and waits for the others.
    lit: usize,
    waits: bool,
    /// The time its picture has taken to draw.
    spent: Duration,
}

/// The regions of one tile.
struct Need {
    key: TileKey,
    phase: u8,
    /// The regions whose blocks can show in it.
    view: Vec<RegionPos>,
    /// Those and the ones that light or shade them, nearest first.
    all: Vec<RegionPos>,
}

/// The tiles of the isometric view of one world, made step by step; see [`with_iso_tiles`].
pub struct IsoTiles {
    loader: Loader,
    scene: IsoScene,
    plane: IsoPlane,
    /// The light and the turn of its sun as given; [`IsoTiles::light`] is what is drawn with.
    given: trace::PathSettings,
    sun_turn: u16,
    flat: bool,
    fancy: bool,
    samples: u32,
    clean: bool,
    /// The noise filter, made at its first use; all tiles share it.
    cleaner: Option<gpu::Cleaner>,
    /// The rays per pixel of a finished tile without samples.
    rays: u32,
    budget: u64,
    heights: (i32, i32),
    dim: Dimension,
    cut: Option<i32>,
    /// The highest block that is there for the rays; `None` for all of them.
    ceiling: Option<i32>,
    /// Where the top blocks of the regions loaded are noted.
    tops: Option<Arc<IsoTops>>,
    /// The regions the world has.
    existing: Vec<RegionPos>,
    entries: HashMap<TileKey, Entry>,
    /// Tiles that were finished rough, to be drawn once more when nothing else waits.
    again: HashSet<TileKey>,
    clock: u64,
    stats: IsoStats,
    /// The blocks without files of the regions taken in.
    missing: BTreeSet<String>,
    /// Regions are needed with all sides from the first picture on.
    whole: bool,
    /// The time spent drawing tiles of this look, and those finished.
    drawing: Duration,
    finished: u64,
    /// The levels whose tiles a test says do not fit.
    #[cfg(test)]
    dense: Vec<map::MapLevel>,
}

/// Starts the threads that load regions, calls `work` with the tiles on the device `gpu`, and ends
/// the threads.
pub fn with_iso_tiles<R>(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    gpu: &gpu::Gpu,
    settings: &IsoSettings,
    work: impl FnOnce(&mut IsoTiles) -> R,
) -> Result<R, Error> {
    let done = with_iso_tiles_unless(opened, packs, biome_tints, gpu, settings, &|| false, work)?;
    done.ok_or_else(|| Error::Other("nothing asked for a stop".to_string()))
}

/// Like [`with_iso_tiles`], but `None` without calling `work` when `stop` says yes while the
/// device is being set up, which takes seconds on a first run.
pub fn with_iso_tiles_unless<R>(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    gpu: &gpu::Gpu,
    settings: &IsoSettings,
    stop: &dyn Fn() -> bool,
    work: impl FnOnce(&mut IsoTiles) -> R,
) -> Result<Option<R>, Error> {
    let heights = iso::heights(settings.dim, settings.cut).map_err(Error::Other)?;
    let view = opened.view_source(packs);
    let source: &dyn WorldSource = &*view;
    let (cache, levels) = match (&settings.cache_dir, packs.cache_stamp(source)) {
        (Some(dir), Some(stamp)) => {
            let cache = iso::IsoCache::new(dir, stamp.clone(), settings.cut, iso::MARGIN);
            let levels = LevelCache::new(cache.clone(), stamp, settings.cut);
            (Some(cache), Some(levels))
        }
        _ => (None, None),
    };
    let chunks = source.chunks(settings.dim).map_err(other)?;
    let mut existing: Vec<RegionPos> = chunks.iter().map(|c| c.region()).collect();
    existing.sort_unstable();
    existing.dedup();

    let plane = IsoPlane::new(settings.yaw);
    let side = side_of(settings.yaw)?;
    let mut scene = IsoScene::new(gpu, heights, settings.budget, side).map_err(Error::Other)?;
    // The pipelines take a moment to build; no step should wait for that.
    if stop() {
        return Ok(None);
    }
    scene.scene.prepare_quick().map_err(Error::Other)?;
    if stop() {
        return Ok(None);
    }
    let vibrant = settings.light.vibrant;
    scene.scene.prepare_path(vibrant).map_err(Error::Other)?;
    // That of the game's own light too, when it is the look from the start.
    if settings.fancy {
        scene.scene.fancy_painter().map_err(Error::Other)?;
    }
    if stop() {
        return Ok(None);
    }
    gpu::ViewImage::new(&scene.scene, [1, 1]).map_err(Error::Other)?;

    let biomes = opened.biomes();
    let job = LoadJob {
        source,
        packs,
        biome_tints,
        biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
        dim: settings.dim,
        cut: settings.cut,
        cache: cache.as_ref(),
        levels: levels.as_ref(),
        threads: settings.threads,
    };
    Ok(Some(std::thread::scope(|scope| {
        let mut tiles = IsoTiles {
            loader: Loader::start(scope, job, side),
            scene,
            plane,
            given: settings.light,
            sun_turn: settings.sun_turn,
            flat: settings.flat,
            fancy: settings.fancy,
            samples: settings.samples,
            clean: settings.clean,
            cleaner: None,
            rays: gpu::QUICK_RAYS,
            budget: settings.budget,
            heights,
            dim: settings.dim,
            cut: settings.cut,
            ceiling: None,
            tops: None,
            existing,
            entries: HashMap::new(),
            again: HashSet::new(),
            clock: 0,
            stats: IsoStats::default(),
            missing: BTreeSet::new(),
            whole: false,
            drawing: Duration::ZERO,
            finished: 0,
            #[cfg(test)]
            dense: Vec::new(),
        };
        work(&mut tiles)
    })))
}

/// The direction of `yaw` as a bit.
fn side_of(yaw: f64) -> Result<u8, Error> {
    let direction = iso::Direction::of_yaw(yaw);
    let direction = direction.ok_or_else(|| Error::Other(format!("yaw {yaw} is no side")))?;
    Ok(direction.bit())
}

/// The sRGB colour of the sky where no land is, in this light: the byte seen along the view's
/// rays, which all look down at [`ISO_PITCH`].
pub fn iso_sky(light: &trace::PathSettings) -> [u8; 3] {
    let [x, y, z] = light.sun;
    let day = trace::day_factor(y / (x * x + y * y + z * z).sqrt());
    let seen = light
        .place
        .plain_sky()
        .unwrap_or_else(|| trace::sky_radiance(-ISO_PITCH.to_radians().sin()).map(|c| c * day));
    // The mood of Vibrant goes over the bytes, as on the tiles.
    let plain = trace::PathSettings {
        vibrant: false,
        ..*light
    };
    // The settings were checked when the tiles drew with them; black for a broken one.
    let sky = trace::finish_path(1, 1, &seen, 1, &plain)
        .map_or([0; 3], |out| std::array::from_fn(|k| out.image.rgb[k]));
    if light.vibrant {
        trace::vibrant_bytes(sky)
    } else {
        sky
    }
}

/// The direction towards the sun, turned by `degrees` around the upright axis, clockwise seen
/// from above (east goes to south); its height stays.
pub fn turn_sun([x, y, z]: [f64; 3], degrees: u16) -> [f64; 3] {
    // A whole turn is not to change the last bits.
    if degrees.is_multiple_of(360) {
        return [x, y, z];
    }
    let (sin, cos) = f64::from(degrees % 360).to_radians().sin_cos();
    [x * cos - z * sin, y, x * sin + z * cos]
}

/// The seed of a tile's samples, so that the noise does not repeat from tile to tile.
pub fn iso_tile_seed(key: TileKey) -> u64 {
    let parts = [
        key.level.pixels_per_block() as u64,
        key.level.blocks_per_pixel() as u64,
        key.x as u64,
        key.z as u64,
    ];
    parts.iter().fold(0x1234_5678_9abc_def0, |h, &v| {
        let mut z = (h ^ v).wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

impl IsoTiles {
    /// Looks from another side; the tiles are dropped, the regions stay.
    pub fn set_side(&mut self, yaw: f64) {
        self.plane = IsoPlane::new(yaw);
        // A yaw that is no side of the view keeps the regions as they are.
        if let Ok(side) = side_of(yaw) {
            self.scene.side = side;
            self.loader.set_side(side);
        }
        self.drop_tiles();
    }

    /// Drops the tiles, and with them what was to be drawn once more.
    fn drop_tiles(&mut self) {
        self.entries.clear();
        self.again.clear();
    }

    /// Changes the light, such as the time of day; the tiles are dropped, the regions stay.
    pub fn set_light(&mut self, light: trace::PathSettings) {
        // Another look takes another time per tile.
        if self.given.vibrant != light.vibrant {
            self.forget_pace();
        }
        self.given = light;
        self.drop_tiles();
    }

    /// Turns the sun by `degrees` from the direction of the light; the tiles are dropped, the
    /// regions stay.
    pub fn set_sun_turn(&mut self, degrees: u16) {
        self.sun_turn = degrees;
        self.drop_tiles();
    }

    /// Changes between flat light and the light given; the tiles are dropped, the regions stay.
    pub fn set_flat(&mut self, flat: bool) {
        self.flat = flat;
        self.forget_pace();
        self.drop_tiles();
    }

    /// Changes between quick light and the game's own; the tiles are dropped, the regions stay.
    pub fn set_fancy(&mut self, fancy: bool) {
        self.fancy = fancy;
        self.forget_pace();
        self.drop_tiles();
    }

    /// Whether the tiles are drawn in the game's own light.
    fn fancy(&self) -> bool {
        self.fancy && !self.flat
    }

    /// How the game's own light is drawn.
    fn look() -> gpu::FancyLook {
        gpu::FancyLook {
            brightness: BRIGHTNESS,
            numbers: gpu::FancyNumbers::default(),
        }
    }

    /// The painter of the game's own light for what the card holds now; `None` in other light.
    fn painter(&mut self) -> Result<Option<gpu::FancyPainter>, Error> {
        let painter = self.fancy().then(|| self.scene.scene.fancy_painter());
        painter.transpose().map_err(Error::Other)
    }

    /// The light the tiles are drawn in.
    fn light(&self) -> trace::PathSettings {
        if self.flat {
            return gpu::flat_light();
        }
        let light = trace::PathSettings {
            sun: turn_sun(self.given.sun, self.sun_turn),
            ..self.given
        };
        if self.fancy() {
            // The game's own light has no exposure.
            return trace::PathSettings {
                exposure: 0.0,
                ..light
            };
        }
        light
    }

    /// The samples of a finished tile: none in flat light, in the game's own or under a ceiling.
    fn samples(&self) -> u32 {
        if self.flat || self.fancy || self.ceiling.is_some() {
            0
        } else {
            self.samples
        }
    }

    /// The pixels traced around a tile whose samples are filtered.
    fn margin(&self) -> u32 {
        if self.clean && self.samples() > 0 {
            MARGIN
        } else {
            0
        }
    }

    /// The bytes of the sums and flags of one tile being sampled.
    fn sum_bytes(&self) -> u64 {
        if self.margin() == 0 {
            return SUM_BYTES;
        }
        let side = TILE_PIXELS as u64 + 2 * u64::from(self.margin());
        side * side * 20
    }

    /// The rays per pixel of a finished tile without samples.
    fn rays(&self) -> u32 {
        if self.ceiling.is_some() { 1 } else { self.rays }
    }

    /// Draws from now on as if every block above `ceiling` were not there, without loading the
    /// regions anew: a tile is finished with its first picture of one ray per pixel, and what was
    /// never read of a region shows grey. The tiles are dropped, the regions stay.
    pub fn set_ceiling(&mut self, ceiling: Option<i32>) {
        if self.ceiling != ceiling {
            self.ceiling = ceiling;
            self.entries.clear();
        }
    }

    /// Loads no more regions until the next step and gives up the scans that run, so that another
    /// maker has the CPU.
    pub fn pause(&mut self) {
        self.loader.pause();
    }

    /// Changes the graphics memory to stay below; regions leave as others are added.
    pub fn set_budget(&mut self, bytes: u64) {
        self.budget = bytes;
        self.scene.limits = Limits::of(bytes);
    }

    /// Notes the top blocks of every region loaded from now on in `tops`.
    pub fn keep_tops(&mut self, tops: Arc<IsoTops>) {
        self.tops = Some(tops);
    }

    /// The height just past the highest block rays can meet.
    fn roof(&self) -> i32 {
        let (min_y, max_y) = self.heights;
        self.ceiling
            .map_or(max_y, |c| c.saturating_add(1).clamp(min_y, max_y))
    }

    /// Changes the rays per pixel of a finished tile without samples, 1 to 256 (it starts at
    /// [`gpu::QUICK_RAYS`]); the tiles are dropped, the regions stay.
    pub fn set_rays(&mut self, rays: u32) {
        self.rays = rays.clamp(1, 256);
        self.drop_tiles();
    }

    /// Changes the samples of a finished tile, 0 for quick pictures only; the tiles are
    /// dropped, the regions stay.
    pub fn set_samples(&mut self, samples: u32) {
        self.samples = samples;
        self.forget_pace();
        self.drop_tiles();
    }

    /// The sRGB colour of the sky where nothing is hit, in the light at hand: the byte the path
    /// tracer shows there, the same for every pixel as the rays are parallel. An empty tile is all
    /// of this colour.
    pub fn sky(&self) -> [u8; 3] {
        iso_sky(&self.light())
    }

    /// The identifiers of the blocks without files that the regions taken in have.
    pub fn missing_blocks(&self) -> &BTreeSet<String> {
        &self.missing
    }

    /// The plane the tiles lie in.
    pub fn plane(&self) -> IsoPlane {
        self.plane
    }

    /// How far the tile `key` is.
    pub fn tile(&self, key: TileKey) -> IsoTile {
        let Some(e) = self.entries.get(&key) else {
            return IsoTile::Waiting;
        };
        if e.quiet && e.state.is_open() {
            return IsoTile::Waiting;
        }
        let image = e.image.as_ref().map(gpu::ViewImage::shared);
        match (e.state, image) {
            (State::Waiting, Some(image)) if e.drafts > 0 => IsoTile::Draft(image),
            (State::Shown, Some(image)) if e.samples == 0 => IsoTile::Quick(image),
            (State::Shown, Some(image)) => IsoTile::Sampled(image, e.samples),
            (State::Finished, image) => IsoTile::Finished(image),
            (State::Empty, _) => IsoTile::Finished(None),
            (State::TooLarge, _) => IsoTile::TooLarge,
            _ => IsoTile::Waiting,
        }
    }

    /// [`IsoTiles::tile`] of `key`; a finished tile is dropped, as the caller now has it.
    pub fn take(&mut self, key: TileKey) -> IsoTile {
        let tile = self.tile(key);
        if matches!(tile, IsoTile::Finished(_)) {
            self.entries.remove(&key);
        }
        tile
    }

    /// The RGBA bytes of a tile's picture, row by row; `None` when it has none.
    pub fn read_tile(&self, key: TileKey) -> Result<Option<Vec<u8>>, Error> {
        let image = self.entries.get(&key).filter(|e| e.state.level() > 0);
        let image = image.filter(|e| !(e.quiet && e.state.is_open()));
        let image = image.and_then(|e| e.image.as_ref());
        image.map(|i| i.read().map_err(Error::Other)).transpose()
    }

    /// For a picture that is saved, before the first step: every region is loaded with all
    /// sides, so that no tile is drawn from regions that lack some and none has to be drawn once
    /// more; and the card's memory stays within the budget.
    pub(crate) fn keep_whole(&mut self) {
        self.whole = true;
        let nether = self.dim == Dimension::Nether;
        self.scene
            .shares_for_saving(self.budget, self.fancy(), nether);
    }

    /// From now on a quarter of the samples per pixel, at least one, for tiles that are scaled
    /// down to half their size: the samples fall at random places of a pixel, so four such
    /// pixels make one as good as any other, with its grain. Gives the samples before. The rays
    /// of pictures without samples have fixed places and stay. No tile may be under way.
    pub(crate) fn quarter_samples(&mut self) -> u32 {
        let was = self.samples;
        // No samples stay none.
        self.samples = was.div_ceil(4);
        was
    }

    /// Takes back the samples [`IsoTiles::quarter_samples`] gave.
    pub(crate) fn restore_samples(&mut self, samples: u32) {
        self.samples = samples;
    }

    /// From now on the tiles of `levels` count as not fitting in the budget.
    #[cfg(test)]
    pub(crate) fn lack_room_for(&mut self, levels: &[map::MapLevel]) {
        self.dense = levels.to_vec();
        self.drop_tiles();
    }

    /// Counts `time` spent drawing the tile `key`, and the tile once it is finished.
    fn spent(&mut self, key: TileKey, time: Duration) {
        if let Some(e) = self.entries.get_mut(&key) {
            e.spent += time;
            if e.state == State::Finished {
                self.drawing += std::mem::take(&mut e.spent);
                self.finished += 1;
            }
        }
    }

    /// The time per tile starts anew, as another look takes another time.
    fn forget_pace(&mut self) {
        (self.drawing, self.finished) = (Duration::ZERO, 0);
    }

    /// What has been measured so far.
    pub fn pace(&self) -> IsoPace {
        let tile = (self.finished > 0).then(|| self.drawing.as_secs_f64() / self.finished as f64);
        IsoPace {
            tile,
            ..self.loader.pace()
        }
    }

    /// The counts and the memory so far.
    pub fn stats(&self) -> IsoStats {
        let (read, scanned) = self.loader.counts();
        IsoStats {
            read,
            scanned,
            added: self.scene.added,
            removed: self.scene.removed,
            bytes: self.scene.card_bytes() + self.tile_bytes(),
            ..self.stats
        }
    }

    /// Whether finished tiles wait to be drawn once more: [`IsoTiles::step`] does that when
    /// none of its wanted tiles is unfinished, also with none wanted.
    pub fn redraws(&self) -> bool {
        !self.again.is_empty() && self.ceiling.is_none()
    }

    /// The tiles to draw once more now: none while a tile of `wanted` waits. A tile with shading
    /// drawn from regions that lacked sides can have a few wrong shadow pixels.
    fn redo(&mut self, wanted: &[TileKey]) -> Vec<TileKey> {
        let done = |k| self.entries.get(k).is_some_and(|e| !e.state.is_open());
        if !self.redraws() || !wanted.iter().all(done) {
            return Vec::new();
        }
        let mut keys: Vec<TileKey> = self.again.iter().copied().collect();
        keys.sort_by_key(|k| {
            (
                k.z,
                k.x,
                k.level.blocks_per_pixel(),
                k.level.pixels_per_block(),
            )
        });
        let started = |k| {
            let entry = self.entries.get(k);
            entry.is_some_and(|e| e.quiet && e.state.is_open())
        };
        let new: Vec<TileKey> = keys.iter().filter(|&k| !started(k)).copied().collect();
        // All parts first, as a part may be one of the tiles itself.
        for &key in &new {
            self.drop_parts(key);
        }
        for key in new {
            let entry = Entry {
                quiet: true,
                ..Entry::default()
            };
            self.entries.insert(key, entry);
        }
        keys
    }

    /// Drops the parts kept of a far tile, which may be rough.
    fn drop_parts(&mut self, key: TileKey) {
        for child in crate::iso_far::children(key).into_iter().flatten() {
            self.entries.remove(&child);
            self.drop_parts(child);
        }
    }

    /// One short round of about `for_how_long` towards the tiles `wanted`, most urgent first.
    /// Another list may be given each time.
    pub fn step(&mut self, wanted: &[TileKey], for_how_long: Duration) -> Result<IsoStep, Error> {
        let deadline = Instant::now() + for_how_long;
        // A tile that is lacking anyway is drawn as any other.
        for key in wanted {
            match self.entries.get_mut(key) {
                Some(e) if !e.state.is_open() => {}
                entry => {
                    if let Some(e) = entry {
                        e.quiet = false;
                    }
                    self.again.remove(key);
                }
            }
        }
        let redo = self.redo(wanted);
        let mut all = wanted.to_vec();
        all.extend(redo.iter().filter(|k| !wanted.contains(k)));
        let (leaves, fars) = self.want(&all);
        let mut needs = self.plan(&leaves);
        let mut ranks = self.ranks(&needs);

        // What the threads have ready.
        let mut received = false;
        while Instant::now() < deadline {
            if !self.receive(Duration::ZERO, &needs, &ranks)? {
                break;
            }
            received = true;
        }
        if received {
            needs = self.plan(&leaves);
            ranks = self.ranks(&needs);
        }

        // Drawing once more asks for complete regions, as path samples do.
        let redoing = !redo.is_empty();
        self.scene.complete = self.whole || redoing || self.sampling(&needs);
        let mut worked = false;
        let mut stale = HashSet::new();
        // Another one only when there is time for one as long as the last, and for showing
        // what is sampled.
        let mut last = Duration::ZERO;
        while !worked || Instant::now() + last + SHOWING * (stale.len() as u32) < deadline {
            // The samples need other regions than the quick pictures: from the next step on.
            if (self.whole || redoing || self.sampling(&needs)) != self.scene.complete {
                break;
            }
            let Some(at) = self.pick(&needs) else {
                break;
            };
            let started = Instant::now();
            self.draw(&needs[at], &mut stale)?;
            last = started.elapsed();
            self.spent(needs[at].key, last);
            worked = true;
        }
        // Drafts only in time that no tile with all its regions has a use for.
        worked |= self.draft(&needs, deadline)?;
        for key in stale {
            let started = Instant::now();
            self.show_samples(key)?;
            self.spent(key, started.elapsed());
        }
        for key in fars {
            self.compose(key, &all)?;
        }
        self.account();

        let hurried = self.ceiling.is_some();
        let (wanted_regions, lit) = self.requests(&needs);
        self.loader
            .want(wanted_regions, self.scene.complete, hurried, lit);
        let lacking = |quiet: bool| -> HashSet<RegionPos> {
            needs
                .iter()
                .filter(|n| {
                    let entry = self.entries.get(&n.key);
                    entry.is_some_and(|e| e.state.is_open() && (quiet || !e.quiet))
                })
                .flat_map(|n| n.all.iter().copied())
                .filter(|&r| !self.scene.holds(r) || self.fancy() && !self.scene.lit(r))
                .collect()
        };
        // What is drawn once more is waited for, but not told of.
        let (waited, missing) = (lacking(true), lacking(false).len());
        // With nothing to draw, the step waits for a region instead of being called in a loop.
        if !worked && !received && !waited.is_empty() {
            // Not the whole time left: a wait may end late, and adding takes some more.
            let left = deadline.saturating_duration_since(Instant::now());
            self.receive(left.min(LONGEST_WAIT), &needs, &ranks)?;
        }

        let mut redone = Vec::new();
        for key in redo {
            match self.entries.get(&key).map(|e| e.state) {
                Some(State::Finished | State::Empty) => redone.push(key),
                // The picture there is stays.
                Some(State::TooLarge) => {
                    self.entries.remove(&key);
                }
                _ => continue,
            }
            self.again.remove(&key);
        }
        let mut changed = Vec::new();
        let mut unfinished = 0;
        for &key in wanted {
            if let Some(e) = self.entries.get_mut(&key) {
                if std::mem::take(&mut e.changed) {
                    changed.push(key);
                }
                unfinished += usize::from(e.state.is_open());
                if e.state == State::Finished && e.rough {
                    self.again.insert(key);
                }
            }
        }
        Ok(IsoStep {
            missing,
            unfinished,
            changed,
            redone,
        })
    }

    /// True when path samples are what is drawn next: every tile of `needs` has its picture.
    fn sampling(&self, needs: &[Need]) -> bool {
        let waiting = |n: &Need| {
            let entry = self.entries.get(&n.key);
            entry.is_some_and(|e| e.state == State::Waiting)
        };
        self.samples() > 0 && !needs.iter().any(waiting)
    }

    /// The bytes of the tiles' images and sums on the card, and of the noise filter.
    fn tile_bytes(&self) -> u64 {
        let sums = self.sum_bytes();
        let tiles: u64 = self
            .entries
            .values()
            .map(|e| {
                IMAGE_BYTES * u64::from(e.image.is_some()) + sums * u64::from(e.session.is_some())
            })
            .sum();
        tiles + self.cleaner.as_ref().map_or(0, gpu::Cleaner::card_bytes)
    }

    fn account(&mut self) {
        let bytes = self.scene.card_bytes() + self.tile_bytes();
        self.stats.peak_bytes = self.stats.peak_bytes.max(bytes);
    }
}

#[cfg(test)]
mod tests;
