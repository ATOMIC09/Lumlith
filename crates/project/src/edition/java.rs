//! What is Java's alone in opening, naming and drawing.

use std::path::{Path, PathBuf};

use java::{GameFiles, Names, sky, versions};
use world::Dimension;

use super::traced_pictures;
use crate::{Error, other};

/// The opened files of an installed Java game.
pub(crate) struct JavaFiles {
    pub(super) game: GameFiles,
    pub(super) names: Names,
}

impl JavaFiles {
    /// Opens a jar of the game, to picture the maps of the folder `maps` of a world.
    pub(crate) fn open(jar: &Path, maps: Option<PathBuf>) -> Result<JavaFiles, Error> {
        let game = GameFiles::open(jar).map_err(other)?.with_maps(maps);
        let names = Names::load(&game);
        Ok(JavaFiles { game, names })
    }
}

/// The jar to read for `chosen`, a jar or a game folder; without it, for the game's own folders:
/// the newest installed release from 1.14 on.
pub(crate) fn jar(chosen: Option<&Path>) -> Option<PathBuf> {
    match chosen {
        Some(path) if path.is_file() => Some(path.to_path_buf()),
        Some(folder) => versions::newest(folder).map(|v| v.jar),
        None => java::discover::default_folders()
            .iter()
            .find_map(|folder| versions::newest(folder))
            .map(|v| v.jar),
    }
}

/// The pictures of the sky of `dim`, as for Bedrock.
pub(super) fn sky_pictures(game: &GameFiles, dim: Dimension) -> Vec<u32> {
    match dim {
        Dimension::Nether => Vec::new(),
        Dimension::End => traced_pictures([sky::end_sky(game), sky::end_flash(game), None]),
        Dimension::Overworld => {
            traced_pictures([sky::sun(game), sky::full_moon(game), sky::clouds(game)])
        }
    }
}
