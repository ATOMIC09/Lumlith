//! A world opened by either edition, and finding the folder a text names.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use bedrock::BedrockWorld;
use bedrock::snapshot::{Marks as BedrockMarks, marks};
use java::JavaWorld;
use world::{Dimension, SyntheticWorld, WorldSource};

use crate::Edition;
use crate::world_file::Held;

/// A world opened by [`Folders::open_world`].
pub struct OpenWorld {
    pub(crate) kind: Kind,
    /// The folder the world was read from and its marks then.
    pub(crate) origin: Option<(PathBuf, Marks)>,
    /// The folder of a world unpacked from a file; after `kind`, so it goes once that is closed.
    pub(crate) unpacked: Option<(PathBuf, Held)>,
    /// The text that names a world of a file, in full.
    pub(crate) in_file: Option<PathBuf>,
}

/// What a few files of a world say of the state it is in.
#[derive(PartialEq)]
pub(crate) enum Marks {
    Bedrock(BedrockMarks),
    Java(Vec<(PathBuf, u64, SystemTime)>),
}

impl Marks {
    pub(crate) fn of(dir: &Path, edition: Edition) -> Option<Marks> {
        match edition {
            Edition::Bedrock => marks(dir).map(Marks::Bedrock),
            Edition::Java => java::discover::file_marks(dir).map(Marks::Java),
        }
    }
}

/// True when the game (of either edition) has the world in `dir` open; always false outside
/// Windows.
pub fn open_in_game(dir: &Path) -> bool {
    bedrock::discover::open_in_game(dir) || java::discover::open_in_game(dir)
}

impl fmt::Debug for OpenWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let origin = self.origin.as_ref().map(|(dir, _)| dir);
        f.debug_struct("OpenWorld")
            .field("origin", &origin)
            .finish_non_exhaustive()
    }
}

pub(crate) enum Kind {
    Synthetic(SyntheticWorld),
    /// A Bedrock world and whether it was read from a snapshot copy.
    Bedrock(Box<BedrockWorld>, bool),
    Java(Box<JavaWorld>),
}

impl OpenWorld {
    /// x and z of the spawn point; `None` for the synthetic world or when the world names none.
    pub fn spawn(&self) -> Option<[i32; 2]> {
        match &self.kind {
            Kind::Synthetic(_) => None,
            Kind::Bedrock(w, _) => w.spawn(),
            Kind::Java(w) => w.spawn(),
        }
    }

    /// The dimension and block where the player whose world it is was last; `None` for the
    /// synthetic world or when the world does not say.
    pub fn player(&self) -> Option<(Dimension, [i32; 3])> {
        match &self.kind {
            Kind::Synthetic(_) => None,
            Kind::Bedrock(w, _) => w.player(),
            Kind::Java(w) => w.player(),
        }
    }

    /// The name the world gives itself; `None` if it gives none.
    pub fn name(&self) -> Option<String> {
        let name = match &self.kind {
            Kind::Synthetic(_) => None,
            Kind::Bedrock(..) => {
                let unpacked = self.unpacked.as_ref().map(|(dir, _)| dir);
                let dir = unpacked.or_else(|| self.origin.as_ref().map(|(dir, _)| dir))?;
                std::fs::read_to_string(dir.join("levelname.txt")).ok()
            }
            Kind::Java(w) => w.name().map(str::to_string),
        }?;
        Some(name.trim().to_string()).filter(|n| !n.is_empty())
    }

    /// The edition of the world; `None` for the synthetic world.
    pub fn edition(&self) -> Option<Edition> {
        match &self.kind {
            Kind::Synthetic(_) => None,
            Kind::Bedrock(..) => Some(Edition::Bedrock),
            Kind::Java(_) => Some(Edition::Java),
        }
    }

    /// The world, whatever its kind.
    pub fn source(&self) -> &dyn WorldSource {
        match &self.kind {
            Kind::Synthetic(w) => w,
            Kind::Bedrock(w, _) => w.as_ref(),
            Kind::Java(w) => w.as_ref(),
        }
    }

    /// The Bedrock world, if it is one.
    pub fn bedrock(&self) -> Option<&BedrockWorld> {
        match &self.kind {
            Kind::Bedrock(w, _) => Some(w),
            Kind::Synthetic(_) | Kind::Java(_) => None,
        }
    }

    /// The Java world, if it is one.
    pub fn java(&self) -> Option<&JavaWorld> {
        match &self.kind {
            Kind::Java(w) => Some(w),
            Kind::Synthetic(_) | Kind::Bedrock(..) => None,
        }
    }

    /// True when the world's folder differs from how it was when it was read and the game does
    /// not have it open. A folder that cannot be read just now counts as unchanged.
    pub fn changed_on_disk(&self) -> bool {
        let Some((dir, then)) = &self.origin else {
            return false;
        };
        let edition = match then {
            Marks::Bedrock(_) => Edition::Bedrock,
            Marks::Java(_) => Edition::Java,
        };
        Marks::of(dir, edition).is_some_and(|now| now != *then) && !open_in_game(dir)
    }

    /// True when the world is read from a snapshot copy.
    pub fn from_snapshot(&self) -> bool {
        matches!(self.kind, Kind::Bedrock(_, true))
    }
}

/// True when `dir` looks like a Bedrock world folder.
pub(crate) fn is_world_dir(dir: &Path) -> bool {
    dir.join("level.dat").is_file() && dir.join("db").is_dir()
}

/// True when `dir` looks like a world folder of either edition; nothing is opened.
pub fn is_world(dir: &Path) -> bool {
    edition_of(dir).is_some()
}

/// The edition of the world in `dir`, `None` when it holds none.
fn edition_of(dir: &Path) -> Option<Edition> {
    if is_world_dir(dir) {
        Some(Edition::Bedrock)
    } else if java::discover::is_world(dir) {
        Some(Edition::Java)
    } else {
        None
    }
}

/// Finds the world folder for `spec`: a path, or a folder name in a worlds folder or in the
/// Java game's saves folders `saves`.
pub(crate) fn find_world(
    spec: &str,
    dirs: &[PathBuf],
    saves: &[PathBuf],
) -> Option<(PathBuf, Edition)> {
    let path = Path::new(spec);
    let at = |dir: PathBuf| edition_of(&dir).map(|edition| (dir, edition));
    if let Some(found) = at(path.to_path_buf()) {
        return Some(found);
    }
    // A bare folder name only; never a path that could leave the worlds folder.
    let mut parts = path.components();
    let bare = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
    if !bare {
        return None;
    }
    dirs.iter().chain(saves).find_map(|d| at(d.join(path)))
}
