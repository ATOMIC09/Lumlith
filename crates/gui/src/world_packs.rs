//! The game files of one world: a Java world has its own, a Bedrock world takes the window's.

use std::sync::Arc;

use project::{Edition, Error, OpenWorld, Places};

use crate::map_worker::{MapPacks, SharedPacks};

/// Said when there is no Java game to draw a Java world with.
pub const NO_JAVA: &str = "Java Edition was not found. Start it once in the Minecraft Launcher, or choose the Java folder.";

/// Reads the game files that draw `world`; not for the window's thread.
pub fn read(places: &Places, world: &OpenWorld) -> Result<MapPacks, Error> {
    let packs = places.packs_for(world)?;
    let tints = packs.load_tints()?;
    Ok(MapPacks {
        packs: Arc::new(packs),
        tints: Arc::new(tints),
    })
}

/// The files of a Java world, already read; `None` for a world drawn with the window's.
pub fn own(places: &Places, world: &OpenWorld) -> Result<Option<SharedPacks>, Error> {
    if world.edition() != Some(Edition::Java) {
        return Ok(None);
    }
    let shared = SharedPacks::default();
    // The first to be set, as the slot is new.
    let _ = shared.set(Ok(read(places, world)?));
    Ok(Some(shared))
}
