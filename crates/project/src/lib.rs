//! Work shared by the program's front ends: finding and opening worlds and the game's packs.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bedrock::BedrockWorld;
use bedrock::discover::{default_worlds_dirs, is_inside};
use bedrock::packs::{PackStack, default_packs_dir};
use bedrock::snapshot::{default_snapshot_dir, snapshot_held};
pub use fancy::{BRIGHTNESS_STOPS, FancyExtra, brightness_stops, fancy_numbers, game_brightness};
use java::JavaWorld;
pub use java::discover::SavedBy;
pub use java::versions::Version as JavaVersion;
use world::{Dimension, SyntheticWorld, WorldError};

mod column_tints;
mod edition;
mod facts;
mod facts_count;
mod facts_report;
mod fancy;
mod find;
mod game_folder;
mod iso_far;
mod iso_levels;
mod iso_loader;
mod iso_pick;
mod iso_plane;
mod iso_regions;
mod iso_save;
mod iso_scene;
mod iso_tiles;
mod job;
mod loaded;
mod map_cache;
mod map_job;
mod map_models;
mod map_png;
mod map_tiles;
mod nether_fog;
mod open_world;
mod own_data;
mod picture;
mod places;
mod preview;
mod queue;
mod queue_files;
mod render;
mod saved_places;
mod scene_file;
mod scene_path;
mod settings;
mod sharp;
mod smoke;
mod world_file;
mod worlds;

pub use column_tints::column_tints;
pub use edition::{Cells, Edition, Packs, Tints, WorldBiomes};
pub use facts::{Facts, Textures};
pub use facts_count::Counts;
pub use find::name_rank;
pub use find::{
    BiomeHeld, BlockGroup, BlockHeld, Group, HIT_LIMIT, Hits, Holdings, MOST_SPOTS, SignHeld,
    Sought, Spots, TypedPlace, parse_place,
};
pub use iso_pick::{IsoBlocks, IsoHit, IsoTops};
pub use iso_plane::{ISO_PITCH, IsoPlane};
pub use iso_regions::{IsoLibrary, IsoPrepared};
pub use iso_save::{
    ISO_SAVE_BUDGET, IsoGround, IsoJob, IsoPlanned, IsoSaved, iso_picture_pixels, iso_planned,
    iso_regions_kept, iso_seconds,
};
pub use iso_tiles::{
    ISO_BUDGET, ISO_SAMPLES, IsoPace, IsoSettings, IsoStats, IsoStep, IsoTile, IsoTiles, IsoView,
    iso_sky, iso_tile_seed, turn_sun, with_iso_tiles, with_iso_tiles_unless,
};
pub use job::{JobState, Stage};
pub use loaded::LoadedScene;
pub use map_cache::{clear_map_caches, map_caches_size, prune_cut_caches};
pub use map_job::{
    MAX_PIXELS, MapDrawing, MapGpuStats, MapJob, MapShade, scan_start, write_map_png,
    write_map_png_watched,
};
pub use map_models::WorldModels;
pub use map_tiles::{
    Column, MapTiles, NO_TOP, Step, TILE_CACHE, Tile, TileSettings, TileStats, with_map_tiles,
};
use open_world::{Kind, Marks, find_world};
pub use open_world::{OpenWorld, is_world, open_in_game};
pub use own_data::{
    UPDATE_INSTALLER, UPDATE_PROGRAM, delete_own_data, delete_update, own_data_folder,
    own_data_size, update_folder,
};
pub use picture::{Picture, load_picture};
pub use places::{Places, game_packs, has_worlds, java_folder};
pub use preview::Preview;
pub use queue::{
    Handover, QueueHost, RenderId, RenderOrder, RenderQueue, RenderRow, RenderState, Watching,
};
pub use render::{
    Device, GpuStats, Mode, Outputs, Pace, PngDepth, RenderFile, RenderJob, RenderResult,
};
pub use saved_places::{PLACES_FILE, PlaceStore, SavedPlace, places_file};
pub use scene_file::{
    Axis, Lens, SceneBox, SceneCamera, SceneFile, SceneImage, SceneMode, SceneRender, SceneView,
    Sun, light_in, place_of,
};
pub use scene_path::{file_stem, numbered_name, render_stem, scenes_dir};
pub use settings::{
    IsoLook, IsoSwitches, MapSwitches, RenderSwitches, SavedFolders, Settings, WindowChoices,
    WorldsTab, settings_path,
};
/// The height of the clouds; a camera above it sees none.
pub use trace::CLOUD_BASE;
pub use world_file::{FileWorlds, file_of};
pub use worlds::WorldEntry;

/// The longest the end of the program waits for [`delete_held_before_exit`] to delete the
/// unpacked worlds.
const EXIT_LIMIT: Duration = Duration::from_secs(1);

/// Deletes the copies and unpacked worlds still held, although they are in use. **Only for the
/// moment before the process ends.** What is not done in time is left for the next run.
pub fn delete_held_before_exit() {
    let start = Instant::now();
    world_file::delete_held();
    bedrock::snapshot::delete_held_before_exit();
    world_file::wait_held(EXIT_LIMIT.saturating_sub(start.elapsed()));
}

/// Waits until the deletions of copies and unpacked worlds under way have ended. For a program
/// without a window, before it ends.
pub fn finish_removals() {
    bedrock::snapshot::finish_removals();
    world_file::finish();
}

/// Why finding or opening something failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No worlds folder was given and the game has none on this machine.
    NoWorldsFolder,
    /// No packs folder was given and the game has none on this machine.
    NoPacksFolder,
    /// No installed Java Edition that can be read was found.
    NoJavaGame,
    /// No snapshot folder was given and there is no default one.
    NoSnapshotFolder,
    /// The text names no world folder.
    NotAWorld(String),
    /// A Java world older than 1.13, with the version that saved it if that is known.
    TooOld(Option<String>),
    /// A map image would have more pixels than a map job draws.
    ImageTooLarge {
        /// The pixels of the image asked for.
        pixels: u64,
        /// The most pixels drawn.
        limit: u64,
    },
    /// The world changed while it was copied, as its text.
    Changed(String),
    /// Files of the world are missing or damaged, as its text.
    Damaged(String),
    /// Another program holds the old copy of the world, as its text.
    InUse(String),
    /// Any other failure, as its text.
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoWorldsFolder => f.write_str("no game worlds folder found"),
            Error::NoPacksFolder => f.write_str("no game resource packs folder found"),
            Error::NoJavaGame => f.write_str("no installed Java Edition of 1.14 or newer found"),
            Error::NoSnapshotFolder => f.write_str("no snapshot folder available"),
            Error::NotAWorld(spec) => {
                write!(
                    f,
                    "'{spec}' is not a world folder (no level.dat with db/ or region/)"
                )
            }
            Error::TooOld(version) => {
                let by = match version {
                    Some(name) => format!("by {name}"),
                    None => "by a version before 1.13".to_string(),
                };
                write!(
                    f,
                    "This world was last saved {by}. Lumlith reads worlds from 1.13 on. \
                     Open a copy of it in a newer Minecraft first."
                )
            }
            Error::ImageTooLarge { pixels, limit } => write!(
                f,
                "the image would have {pixels} pixels; the limit is {limit}"
            ),
            Error::Changed(text)
            | Error::Damaged(text)
            | Error::InUse(text)
            | Error::Other(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

/// Wraps the text of a failure from another crate.
fn other(e: impl fmt::Display) -> Error {
    Error::Other(e.to_string())
}

/// Tells apart why a world could not be opened.
fn world_error(e: WorldError) -> Error {
    use std::io::ErrorKind::{NotFound, UnexpectedEof};
    let text = e.to_string();
    match e {
        WorldError::Changed => Error::Changed(text),
        WorldError::InUse(_) => Error::InUse(text),
        WorldError::Corrupt(_) => Error::Damaged(text),
        WorldError::Io(io) if matches!(io.kind(), NotFound | UnexpectedEof) => Error::Damaged(text),
        _ => Error::Other(text),
    }
}

/// Where to look for worlds and packs; `None` means the default folder.
#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// The folder holding world folders.
    pub worlds_dir: Option<PathBuf>,
    /// Where snapshot copies of worlds are made.
    pub snapshot_dir: Option<PathBuf>,
    /// The game's resource packs folder.
    pub packs_dir: Option<PathBuf>,
    /// Where map caches are kept.
    pub cache_dir: Option<PathBuf>,
    /// The folder of the Java game (`.minecraft`) or one of its jars.
    pub java_dir: Option<PathBuf>,
}

impl Folders {
    /// The worlds folders to use: the given one, else the game's own.
    pub fn worlds_dirs(&self) -> Vec<PathBuf> {
        match &self.worlds_dir {
            Some(dir) => vec![dir.clone()],
            None => default_worlds_dirs(),
        }
    }

    /// All worlds of all worlds folders and saves folders, folder by folder.
    pub fn list_worlds(&self) -> Result<Vec<WorldEntry>, Error> {
        worlds::list(&self.worlds_dirs(), &self.saves_dirs(), None)
    }

    /// All worlds, the last changed first; those without a date go last.
    pub fn worlds_newest_first(&self) -> Result<Vec<WorldEntry>, Error> {
        let mut worlds = self.list_worlds()?;
        sort_newest_first(&mut worlds);
        Ok(worlds)
    }

    /// The folders of the Java game's saves.
    fn saves_dirs(&self) -> Vec<PathBuf> {
        saves_of(self.java_dir.iter().cloned().collect())
    }

    /// Opens the world named by `spec`: `synthetic:...`, a Bedrock world or a Java world.
    ///
    /// A Bedrock world inside a worlds folder is copied to the snapshot folder first; the copy
    /// is deleted once the opened world is dropped (see [`finish_removals`]). A Java world is
    /// read in its own folder.
    pub fn open_world(&self, spec: &str) -> Result<OpenWorld, Error> {
        self.open_in(spec, &self.worlds_dirs(), &self.saves_dirs())
    }

    /// [`Folders::open_world`] with these worlds folders and saves folders.
    fn open_in(&self, spec: &str, dirs: &[PathBuf], saves: &[PathBuf]) -> Result<OpenWorld, Error> {
        if let Some(world) = SyntheticWorld::from_spec(spec) {
            return Ok(OpenWorld {
                kind: Kind::Synthetic(world),
                origin: None,
                unpacked: None,
                in_file: None,
            });
        }
        let Some((dir, edition)) = find_world(spec, dirs, saves) else {
            return match world_file::split(spec) {
                Some((file, inner)) => self.open_in_file(spec, &file, &inner),
                None => Err(Error::NotAWorld(spec.to_string())),
            };
        };
        // Before the world is read, so that no later change is missed.
        let origin = Marks::of(&dir, edition).map(|marks| (dir.clone(), marks));
        if edition == Edition::Java {
            return Ok(OpenWorld {
                kind: open_java_folder(&dir)?,
                origin,
                unpacked: None,
                in_file: None,
            });
        }
        let copied = dirs.iter().any(|d| is_inside(&dir, d));
        let world = if copied {
            let root = self
                .snapshot_dir
                .clone()
                .or_else(default_snapshot_dir)
                .ok_or(Error::NoSnapshotFolder)?;
            let (copy, hold) = snapshot_held(&dir, &root).map_err(world_error)?;
            BedrockWorld::open_snapshot(&copy, hold)
        } else {
            BedrockWorld::open(&dir)
        };
        Ok(OpenWorld {
            kind: Kind::Bedrock(Box::new(world.map_err(world_error)?), copied),
            origin,
            unpacked: None,
            in_file: None,
        })
    }

    /// Opens a world inside an archive, from an unpacked copy.
    fn open_in_file(&self, spec: &str, file: &Path, inner: &str) -> Result<OpenWorld, Error> {
        let unpacked = self.unpack_world(spec, file, inner)?;
        let kind = match unpacked.edition {
            Edition::Java => open_java_folder(&unpacked.dir)?,
            Edition::Bedrock => {
                let world = BedrockWorld::open(&unpacked.dir).map_err(world_error)?;
                Kind::Bedrock(Box::new(world), false)
            }
        };
        Ok(OpenWorld {
            kind,
            origin: None,
            unpacked: Some((unpacked.dir, unpacked.held)),
            in_file: Some(std::path::absolute(spec).unwrap_or_else(|_| PathBuf::from(spec))),
        })
    }

    /// Opens the resource packs.
    pub fn open_packs(&self) -> Result<Packs, Error> {
        self.packs_with(None)
    }

    /// Opens the game files that draw `world`: the resource packs for a Bedrock world, an
    /// installed Java Edition for a Java world, and for the synthetic world Bedrock's, or Java's
    /// when there is no Bedrock game.
    pub fn packs_for(&self, world: &OpenWorld) -> Result<Packs, Error> {
        match world.edition() {
            Some(Edition::Bedrock) => self.open_packs(),
            Some(Edition::Java) => {
                let maps = match &world.kind {
                    Kind::Java(world) => world.maps_folder(),
                    _ => None,
                };
                self.open_java(maps)
            }
            // Only a missing Bedrock game is passed over; damaged or wrongly named packs are not.
            None => match self.open_packs() {
                Err(Error::NoPacksFolder) => self.open_java(None).map_err(|e| match e {
                    Error::NoJavaGame => Error::NoPacksFolder,
                    other => other,
                }),
                found => found,
            },
        }
    }

    /// Opens the files of the Java game.
    fn open_java(&self, maps: Option<PathBuf>) -> Result<Packs, Error> {
        let jar = edition::java_jar(self.java_dir.as_deref()).ok_or(Error::NoJavaGame)?;
        let files = edition::JavaFiles::open(&jar, maps)?;
        Ok(Packs::from_java(jar, files))
    }

    /// [`Folders::open_packs`] with the game folder the user chose, if any.
    fn packs_with(&self, chosen: Option<&Path>) -> Result<Packs, Error> {
        let dir = game_folder::packs_dir(
            self.packs_dir.as_ref(),
            || chosen.and_then(places::game_packs),
            game_folder::game_folders,
            default_packs_dir,
        )
        .ok_or(Error::NoPacksFolder)?;
        let stack = PackStack::open(&dir).map_err(other)?;
        Ok(Packs::from_bedrock(dir, stack))
    }
}

/// Opens the Java world in `dir`, unless it is too old.
fn open_java_folder(dir: &Path) -> Result<Kind, Error> {
    let world = JavaWorld::open(dir).map_err(world_error)?;
    let saved = SavedBy {
        data_version: world.data_version(),
        name: world.version_name().map(str::to_string),
    };
    if saved.too_old() {
        return Err(Error::TooOld(saved.name));
    }
    Ok(Kind::Java(Box::new(world)))
}

/// The saves folders of the game folders `games`, or of the game's own folders when there are
/// none or the one given is a jar, which has no saves.
fn saves_of(mut games: Vec<PathBuf>) -> Vec<PathBuf> {
    if games.first().is_none_or(|g| g.is_file()) {
        games = java::discover::default_folders();
    }
    games.iter().map(|g| g.join("saves")).collect()
}

/// Sorts the worlds too old to be opened after all others, each group by date, newest first
/// and none last; ties by name, then folder.
fn sort_newest_first(worlds: &mut [WorldEntry]) {
    // `None` is below every date, so the reversed order puts it last.
    worlds.sort_by(|a, b| {
        (a.too_old().cmp(&b.too_old()))
            .then_with(|| b.changed.cmp(&a.changed))
            .then_with(|| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)))
    });
}

/// The name of the world folder, for file names.
pub fn folder_name(spec: &str) -> String {
    if let Some(name) = world_file::folder_name(spec) {
        return name;
    }
    let path = Path::new(spec);
    let full = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    full.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("world")
        .to_string()
}

/// Lowercase name of a dimension.
pub fn dimension_name(dim: Dimension) -> &'static str {
    match dim {
        Dimension::Overworld => "overworld",
        Dimension::Nether => "nether",
        Dimension::End => "end",
    }
}

#[cfg(test)]
mod tests {
    use super::open_world::is_world_dir;
    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("lumlith-project-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fake_world(dir: &Path) {
        std::fs::create_dir_all(dir.join("db")).unwrap();
        std::fs::write(dir.join("level.dat"), b"x").unwrap();
    }

    #[test]
    fn world_folder_needs_level_dat_and_db() {
        let tmp = Temp::new("isworld");
        let dir = tmp.0.join("w");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_world_dir(&dir));
        std::fs::write(dir.join("level.dat"), b"x").unwrap();
        assert!(!is_world_dir(&dir));
        std::fs::create_dir_all(dir.join("db")).unwrap();
        assert!(is_world_dir(&dir));
        std::fs::remove_file(dir.join("level.dat")).unwrap();
        assert!(!is_world_dir(&dir));
    }

    #[test]
    fn bare_name_is_found_in_a_worlds_folder() {
        let tmp = Temp::new("bare");
        let name = format!("bare-{}", std::process::id());
        fake_world(&tmp.0.join(&name));
        let dirs = [tmp.0.clone()];
        let found = Some((tmp.0.join(&name), Edition::Bedrock));
        assert_eq!(find_world(&name, &dirs, &[]), found);
    }

    #[test]
    fn relative_spec_stays_in_the_worlds_folder() {
        let tmp = Temp::new("escape");
        let name = format!("outside-{}", std::process::id());
        fake_world(&tmp.0.join(&name));
        let worlds = tmp.0.join("worlds");
        std::fs::create_dir_all(&worlds).unwrap();
        let spec = format!("../{name}");
        assert_eq!(find_world(&spec, std::slice::from_ref(&worlds), &[]), None);
        let folders = Folders {
            worlds_dir: Some(worlds),
            ..Folders::default()
        };
        assert_eq!(
            folders.open_world(&spec).err(),
            Some(Error::NotAWorld(spec))
        );
    }

    #[test]
    fn a_java_world_is_found_by_path_and_in_the_saves() {
        let tmp = Temp::new("java-found");
        let game = tmp.0.join("game");
        let name = format!("java-{}", std::process::id());
        let dir = game.join("saves").join(&name);
        std::fs::create_dir_all(dir.join("region")).unwrap();
        std::fs::write(dir.join("level.dat"), b"x").unwrap();
        let saves = [game.join("saves")];
        let found = Some((dir.clone(), Edition::Java));
        assert_eq!(find_world(dir.to_str().unwrap(), &[], &[]), found);
        assert_eq!(find_world(&name, &[], &saves), found);
        assert_eq!(find_world(&name, &[], &[]), None);
        let folders = Folders {
            worlds_dir: Some(tmp.0.join("none")),
            java_dir: Some(game),
            ..Folders::default()
        };
        let error = folders.open_world(&name).unwrap_err();
        assert!(!matches!(error, Error::NotAWorld(_)), "{error:?}");
    }

    /// `data` as a gzip file of one stored block.
    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        let length = data.len() as u16;
        let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF, 1];
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(data);
        out.extend((!crc).to_le_bytes());
        out.extend(u32::from(length).to_le_bytes());
        out
    }

    /// An NBT tag of `kind` with its name; the value follows.
    fn tag(kind: u8, name: &str) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out
    }

    /// A Java world with an empty region folder and these versions in its `level.dat`.
    fn java_world(dir: &Path, data_version: Option<i32>, name: Option<&str>) {
        let mut level = [tag(10, ""), tag(10, "Data")].concat();
        if let Some(version) = data_version {
            level.extend([tag(3, "DataVersion"), version.to_be_bytes().to_vec()].concat());
        }
        if let Some(name) = name {
            level.extend([tag(10, "Version"), tag(8, "Name")].concat());
            level.extend((name.len() as u16).to_be_bytes());
            level.extend(name.as_bytes());
            level.push(0);
        }
        level.extend([0, 0]);
        std::fs::create_dir_all(dir.join("region")).unwrap();
        std::fs::write(dir.join("level.dat"), gzip(&level)).unwrap();
    }

    #[test]
    fn a_java_world_older_than_1_13_does_not_open() {
        let tmp = Temp::new("too-old");
        let open = |folder: &str, version, name| {
            let dir = tmp.0.join(folder);
            java_world(&dir, version, name);
            Folders::default().open_world(dir.to_str().unwrap())
        };
        let refused = open("a", Some(1343), Some("1.12.2")).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "This world was last saved by 1.12.2. Lumlith reads worlds from 1.13 on. \
             Open a copy of it in a newer Minecraft first."
        );
        let refused = open("b", None, None).unwrap_err();
        assert_eq!(refused, Error::TooOld(None));
        assert!(refused.to_string().contains("by a version before 1.13."));
        assert!(open("c", Some(1519), Some("1.13")).is_ok());
    }

    #[test]
    fn an_empty_db_is_damage() {
        let tmp = Temp::new("emptydb");
        let dir = tmp.0.join("w");
        std::fs::create_dir_all(dir.join("db")).unwrap();
        // The least `level.dat`: version, length, an empty root compound.
        let level = [10, 0, 0, 0, 4, 0, 0, 0, 10, 0, 0, 0];
        std::fs::write(dir.join("level.dat"), level).unwrap();
        let folders = Folders {
            worlds_dir: Some(tmp.0.join("none")),
            ..Folders::default()
        };
        let error = folders.open_world(dir.to_str().unwrap()).err().unwrap();
        assert!(matches!(error, Error::Damaged(_)), "{error:?}");
        assert!(error.to_string().starts_with("I/O error: "), "{error}");
    }

    #[test]
    fn world_errors_keep_their_text() {
        use std::io::{Error as Io, ErrorKind};
        let make = [
            || WorldError::Changed,
            || WorldError::Corrupt("bad".into()),
            || WorldError::Io(Io::new(ErrorKind::UnexpectedEof, "short")),
            || WorldError::Io(Io::other("boom")),
            || WorldError::InUse("held".into()),
        ];
        for e in make {
            assert_eq!(world_error(e()).to_string(), e().to_string());
        }
        assert!(matches!(world_error(make[0]()), Error::Changed(_)));
        assert!(matches!(world_error(make[1]()), Error::Damaged(_)));
        assert!(matches!(world_error(make[2]()), Error::Damaged(_)));
        assert!(matches!(world_error(make[3]()), Error::Other(_)));
        assert!(matches!(world_error(make[4]()), Error::InUse(_)));
    }

    /// Copies the small test world to `to`; false without `LUMLITH_DATA`.
    fn small_world(to: &Path) -> bool {
        let Some(data) = std::env::var_os("LUMLITH_DATA") else {
            eprintln!("LUMLITH_DATA is not set; skipping");
            return false;
        };
        let from = Path::new(&data).join("4-chunks");
        std::fs::create_dir_all(to.join("db")).unwrap();
        std::fs::copy(from.join("level.dat"), to.join("level.dat")).unwrap();
        for file in std::fs::read_dir(from.join("db")).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), to.join("db").join(file.file_name())).unwrap();
        }
        true
    }

    #[test]
    fn the_copy_stays_while_another_thread_uses_the_world() {
        let tmp = Temp::new("copy-used");
        if !small_world(&tmp.0.join("worlds").join("w")) {
            return;
        }
        let folders = Folders {
            worlds_dir: Some(tmp.0.join("worlds")),
            snapshot_dir: Some(tmp.0.join("snaps")),
            ..Folders::default()
        };
        let world = std::sync::Arc::new(folders.open_world("w").unwrap());
        assert!(world.from_snapshot());
        let theirs = std::sync::Arc::clone(&world);
        let (go, wait) = std::sync::mpsc::channel();
        let user = std::thread::spawn(move || {
            wait.recv().unwrap();
            let dim = Dimension::Overworld;
            let chunk = theirs.source().chunks(dim).unwrap()[0];
            assert!(theirs.source().read_chunk(dim, chunk).unwrap().is_some());
        });
        drop(world);
        finish_removals();
        let copy = tmp.0.join("snaps").join("w");
        assert!(copy.join("level.dat").is_file(), "in use");
        go.send(()).unwrap();
        user.join().unwrap();
        finish_removals();
        assert!(!copy.exists() && !tmp.0.join("snaps").join("w.lock").exists());
    }

    #[test]
    fn a_world_read_in_place_stays() {
        let tmp = Temp::new("in-place");
        let dir = tmp.0.join("w");
        if !small_world(&dir) {
            return;
        }
        let folders = Folders {
            worlds_dir: Some(tmp.0.join("worlds")),
            snapshot_dir: Some(tmp.0.join("snaps")),
            ..Folders::default()
        };
        let files = || std::fs::read_dir(dir.join("db")).unwrap().count();
        let before = files();
        let world = folders.open_world(dir.to_str().unwrap()).unwrap();
        assert!(!world.from_snapshot());
        drop(world);
        finish_removals();
        assert!(dir.join("level.dat").is_file());
        assert_eq!(files(), before);
    }

    #[test]
    fn synthetic_world_opens() {
        let opened = Folders::default().open_world("synthetic:demo").unwrap();
        assert!(opened.bedrock().is_none());
        assert!(!opened.from_snapshot());
        assert!(!opened.source().dimensions().is_empty());
    }

    #[test]
    fn newest_first_with_ties_and_missing_dates() {
        use std::time::{Duration, SystemTime};
        let entry = |folder: &str, name: &str, day: Option<u64>| WorldEntry {
            folder: folder.to_string(),
            name: Some(name.to_string()),
            path: PathBuf::from(folder),
            changed: day.map(|d| SystemTime::UNIX_EPOCH + Duration::from_secs(d * 86_400)),
            picture: None,
            edition: Edition::Bedrock,
            saved_by: None,
        };
        let mut worlds = [
            entry("a", "Alpha", None),
            entry("b", "Old", Some(1)),
            entry("d", "Same", Some(2)),
            entry("c", "Same", Some(2)),
            entry("e", "Earlier name", Some(2)),
            entry("f", "New", Some(3)),
        ];
        sort_newest_first(&mut worlds);
        let order: Vec<&str> = worlds.iter().map(|w| w.folder.as_str()).collect();
        assert_eq!(order, ["f", "e", "c", "d", "b", "a"]);
        // Too old to be opened: after all others, those by date too.
        for world in &mut worlds {
            if matches!(world.folder.as_str(), "f" | "c") {
                world.saved_by = Some(SavedBy {
                    data_version: 1343,
                    name: None,
                });
            }
        }
        sort_newest_first(&mut worlds);
        let order: Vec<&str> = worlds.iter().map(|w| w.folder.as_str()).collect();
        assert_eq!(order, ["e", "d", "b", "a", "f", "c"]);
    }

    #[test]
    fn errors_name_no_option() {
        for e in [
            Error::NoWorldsFolder,
            Error::NoPacksFolder,
            Error::NoJavaGame,
            Error::NoSnapshotFolder,
            Error::NotAWorld("x".to_string()),
            Error::TooOld(None),
            Error::ImageTooLarge {
                pixels: 2,
                limit: 1,
            },
            Error::Changed("moved".to_string()),
            Error::Damaged("bad".to_string()),
            Error::InUse("held".to_string()),
            Error::Other("boom".to_string()),
        ] {
            let text = e.to_string();
            assert!(!text.is_empty() && !text.contains("--"), "{text}");
        }
    }
}
