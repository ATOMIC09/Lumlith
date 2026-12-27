//! The thread that makes the isometric tiles of an opened world.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui;
use map::TileKey;
use project::{
    ISO_BUDGET, IsoPace, IsoSettings, IsoTile, IsoTiles, IsoTops, IsoView, SceneBox, SceneFile,
    SceneMode, Sun,
};
use world::Dimension;

use crate::map_worker::{MapPacks, SharedPacks};
use crate::opening::World;
use crate::script;

mod swing;

pub use swing::SwingAsk;
use swing::{Frame, Running};

/// How long regions are taken onto the card between two pictures of a swing.
const TAKE_IN: Duration = Duration::from_millis(3);

/// How long one step draws; a new request is seen between steps.
const STEP: Duration = Duration::from_millis(20);
/// How long a step under a ceiling may draw: all wanted tiles of one height are to come in one.
const CEILING_STEP: Duration = Duration::from_millis(250);
/// The graphics memory of a maker that only draws under a ceiling beside another one.
const SPARE_BUDGET: u64 = 1 << 29;
/// The folder of the region files, in the world's cache.
pub const REGION_FILES: &str = "iso";
/// The height-cut caches kept of a world.
const CUT_CACHES: usize = 8;

/// What an isometric picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IsoOf {
    /// The dimension, as its place in [`DIMENSIONS`].
    dim: u8,
    /// Blocks above this height are left out.
    pub cut: Option<i32>,
    /// Rays meet nothing above this height, drawn from the regions of `cut`: the quick picture
    /// that follows the pointer on the height scale.
    pub ceiling: Option<i32>,
    /// The side the view looks from, in degrees.
    pub yaw: u16,
    /// The time of day in game ticks, as the bits of the number.
    time: u64,
    /// The samples of a finished tile.
    pub samples: u32,
    /// The degrees the sun is turned, 0 to 359.
    pub turn: u16,
    /// Flat light: shading is off.
    pub flat: bool,
    /// The game's own light, which the sun's turn changes nothing in.
    pub fancy: bool,
    /// The look Vibrant, path traced.
    pub vibrant: bool,
}

/// The time of day, in game ticks, that flat light stands for: noon.
const FLAT_TICKS: f64 = 6000.0;

const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

impl IsoOf {
    /// The picture of these.
    pub fn new(dim: Dimension, cut: Option<i32>, yaw: u16, ticks: f64, samples: u32) -> IsoOf {
        let dim = DIMENSIONS.iter().position(|&d| d == dim).unwrap_or(0) as u8;
        IsoOf {
            dim,
            cut,
            ceiling: None,
            yaw,
            time: ticks.to_bits(),
            samples,
            turn: 0,
            flat: false,
            fancy: false,
            vibrant: false,
        }
    }

    /// The same looked at from `yaw`.
    pub fn seen_from(self, yaw: u16) -> IsoOf {
        IsoOf { yaw, ..self }
    }

    /// The same in the look Vibrant.
    pub fn vibrant(self) -> IsoOf {
        IsoOf {
            vibrant: true,
            ..self
        }
    }

    /// The same in the game's own light, without samples or a turned sun.
    pub fn fancy(self) -> IsoOf {
        IsoOf {
            samples: 0,
            turn: 0,
            fancy: true,
            ..self
        }
    }

    /// The same with the sun turned by `degrees`.
    pub fn turned(mut self, degrees: u16) -> IsoOf {
        self.turn = degrees % 360;
        self
    }

    /// The picture of the uncut world with rays that meet nothing above `y`: one ray per pixel.
    pub fn under(self, y: i32) -> IsoOf {
        IsoOf {
            cut: None,
            ceiling: Some(y),
            samples: 0,
            ..self
        }
    }

    /// The same without shading. The time, the sun and the samples change nothing then, so they
    /// are the same for all such pictures.
    pub fn flat(self) -> IsoOf {
        IsoOf {
            time: FLAT_TICKS.to_bits(),
            samples: 0,
            turn: 0,
            flat: true,
            fancy: false,
            vibrant: false,
            ..self
        }
    }

    /// The colour of the sky behind the tiles. The sun's turn does not change it.
    pub fn sky(&self) -> [u8; 3] {
        if self.flat {
            project::iso_sky(&gpu::flat_light())
        } else {
            project::iso_sky(&project::light_in(self.scene().path_settings(), self.dim()))
        }
    }

    /// The scene whose light is that of the time and the look.
    fn scene(&self) -> SceneFile {
        let mut scene = scene_at(self.ticks());
        if self.vibrant {
            scene.render.mode = SceneMode::Vibrant;
        }
        scene
    }

    /// The dimension.
    pub fn dim(&self) -> Dimension {
        DIMENSIONS[usize::from(self.dim)]
    }

    /// The time of day in game ticks.
    pub fn ticks(&self) -> f64 {
        f64::from_bits(self.time)
    }

    /// True when both pictures lie on the same plane, so that one can lie under the other.
    pub fn same_plane(&self, other: &IsoOf) -> bool {
        (self.dim, self.yaw) == (other.dim, other.yaw)
    }
}

/// What the tiles of `of` are made of.
pub fn settings_of(
    of: IsoOf,
    cache_dir: Option<PathBuf>,
    budget: u64,
    threads: usize,
) -> IsoSettings {
    IsoSettings {
        dim: of.dim(),
        cut: of.cut,
        yaw: f64::from(of.yaw),
        light: project::light_in(of.scene().path_settings(), of.dim()),
        sun_turn: of.turn,
        flat: of.flat,
        fancy: of.fancy,
        samples: of.samples,
        clean: true,
        cache_dir,
        budget,
        threads: Some(threads),
    }
}

/// The scene whose sun is that of a time of day.
pub fn scene_at(ticks: f64) -> SceneFile {
    let bounds = SceneBox {
        min: [0; 3],
        max: [1; 3],
    };
    let mut scene = SceneFile::for_box(String::new(), Dimension::Overworld, bounds);
    scene.render.sun = Sun::Time(ticks);
    scene
}

/// How far a tile is, and its picture.
pub enum Drawn {
    /// A picture of the regions there so far, transparent where one is missing.
    Draft(Arc<gpu::SharedImage>),
    /// A picture that is not the last.
    Partly(Arc<gpu::SharedImage>),
    /// The last picture; `None` where no land is.
    Finished(Option<Arc<gpu::SharedImage>>),
    /// The tile's regions do not fit on the card.
    TooLarge,
}

/// What one step of the worker gives, or why it ended.
pub enum Message {
    /// The state after a step.
    Step {
        /// What the tiles show.
        of: IsoOf,
        /// The wanted tiles that have something; a finished one now belongs to the window.
        tiles: Vec<(TileKey, Drawn)>,
        /// The regions the wanted tiles still lack.
        missing: usize,
        /// What has been measured of this look so far.
        pace: IsoPace,
    },
    /// The blocks without files of the regions read so far, when there are more of them.
    Missing(Vec<String>),
    /// A picture of the swing `id`, drawn into the same texture as the ones before it of its size.
    Swing {
        id: u64,
        image: Arc<gpu::SharedImage>,
        /// It has half the pixels along each side and goes into a texture of its own.
        half: bool,
        /// The share of the way it shows.
        share: f64,
        /// No more follow.
        last: bool,
    },
    /// The swing `id` cannot be drawn; the view turns at once.
    Direct { id: u64, why: &'static str },
    /// The worker ended with an error.
    Failed(String),
}

#[derive(Default)]
struct Request {
    of: Option<IsoOf>,
    tiles: Vec<TileKey>,
    /// No samples: only the quick picture of each tile is drawn.
    quick: bool,
    /// The steps the window had taken over when it asked.
    seen: u64,
    new: bool,
    /// This maker is beside another one and takes less memory.
    spare: bool,
    /// Another maker draws; this one is not to load meanwhile.
    held: bool,
    /// The view is not on screen: nothing is to be drawn, also not once more.
    resting: bool,
    /// The swing asked for with these tiles, until the worker has taken it.
    swing: Option<SwingAsk>,
    /// Goes up when the window has shown a picture of the swing and can take the next.
    tick: u64,
    /// The share a script holds the swing at.
    hold: Option<f64>,
    /// The swing is to draw the picture at its goal and end.
    end_swing: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Request>,
    changed: Condvar,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut Request)) {
        change(&mut self.request.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// The tick, the hold and whether the swing is to end, as of now.
    fn swing(&self) -> (u64, Option<f64>, bool) {
        let mut r = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        (r.tick, r.hold, std::mem::take(&mut r.end_swing))
    }

    /// Sleeps until `ready` gives something.
    fn wait_for<R>(&self, mut ready: impl FnMut(&mut Request) -> Option<R>) -> R {
        let mut request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(answer) = ready(&mut request) {
                return answer;
            }
            request = self
                .changed
                .wait(request)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The window's end of a worker.
pub struct IsoWorker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
    /// Workers told to end, which end together with this one.
    also: Vec<IsoWorker>,
}

impl IsoWorker {
    /// Starts a worker; its messages arrive on the receiver and `ctx` is woken for each.
    pub fn start(
        world: Arc<World>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
        tops: Arc<IsoTops>,
    ) -> (IsoWorker, Receiver<Message>) {
        let shared = Arc::new(Shared::default());
        let (send, receive) = channel();
        let held = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            // Without packs the window says so itself.
            if let Ok(packs) = packs.wait()
                && let Err(e) = work(&held, &world, packs, &gpu, &tops, &send, &ctx)
            {
                let _ = send.send(Message::Failed(e));
            }
            drop(send);
            ctx.request_repaint();
        });
        let also = Vec::new();
        (
            IsoWorker {
                shared,
                thread,
                also,
            },
            receive,
        )
    }

    /// Asks for these tiles, most urgent first; only the newest request counts. With no tiles
    /// the worker only draws once more what it finished from regions that lacked sides.
    pub fn want(&self, of: IsoOf, tiles: Vec<TileKey>, quick: bool, seen: u64) {
        self.shared.change(|r| {
            r.swing = None;
            r.of = Some(of);
            r.tiles = tiles;
            r.quick = quick;
            r.seen = seen;
            r.new = true;
            r.held = false;
            r.resting = false;
        });
    }

    /// [`IsoWorker::want`] with the view swinging to the side of `of` first.
    pub fn swing(&self, of: IsoOf, tiles: Vec<TileKey>, seen: u64, ask: SwingAsk) {
        self.shared.change(|r| {
            r.of = Some(of);
            r.tiles = tiles;
            r.quick = false;
            r.seen = seen;
            r.new = true;
            r.held = false;
            r.resting = false;
            r.swing = Some(ask);
            r.hold = ask.hold;
            r.end_swing = false;
        });
    }

    /// Lets the swing draw its next picture.
    pub fn next_picture(&self) {
        self.shared.change(|r| r.tick += 1);
    }

    /// Holds the swing at a share of its way, or lets it go to its end.
    pub fn hold_swing(&self, hold: Option<f64>) {
        self.shared.change(|r| r.hold = hold);
    }

    /// Ends the swing at its goal at once.
    pub fn end_swing(&self) {
        self.shared.change(|r| {
            r.swing = None;
            r.end_swing = true;
        });
    }

    /// Stops all drawing until the next [`IsoWorker::want`], as the view is left.
    pub fn rest(&self, of: IsoOf, seen: u64) {
        self.shared.change(|r| {
            r.of = Some(of);
            r.tiles.clear();
            r.quick = false;
            r.seen = seen;
            r.new = true;
            r.resting = true;
            r.swing = None;
        });
    }

    /// Stops drawing and loading until the next [`IsoWorker::want`].
    pub fn hold(&self, of: IsoOf, seen: u64) {
        // In one change, so that the worker never sees the request without the hold.
        self.shared.change(|r| {
            r.of = Some(of);
            r.tiles.clear();
            r.quick = false;
            r.seen = seen;
            r.new = true;
            r.held = true;
            r.swing = None;
        });
    }

    /// Takes less graphics memory from the next request on, as another maker runs beside it.
    pub fn make_spare(&self) {
        self.shared.change(|r| r.spare = true);
    }

    /// Ends `other` along with this worker.
    pub fn carry(&mut self, other: IsoWorker) {
        other.stop();
        self.also.push(other);
    }

    /// Tells the worker to end, without waiting for it.
    pub fn stop(&self) {
        self.shared.change(|r| r.stop = true);
        self.also.iter().for_each(IsoWorker::stop);
    }

    /// True once the thread has ended.
    pub fn ended(&self) -> bool {
        self.thread.is_finished() && self.also.iter().all(IsoWorker::ended)
    }

    /// Waits for the thread.
    pub fn join(self) {
        let _ = self.thread.join();
        self.also.into_iter().for_each(IsoWorker::join);
    }
}

/// What the tile maker is started with; a change of another kind it takes while running.
fn start_of(of: IsoOf) -> (Dimension, Option<i32>) {
    (of.dim(), of.cut)
}

/// One tile maker after the other, until told to stop.
fn work(
    shared: &Shared,
    world: &World,
    packs: &MapPacks,
    gpu: &gpu::Gpu,
    tops: &Arc<IsoTops>,
    send: &Sender<Message>,
    ctx: &egui::Context,
) -> Result<(), String> {
    // The window keeps two threads' worth for itself.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = cores.saturating_sub(2).max(1);
    let cache_dir = world.cache.as_ref().map(|c| c.join(REGION_FILES));
    // Over all tile makers: the window counts every step it gets.
    let mut sent = 0;
    loop {
        let next = shared.wait_for(|r| match r.of {
            _ if r.stop => Some(None),
            Some(of) if !r.tiles.is_empty() => Some(Some(of)),
            _ => None,
        });
        let Some(of) = next else {
            return Ok(());
        };
        let settings = settings_of(of, cache_dir.clone(), ISO_BUDGET, threads);
        project::with_iso_tiles_unless(
            &world.open,
            &packs.packs,
            &packs.tints,
            gpu,
            &settings,
            &|| shared.wait_for(|r| Some(r.stop)),
            |tiles| {
                tiles.keep_tops(Arc::clone(tops));
                serve(shared, of, tiles, &mut sent, send, ctx)
            },
        )
        .and_then(Option::transpose)
        .map_err(|e| e.to_string())?;
        if let (Some(_), Some(cache)) = (of.cut, &cache_dir) {
            let _ = project::prune_cut_caches(cache, CUT_CACHES);
        }
    }
}

/// Makes tiles until the maker has to be started anew or the worker ends.
fn serve(
    shared: &Shared,
    mut of: IsoOf,
    tiles: &mut IsoTiles,
    sent: &mut u64,
    send: &Sender<Message>,
    ctx: &egui::Context,
) -> Result<(), project::Error> {
    let start = start_of(of);
    let mut wanted: Vec<TileKey> = Vec::new();
    let mut quick = false;
    // Nothing is drawn once more: the maker is held, the view is left or has moved on.
    let mut idle = false;
    // The finished tiles sent, each with the number of its step.
    let mut finished: Vec<(u64, TileKey)> = Vec::new();
    // The picture last sent of each unfinished tile, so that it stays the same one.
    let mut held: HashMap<TileKey, Arc<gpu::SharedImage>> = HashMap::new();
    // How many blocks without files the window has been told of.
    let mut told = 0;
    // The swing being drawn, and the tick it last drew after.
    let mut swing: Option<Running> = None;
    let mut ticked = 0;
    loop {
        let mut asked = None;
        let mut ending = false;
        let mut tiles_budget = None;
        let mut held_back = false;
        let redraws = tiles.redraws();
        // `None` to leave this maker: stop, or one of another kind is asked for.
        let next = shared.wait_for(|r| {
            let other = r.of.is_some_and(|o| start_of(o) != start);
            // The swing draws its last picture before anything else is done.
            if !r.stop && r.end_swing && swing.is_some() {
                return Some(Some(of));
            }
            if r.stop || (r.new && other && !r.tiles.is_empty()) {
                return Some(None);
            }
            if std::mem::take(&mut r.new) {
                asked = r.swing.take();
                // A request without one means the window has moved on.
                ending = asked.is_none();
                let now = r.of.filter(|_| !other).unwrap_or(of);
                if now != of {
                    finished.clear();
                    held.clear();
                } else {
                    // The window may have asked before it had these.
                    finished.retain(|f| f.0 > r.seen);
                }
                quick = r.quick;
                held_back = r.held;
                idle = r.held || r.resting || other;
                if r.spare {
                    tiles_budget = Some(SPARE_BUDGET);
                }
                wanted.clone_from(&r.tiles);
                wanted.retain(|k| finished.iter().all(|f| f.1 != *k));
                if other {
                    wanted.clear();
                }
                return Some(Some(now));
            }
            if let Some(running) = &swing {
                // Only the swing is drawn, one picture each time the window is ready.
                return (r.tick != ticked || r.hold != running.hold).then_some(Some(of));
            }
            (!wanted.is_empty() || (redraws && !quick && !idle)).then_some(Some(of))
        });
        let Some(now) = next else {
            return Ok(());
        };
        if let Some(bytes) = tiles_budget {
            tiles.set_budget(bytes);
        }
        tiles.set_ceiling(now.ceiling);
        if now.yaw != of.yaw {
            tiles.set_side(f64::from(now.yaw));
        }
        if now.ticks() != of.ticks() || now.vibrant != of.vibrant {
            tiles.set_light(project::light_in(now.scene().path_settings(), now.dim()));
        }
        if now.samples != of.samples {
            tiles.set_samples(now.samples);
        }
        if now.turn != of.turn {
            tiles.set_sun_turn(now.turn);
        }
        if now.flat != of.flat {
            tiles.set_flat(now.flat);
        }
        if now.fancy != of.fancy {
            tiles.set_fancy(now.fancy);
        }
        of = now;
        if held_back {
            tiles.pause();
        }
        if let Some(ask) = asked {
            let view = |yaw: f64, origin: [i64; 2]| IsoView {
                yaw,
                origin: origin.map(|o| o as f64),
                size: ask.size,
                pixels_per_block: ask.pixels_per_block,
            };
            let to = f64::from(of.yaw);
            // A swing that goes on starts from its own picture. Land of the new side that is
            // not on the card yet is sky in the pictures, as at the angles in between.
            if swing.is_some() || tiles.view_complete(&view(ask.from_yaw, ask.from_origin)) {
                tiles.prepare(&wanted);
                swing = Some(Running::new(&ask, to, swing.take()));
            } else {
                swing = None;
                let why = "land in view is not loaded with all sides";
                if send.send(Message::Direct { id: ask.id, why }).is_err() {
                    return Ok(());
                }
                ctx.request_repaint();
            }
        }
        if let Some(running) = &mut swing {
            let (tick, hold, end) = shared.swing();
            ticked = tick;
            // A hold that is let go ends the swing.
            let let_go = running.hold.is_some() && hold.is_none();
            running.hold = hold;
            script::gpu_round();
            let Frame {
                image,
                half,
                share,
                last,
            } = running.frame(tiles, ending || end || let_go)?;
            let id = running.id;
            let picture = Message::Swing {
                id,
                image,
                half,
                share,
                last,
            };
            if send.send(picture).is_err() {
                return Ok(());
            }
            ctx.request_repaint();
            if last {
                swing = None;
            } else {
                // While the window shows the picture, so that the tiles of the new side are not
                // loaded later than after a direct change.
                tiles.take_in(&wanted, TAKE_IN)?;
            }
            continue;
        }
        let redraw = tiles.redraws() && !quick && !idle;
        if wanted.is_empty() && !redraw {
            continue;
        }
        script::gpu_round();
        let long = if of.ceiling.is_some() {
            CEILING_STEP
        } else {
            STEP
        };
        let step = tiles.step(&wanted, long)?;
        if tiles.missing_blocks().len() > told {
            told = tiles.missing_blocks().len();
            let found = tiles.missing_blocks().iter().cloned().collect();
            if send.send(Message::Missing(found)).is_err() {
                return Ok(());
            }
        }
        let number = *sent + 1;
        let mut states = Vec::new();
        let mut waiting = false;
        let mut left = Vec::new();
        for &key in &wanted {
            let mut same = |image: gpu::SharedImage| match held.get(&key) {
                Some(old) if old.view() == image.view() => Arc::clone(old),
                _ => {
                    let new = Arc::new(image);
                    held.insert(key, Arc::clone(&new));
                    new
                }
            };
            match tiles.take(key) {
                IsoTile::Waiting => {
                    waiting = true;
                    left.push(key);
                }
                IsoTile::Draft(image) => {
                    // It still lacks its picture.
                    waiting = true;
                    states.push((key, Drawn::Draft(same(image))));
                    left.push(key);
                }
                IsoTile::Quick(image) | IsoTile::Sampled(image, _) => {
                    states.push((key, Drawn::Partly(same(image))));
                    left.push(key);
                }
                IsoTile::Finished(image) => {
                    states.push((key, Drawn::Finished(image.map(&mut same))));
                    held.remove(&key);
                    finished.push((number, key));
                }
                IsoTile::TooLarge => {
                    states.push((key, Drawn::TooLarge));
                    finished.push((number, key));
                }
            }
        }
        wanted = left;
        // Tiles the window has: their new pictures take the place of the old ones.
        for &key in &step.redone {
            if let IsoTile::Finished(image) = tiles.take(key) {
                states.push((key, Drawn::Finished(image.map(Arc::new))));
                finished.push((number, key));
            }
        }
        // Each wanted tile has a picture and no more is to be drawn for now.
        if quick && !waiting {
            wanted.clear();
        }
        // Quietly while nothing comes of drawing once more.
        if states.is_empty() && wanted.is_empty() {
            continue;
        }
        *sent = number;
        let message = Message::Step {
            of,
            tiles: states,
            missing: step.missing,
            pace: tiles.pace(),
        };
        if send.send(message).is_err() {
            return Ok(());
        }
        ctx.request_repaint();
    }
}
