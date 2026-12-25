//! Which dimension a scene is lit as: the overworld has its sun, moon and sky; the Nether and the
//! End have an even light and a plain sky.

use crate::colour::to_linear;
use crate::sky::{Lamp, SkyLight, sky_light};

/// The factors of the Nether's even light on linear albedo, for a face that looks up, to the side
/// and down: measured in the game as factors on the stored colours, turned into linear light.
pub const NETHER_LIGHT: [[f32; 3]; 3] = [
    [0.775, 0.775, 0.775],
    [0.565, 0.524, 0.466],
    [0.404, 0.324, 0.247],
];

/// The same of the End.
pub const END_LIGHT: [[f32; 3]; 3] = [
    [0.358, 0.495, 0.440],
    [0.176, 0.247, 0.213],
    [0.084, 0.115, 0.102],
];

/// The End's sky and fog, sRGB.
pub(crate) const END_SKY: [u8; 3] = [0x0B, 0x08, 0x0C];

/// The dimension a scene is lit as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// The sun by day, the moon by night, and their sky.
    #[default]
    Overworld,
    /// The Nether, with the colour of its fog, sRGB.
    Nether {
        /// The colour seen where no block is.
        fog: [u8; 3],
    },
    /// The End.
    End {
        /// Whether camera and mirrored rays see the purple glow.
        glow: bool,
    },
}

impl Place {
    /// The Nether with its plain fog.
    pub const NETHER: Place = Place::Nether {
        fog: [0x33, 0x08, 0x08],
    };

    /// The linear colour of the sky, the same in every direction, and of the fog; `None` in the
    /// overworld, whose sky depends on the sun.
    pub fn plain_sky(self) -> Option<[f32; 3]> {
        match self {
            Place::Overworld => None,
            Place::Nether { fog } => Some(fog.map(to_linear)),
            Place::End { .. } => Some(END_SKY.map(to_linear)),
        }
    }

    /// The factors of the even light (up, side, down); `None` in the overworld.
    pub fn even_faces(self) -> Option<[[f32; 3]; 3]> {
        match self {
            Place::Overworld => None,
            Place::Nether { .. } => Some(NETHER_LIGHT),
            Place::End { .. } => Some(END_LIGHT),
        }
    }

    /// The factor of the even light on linear albedo, for the unit shading normal `n`; `None` in
    /// the overworld. `even_light` in `light.wgsl`.
    pub fn even_light(self, n: [f32; 3]) -> Option<[f32; 3]> {
        let [up, side, down] = self.even_faces()?;
        let square = n.map(|c| c * c);
        let y = if n[1] > 0.0 { up } else { down };
        Some(std::array::from_fn(|k| {
            (square[0] + square[2]) * side[k] + square[1] * y[k]
        }))
    }

    /// What stands in the sky and gives light, for the unit vector `sun`: nothing outside the
    /// overworld.
    pub fn sky_light(self, sun: [f64; 3]) -> SkyLight {
        match self {
            Place::Overworld => sky_light(sun),
            Place::Nether { .. } | Place::End { .. } => SkyLight {
                towards: sun,
                colour: [0.0; 3],
                lamp: Lamp::None,
                sky: [0.0; 3],
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_even_light_follows_the_way_a_face_looks() {
        for (place, faces) in [
            (Place::NETHER, NETHER_LIGHT),
            (Place::End { glow: true }, END_LIGHT),
        ] {
            let [up, side, down] = faces;
            let of = |n| place.even_light(n).unwrap();
            assert_eq!(of([0.0, 1.0, 0.0]), up);
            assert_eq!(of([0.0, -1.0, 0.0]), down);
            for n in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]] {
                assert_eq!(of(n), side);
            }
            for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
                assert_eq!(of(n), side);
            }
            // Half way between up and a side, the two in equal parts.
            let half = std::f32::consts::FRAC_1_SQRT_2;
            for (got, (a, b)) in of([half, half, 0.0]).iter().zip(up.iter().zip(side)) {
                assert!((got - 0.5 * (a + b)).abs() < 1e-6);
            }
        }
        assert_eq!(Place::Overworld.even_light([0.0, 1.0, 0.0]), None);
        assert_eq!(Place::Overworld.plain_sky(), None);
    }

    #[test]
    fn only_the_overworld_has_a_sun_or_moon() {
        let sun = [0.0, 1.0, 0.0];
        assert_eq!(Place::Overworld.sky_light(sun), sky_light(sun));
        for place in [Place::NETHER, Place::End { glow: true }] {
            let light = place.sky_light(sun);
            assert_eq!(light.lamp, Lamp::None);
            assert_eq!((light.colour, light.sky), ([0.0; 3], [0.0; 3]));
        }
    }
}
