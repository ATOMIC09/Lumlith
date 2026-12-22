//! What the render queue takes from the window: worlds, packs and a repaint.

use std::sync::Arc;

use bedrock::tints::BiomeTints;
use eframe::egui;
use project::{Error, OpenWorld, Packs, QueueHost};

use crate::card::Card;
use crate::map_worker::SharedPacks;
use crate::opening::Opener;

/// The queue's side of the window.
pub struct Host {
    /// Opens worlds, shared with the wall.
    pub opener: Arc<Opener>,
    /// The game's packs.
    pub packs: SharedPacks,
    /// Woken when the rows change.
    pub ctx: egui::Context,
    /// The window's graphics device.
    pub card: Arc<Card>,
}

impl QueueHost for Host {
    fn open_world(&self, world: &str) -> Result<Arc<OpenWorld>, Error> {
        self.opener.open(&mut self.opener.lock(), world)
    }

    fn packs(&self) -> Result<(Arc<Packs>, Arc<BiomeTints>), Error> {
        let loaded = self.packs.wait().as_ref();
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
