//! Water seen from outside: what is under it gets darker and bluer with the length of the way
//! through it, and the water's own deep colour takes its place.

use crate::Place;
use crate::sky::sky_light;

/// What water takes of the light per block of the way, per linear channel: measured in the game.
pub const WATER_LOSS: [f32; 3] = [0.187, 0.099, 0.063];

/// The linear colour of deep water under a full sky (sRGB 14, 68, 102): measured in the game.
pub const WATER_DEEP: [f32; 3] = [0.0044, 0.0578, 0.133];

/// The most cells of water a ray is followed through.
pub(crate) const MAX_WATER_CELLS: u32 = 96;

/// The light at the surface of the water per channel, a factor on [`WATER_DEEP`], for the unit
/// vector `sun`: 1 by day, the moonlight at night, the even upward light outside the overworld.
pub fn water_level(place: Place, sun: [f64; 3]) -> [f32; 3] {
    place
        .even_light([0.0, 1.0, 0.0])
        .unwrap_or_else(|| sky_light(sun).sky.map(|c| c.min(1.0)))
}

/// The water a ray went through on one segment of its way.
pub(crate) struct Wet {
    /// What the water lets through of the light from behind it.
    pub through: [f32; 3],
    /// The share of the deep colour in front of that.
    pub glow: [f32; 3],
    /// Where the ray first went into water, on the air side of the surface, and the length of
    /// its way up to there.
    pub entry: Option<([f64; 3], f64)>,
}

impl Default for Wet {
    fn default() -> Wet {
        Wet {
            through: [1.0; 3],
            glow: [0.0; 3],
            entry: None,
        }
    }
}

impl Wet {
    /// A further `length` blocks of water, behind what was added before.
    pub(crate) fn add(&mut self, length: f64) {
        for (k, loss) in WATER_LOSS.into_iter().enumerate() {
            let t = (-(length as f32) * loss).exp();
            self.glow[k] += self.through[k] * (1.0 - t);
            self.through[k] *= t;
        }
    }
}
