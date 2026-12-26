//! What has been read from the game's files, kept for many threads.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use blocks::Opacity;
use blocks::image::RgbaImage;

use crate::blockstates::Definition;
use crate::font::Font;
use crate::models::BlockModel;

/// A value per name, each made once.
pub(crate) struct Kept<T>(RwLock<HashMap<String, Arc<OnceLock<T>>>>);

impl<T> Default for Kept<T> {
    fn default() -> Kept<T> {
        Kept(RwLock::new(HashMap::new()))
    }
}

impl<T: Clone> Kept<T> {
    /// The value of `name`; `make` runs only for the first one who asks.
    pub(crate) fn get(&self, name: &str, make: impl FnOnce() -> T) -> T {
        let found = self.0.read().expect("no panic holds it").get(name).cloned();
        let cell = found.unwrap_or_else(|| {
            let mut map = self.0.write().expect("no panic holds it");
            map.entry(name.to_string()).or_default().clone()
        });
        cell.get_or_init(make).clone()
    }
}

/// The parsed files of one version of the game.
#[derive(Default)]
pub(crate) struct Parsed {
    pub(crate) definitions: Kept<Option<Arc<Definition>>>,
    pub(crate) models: Kept<Option<Arc<BlockModel>>>,
    pub(crate) opacities: Kept<Opacity>,
    /// Pictures that do not move, to look for holes in.
    pub(crate) stills: Kept<Option<Arc<RgbaImage>>>,
    pub(crate) font: OnceLock<Font>,
}
