//! What the render queue takes from the window: worlds, packs and a repaint.

use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui;
use project::{Edition, Error, OpenWorld, Packs, QueueHost, Tints};

use crate::card::Card;
use crate::map_worker::SharedPacks;
use crate::opening::Opener;
use crate::world_packs::{self, NO_JAVA};

/// Where the queue finds the packs, which are read anew when another game folder is chosen.
pub type CurrentPacks = Arc<Mutex<SharedPacks>>;

/// The queue's side of the window.
pub struct Host {
    /// Opens worlds, shared with the wall.
    pub opener: Arc<Opener>,
    /// The game's packs, the newest read.
    pub packs: CurrentPacks,
    /// Woken when the rows change.
    pub ctx: egui::Context,
    /// The window's graphics device.
    pub card: Arc<Card>,
}

impl QueueHost for Host {
    fn open_world(&self, world: &str) -> Result<Arc<OpenWorld>, Error> {
        self.opener.open(&mut self.opener.lock(), world)
    }

    fn packs(&self, world: &OpenWorld) -> Result<(Arc<Packs>, Arc<Tints>), Error> {
        if world.edition() == Some(Edition::Java) {
            let loaded = world_packs::read(self.opener.places(), world).map_err(|e| match e {
                Error::NoJavaGame => Error::Other(NO_JAVA.to_string()),
                other => other,
            })?;
            return Ok((loaded.packs, loaded.tints));
        }
        let lock = self.packs.lock().unwrap_or_else(PoisonError::into_inner);
        let shared = SharedPacks::clone(&lock);
        drop(lock);
        let loaded = shared.wait().as_ref();
        let loaded = loaded.map_err(|e| Error::Other(e.clone()))?;
        Ok((Arc::clone(&loaded.packs), Arc::clone(&loaded.tints)))
    }

    fn changed(&self) {
        self.ctx.request_repaint();
    }

    fn device_lost(&self) -> bool {
        self.card.check()
    }
}
