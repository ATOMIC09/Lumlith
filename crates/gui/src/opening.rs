//! Opening a world: the states of the window and the work done off its thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use eframe::egui;
use project::{Error, OpenWorld, Places};
use world::SyntheticWorld;

use crate::file_list::without_path;
use crate::map_worker::SharedPacks;
use crate::world_packs::{self, NO_JAVA};

/// What to do about a world the game has open.
pub const OPEN_IN_GAME: &str = "This world is open in Minecraft. Close it there, then click again.";
/// What to do about a world that changed during the copy.
pub const CHANGED: &str =
    "The world changed while it was copied. Close Minecraft, then click again.";
/// Said of a world with missing or damaged files.
pub const DAMAGED: &str = "This world cannot be opened. Some of its files are missing or damaged.";
/// What to do about a copy another program holds.
pub const IN_USE: &str =
    "The copy of this world is in use by another program. Close it, then click again.";
/// What something without a world is called.
pub const NOT_A_WORLD: &str = "This is not a world";
/// What to do about several dropped things.
pub const ONE_AT_A_TIME: &str = "Drop one world or file at a time";
/// Said when the worker ends without an answer.
const NO_ANSWER: &str = "The world could not be opened.";

/// An opened world and where its map cache is.
pub struct World {
    /// The world.
    pub open: Arc<OpenWorld>,
    /// How a scene file names it, so that it is found from any folder.
    pub named: String,
    /// The same for every way of opening this world.
    pub key: PathBuf,
    /// The folder of its map cache; `None` for no cache.
    pub cache: Option<PathBuf>,
    /// Its own game files, for a Java world.
    pub own: Option<SharedPacks>,
}

impl World {
    /// The game files that draw it: its own, else those of `window`.
    pub fn packs(&self, window: &SharedPacks) -> SharedPacks {
        Arc::clone(self.own.as_ref().unwrap_or(window))
    }
}

/// The worlds held open anywhere in the program, by their keys.
pub type Held = HashMap<PathBuf, Weak<OpenWorld>>;

/// The one place that opens worlds, one at a time. Whoever asks for a held world gets the same
/// one, until its folder has changed: then it is read again, into another copy.
pub struct Opener {
    places: Places,
    held: Mutex<Held>,
}

impl Opener {
    /// Opens from these folders.
    pub fn new(places: impl Into<Places>) -> Opener {
        Opener {
            places: places.into(),
            held: Mutex::default(),
        }
    }

    /// Whether `spec` stands for a world that is there.
    pub fn has(&self, spec: &str) -> bool {
        SyntheticWorld::from_spec(spec).is_some()
            || self.places.world_dir(spec).is_some()
            || project::file_of(spec).is_some()
    }

    /// The folders it opens from.
    pub fn places(&self) -> &Places {
        &self.places
    }

    /// Waits for the turn to open.
    pub fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The world named by `spec`: the held one if its folder is as it was, or else a new one if
    /// the game does not have it.
    pub fn open(&self, held: &mut Held, spec: &str) -> Result<Arc<OpenWorld>, Error> {
        let dir = self.places.world_dir(spec);
        let key = world_key(dir.as_deref(), spec);
        held.retain(|_, world| world.strong_count() > 0);
        if let Some(world) = held.get(&key).and_then(Weak::upgrade)
            && !world.changed_on_disk()
        {
            return Ok(world);
        }
        if dir.as_deref().is_some_and(project::open_in_game) {
            return Err(Error::InUse("the world is open in Minecraft".to_string()));
        }
        let world = Arc::new(self.places.open_world(spec)?);
        held.insert(key, Arc::downgrade(&world));
        Ok(world)
    }
}

/// The tile of the wall a world is opened from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    /// The tile of the world at this path.
    World(PathBuf),
    /// The drop tile: dropped folders and the command line.
    Drop,
}

/// What a worker answers: the world's name and the world, or what to tell.
pub type Answer<W> = Result<(String, W), String>;

/// What the window shows. `W` is the opened world.
pub enum Screen<W> {
    /// The wall.
    Wall,
    /// The wall while a world opens.
    Opening {
        /// The chosen tile.
        tile: Tile,
        /// Where the answer arrives.
        answer: Receiver<Answer<W>>,
        /// Dropped with this state, which tells the worker it is cancelled.
        _alive: Arc<()>,
    },
    /// The wall with an error on a tile.
    Failed {
        /// The tile it belongs to.
        tile: Tile,
        /// What to tell.
        message: String,
    },
    /// An opened world.
    Opened {
        /// The world's name.
        name: String,
        /// The world, held for as long as it is on screen.
        world: W,
    },
}

/// The worker's end of an opening.
pub struct Job<W> {
    answer: Sender<Answer<W>>,
    alive: Weak<()>,
}

impl<W> Job<W> {
    /// True once nobody waits for the answer.
    pub fn cancelled(&self) -> bool {
        self.alive.strong_count() == 0
    }

    /// Hands the answer over; a cancelled one is thrown away.
    pub fn done(self, answer: Answer<W>) {
        let _ = self.answer.send(answer);
    }
}

impl<W> Screen<W> {
    /// Starts opening from a tile of the wall; `None` while another world is opening or open.
    pub fn begin(&mut self, tile: Tile) -> Option<Job<W>> {
        if !matches!(self, Screen::Wall | Screen::Failed { .. }) {
            return None;
        }
        let (send, answer) = channel();
        let alive = Arc::new(());
        let job = Job {
            answer: send,
            alive: Arc::downgrade(&alive),
        };
        *self = Screen::Opening {
            tile,
            answer,
            _alive: alive,
        };
        Some(job)
    }

    /// Takes over an answer that has arrived.
    pub fn poll(&mut self) {
        let Screen::Opening { tile, answer, .. } = self else {
            return;
        };
        let arrived = match answer.try_recv() {
            Ok(arrived) => arrived,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(NO_ANSWER.to_string()),
        };
        *self = match arrived {
            Ok((name, world)) => Screen::Opened { name, world },
            Err(message) => Screen::Failed {
                tile: tile.clone(),
                message,
            },
        };
    }

    /// Escape and the back arrow: cancels, takes the error away or closes the world.
    pub fn back(&mut self) {
        *self = Screen::Wall;
    }

    /// Takes an error away; anything else stays.
    pub fn dismiss(&mut self) {
        if matches!(self, Screen::Failed { .. }) {
            *self = Screen::Wall;
        }
    }

    /// True while a world is opening.
    pub fn is_opening(&self) -> bool {
        matches!(self, Screen::Opening { .. })
    }
}

/// Opens the world named by `spec` on a worker. The opener lets one copy run at a time,
/// also after a cancel, as two copies of one world would get in each other's way.
pub fn start(opener: Arc<Opener>, spec: String, job: Job<Arc<World>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut held = opener.lock();
        if !job.cancelled() {
            job.done(open(&opener, &mut held, &spec));
            ctx.request_repaint();
        }
    });
}

/// Opens the world named by `spec` anew on a worker, while the one on screen stays.
pub fn again(
    opener: Arc<Opener>,
    spec: String,
    ctx: egui::Context,
) -> Receiver<Answer<Arc<World>>> {
    let (send, answer) = channel();
    std::thread::spawn(move || {
        let read = open(&opener, &mut opener.lock(), &spec);
        // Nobody listens once the world is left.
        let _ = send.send(read);
        ctx.request_repaint();
    });
    answer
}

/// Checks that the game does not have the world, then opens it.
pub fn open(opener: &Opener, held: &mut Held, spec: &str) -> Answer<Arc<World>> {
    let places = &opener.places;
    let dir = places.world_dir(spec);
    // Also for a held copy: the game may have changed the world since.
    if dir.as_deref().is_some_and(project::open_in_game) {
        return Err(OPEN_IN_GAME.to_string());
    }
    // The path of a file of worlds would fill the tile.
    let told = |e: &Error| match project::file_of(spec) {
        Some(file) => without_path(&message(e), &file),
        None => message(e),
    };
    let world = opener.open(held, spec).map_err(|e| told(&e))?;
    let key = world_key(dir.as_deref(), spec);
    let name = world.name().unwrap_or_else(|| project::folder_name(spec));
    let own = world_packs::own(places, &world).map_err(|e| told(&e))?;
    let cache = places.map_cache(spec);
    let world = World {
        open: world,
        named: scene_name(spec, project::is_world),
        key,
        cache,
        own,
    };
    Ok((name, Arc::new(world)))
}

/// What a scene file calls the world opened by `spec`: a path to a world is made absolute, a
/// name in a worlds folder and a made-up world stay as they are.
fn scene_name(spec: &str, is_world: impl Fn(&Path) -> bool) -> String {
    let path = Path::new(spec);
    if SyntheticWorld::from_spec(spec).is_none()
        && (is_world(path) || project::file_of(spec).is_some())
        && let Ok(full) = std::path::absolute(path)
    {
        return full.to_string_lossy().into_owned();
    }
    spec.to_string()
}

/// What tells a world from others: its folder however it was named, else `spec`.
fn world_key(dir: Option<&Path>, spec: &str) -> PathBuf {
    dir.and_then(|d| d.canonicalize().ok())
        .unwrap_or_else(|| PathBuf::from(spec))
}

/// What tells the world `spec` stands for from others.
pub fn key_of(places: &Places, spec: &str) -> PathBuf {
    world_key(places.world_dir(spec).as_deref(), spec)
}

/// The text of a failure, saying what to do where we know it.
fn message(error: &Error) -> String {
    match error {
        Error::NotAWorld(_) => NOT_A_WORLD.to_string(),
        // The text is whole as it is.
        Error::TooOld(_) => error.to_string(),
        Error::Changed(_) => CHANGED.to_string(),
        Error::Damaged(_) => DAMAGED.to_string(),
        Error::InUse(_) => IN_USE.to_string(),
        Error::NoJavaGame => NO_JAVA.to_string(),
        other => format!("This world cannot be opened. {other}"),
    }
}

#[cfg(test)]
mod tests {
    use project::Folders;

    use super::*;

    fn tile() -> Tile {
        Tile::World(PathBuf::from("w"))
    }

    #[test]
    fn opening_ends_in_the_world() {
        let mut screen = Screen::<u8>::Wall;
        let job = screen.begin(tile()).unwrap();
        assert!(screen.is_opening() && !job.cancelled());
        screen.poll();
        assert!(screen.is_opening());
        job.done(Ok(("Name".to_string(), 1)));
        screen.poll();
        assert!(matches!(&screen, Screen::Opened { name, .. } if name == "Name"));
        assert!(screen.begin(tile()).is_none());
        screen.back();
        assert!(matches!(screen, Screen::Wall));
    }

    #[test]
    fn one_world_at_a_time() {
        let mut screen = Screen::<u8>::Wall;
        let _job = screen.begin(tile()).unwrap();
        assert!(screen.begin(Tile::Drop).is_none());
        screen.dismiss();
        assert!(screen.is_opening());
    }

    #[test]
    fn a_cancelled_answer_is_thrown_away() {
        let mut screen = Screen::<u8>::Wall;
        let job = screen.begin(tile()).unwrap();
        screen.back();
        assert!(matches!(screen, Screen::Wall) && job.cancelled());
        let next = screen.begin(Tile::Drop).unwrap();
        // The late answer of the first opening does not reach the second.
        job.done(Ok(("Late".to_string(), 1)));
        screen.poll();
        assert!(screen.is_opening() && !next.cancelled());
    }

    #[test]
    fn a_failure_stays_on_its_tile_until_dismissed() {
        let mut screen = Screen::<u8>::Wall;
        screen
            .begin(tile())
            .unwrap()
            .done(Err("broken".to_string()));
        screen.poll();
        assert!(matches!(&screen, Screen::Failed { tile: t, message }
            if *t == tile() && message == "broken"));
        assert!(screen.begin(tile()).is_some());
        screen.back();
        screen.begin(tile()).unwrap().done(Err("again".to_string()));
        screen.poll();
        screen.dismiss();
        assert!(matches!(screen, Screen::Wall));
    }

    #[test]
    fn a_worker_that_ends_silently_is_a_failure() {
        let mut screen = Screen::<u8>::Wall;
        drop(screen.begin(tile()).unwrap());
        screen.poll();
        assert!(matches!(screen, Screen::Failed { .. }));
    }

    #[test]
    fn one_folder_is_one_world_however_named() {
        let dir = std::env::temp_dir().join(format!("lumlith-gui-key-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("w")).unwrap();
        let key = |path: PathBuf| world_key(Some(&path), "spec");
        assert_eq!(key(dir.join("w")), key(dir.join("w").join("..").join("w")));
        assert_ne!(key(dir.join("w")), key(dir.clone()));
        assert_eq!(world_key(None, "synthetic:x"), PathBuf::from("synthetic:x"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scene_names_a_path_in_full() {
        let full = std::path::absolute("some/world").unwrap();
        assert!(full.is_absolute());
        assert_eq!(
            scene_name("some/world", |_| true),
            full.to_string_lossy().as_ref()
        );
        // Not a world from here: a name in a worlds folder.
        assert_eq!(scene_name("My World", |_| false), "My World");
        assert_eq!(scene_name("synthetic:demo", |_| true), "synthetic:demo");
    }

    #[test]
    fn a_held_world_is_handed_out_again() {
        let opener = Opener::new(Folders::default());
        let open = || opener.open(&mut opener.lock(), "synthetic:demo").unwrap();
        let first = open();
        assert!(Arc::ptr_eq(&first, &open()));
        let gone = Arc::downgrade(&first);
        drop(first);
        assert!(gone.upgrade().is_none());
        open();
    }

    #[test]
    fn a_changed_world_is_read_anew_and_the_old_one_stays() {
        let Some(data) = std::env::var_os("LUMLITH_DATA") else {
            eprintln!("LUMLITH_DATA is not set; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("lumlith-gui-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let world = dir.join("worlds").join("w");
        std::fs::create_dir_all(world.join("db")).unwrap();
        let from = Path::new(&data).join("4-chunks");
        std::fs::copy(from.join("level.dat"), world.join("level.dat")).unwrap();
        for file in std::fs::read_dir(from.join("db")).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), world.join("db").join(file.file_name())).unwrap();
        }
        let opener = Opener::new(Folders {
            worlds_dir: Some(dir.join("worlds")),
            snapshot_dir: Some(dir.join("snaps")),
            ..Folders::default()
        });
        let open = || opener.open(&mut opener.lock(), "w").unwrap();
        let first = open();
        assert!(!first.changed_on_disk());
        assert!(Arc::ptr_eq(&first, &open()));
        // The game saved: the same bytes, a later time.
        let level = std::fs::File::options()
            .write(true)
            .open(world.join("level.dat"))
            .unwrap();
        let later =
            level.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(60);
        level.set_modified(later).unwrap();
        drop(level);
        assert!(first.changed_on_disk());
        let second = open();
        assert!(!Arc::ptr_eq(&first, &second) && !second.changed_on_disk());
        // The old copy is still there for who holds it.
        assert!(dir.join("snaps").join("w").is_dir());
        assert!(dir.join("snaps").join("w.copy2").is_dir());
        let chunks = |w: &OpenWorld| w.source().chunks(world::Dimension::Overworld).unwrap();
        assert_eq!(chunks(&first), chunks(&second));
        let chunk = chunks(&first)[0];
        let read = first
            .source()
            .read_chunk(world::Dimension::Overworld, chunk);
        assert!(read.unwrap().is_some(), "the old copy still reads");
        drop((first, second));
        project::finish_removals();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(message(&Error::Changed("x".into())), CHANGED);
        assert_eq!(message(&Error::Damaged("x".into())), DAMAGED);
        assert_eq!(message(&Error::InUse("x".into())), IN_USE);
        assert_eq!(message(&Error::NotAWorld("x".into())), NOT_A_WORLD);
        assert_eq!(message(&Error::NoJavaGame), NO_JAVA);
        let old = Error::TooOld(None);
        assert_eq!(message(&old), old.to_string());
        assert_eq!(
            message(&Error::Other("boom".into())),
            "This world cannot be opened. boom"
        );
    }
}
