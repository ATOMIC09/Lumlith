//! The law of the game's own light, as measured in the game's pictures: display values from the
//! two light levels of a cell. `fancy.wgsl` computes the same.

use std::f64::consts::PI;

use crate::Place;

/// The share of a light level (0 to 15, also between whole numbers) of the brightest.
pub fn fancy_curve(level: f32) -> f32 {
    let f = level / 15.0;
    f / (4.0 - 3.0 * f)
}

/// The colour of the sky's light for a sun at height `sun_y` (the `y` of its unit vector), which
/// stands for the time of day; around sunrise and sunset it is mixed with the sunset's colour.
pub fn fancy_sky_colour(sun_y: f64) -> [f32; 3] {
    let q = sun_y.clamp(-1.0, 1.0);
    let night = (1.0 - (2.0 * q + 0.2)).clamp(0.0, 1.0);
    let share = (1.0 - night) * 0.8 + 0.2;
    let red = share * 0.65 + 0.35;
    let mut colour = [red, red, 1.0].map(|c| c * (share * 0.95 + 0.05));
    if q.abs() <= 0.4 {
        let g = q / 0.4 * 0.5 + 0.5;
        let strength = 0.16 * (1.0 - (1.0 - (PI * g).sin()) * 0.99).powi(2);
        let sunset = [0.3 * g + 0.7, 0.7 * g * g + 0.2, 0.2];
        colour = std::array::from_fn(|c| colour[c] + (sunset[c] - colour[c]) * strength);
    }
    colour.map(|c| c as f32)
}

/// The light of the lamps at a block level, `factor` times its curve.
pub fn fancy_lamps(block: f32, factor: f32) -> [f32; 3] {
    let h = factor * fancy_curve(block) + 0.008 * block.min(1.0);
    [
        h,
        h * ((h * 0.6 + 0.4) * 0.6 + 0.4),
        h * (h * h * 0.6 + 0.4),
    ]
}

/// The light shown for the sum `ambient + lamps` of one colour, at the game's brightness of 0
/// to 1, before the side and the openness.
pub fn fancy_shown(sum: f32, brightness: f32) -> f32 {
    let x = (sum * 0.96 + 0.03).clamp(0.0, 1.0);
    let y = x + (1.0 - (1.0 - x).powi(4) - x) * brightness;
    (y * 0.96 + 0.03).clamp(0.0, 1.0)
}

/// The ambient light that [`fancy_shown`] turns into `shown` at full brightness.
fn fancy_ambient(shown: f32) -> f32 {
    let y = ((shown - 0.03) / 0.96).clamp(0.0, 1.0);
    let x = 1.0 - (1.0 - y).sqrt().sqrt();
    (x - 0.03) / 0.96
}

/// The brightness of a side that looks up, north or south, west or east, and down, in a place
/// with an even light; `None` in the overworld.
pub fn fancy_even_sides(place: Place) -> Option<[f32; 4]> {
    match place {
        Place::Overworld => None,
        Place::Nether { .. } => Some([1.0; 4]),
        Place::End { .. } => Some([1.0, 0.75, 0.75, 0.6]),
    }
}

/// The ambient light of the Nether and the End on a face with the unit normal `n` and the side
/// brightness `side`: at full brightness the face shows the even light. `None` in the overworld.
pub fn fancy_even_ambient(place: Place, n: [f32; 3], side: f32) -> Option<[f32; 3]> {
    let light = place.even_light(n)?;
    Some(light.map(|l| fancy_ambient(display(l) / side)))
}

/// The display value of a linear one, not rounded to a byte.
fn display(l: f32) -> f32 {
    if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(got: [f32; 3], want: [f32; 3], by: f32) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < by, "{got:?} instead of {want:?}");
        }
    }

    /// The light of a face that looks up, open and with sky colour of the sun height `q`.
    fn lit(sky: f32, block: f32, q: f64, b: f32) -> [f32; 3] {
        let (colour, lamps) = (fancy_sky_colour(q), fancy_lamps(block, 1.9));
        std::array::from_fn(|c| fancy_shown(fancy_curve(sky) * colour[c] + lamps[c], b))
    }

    #[test]
    fn the_light_is_the_measured_law() {
        near(lit(15.0, 0.0, 1.0, 0.5), [0.9852; 3], 1e-4);
        near(lit(15.0, 0.0, -1.0, 0.0), [0.16497, 0.16497, 0.27998], 1e-4);
        near(lit(9.5, 7.25, -1.0, 1.0), [0.87891, 0.8038, 0.71676], 1e-4);
        near(lit(4.0, 14.0, 0.215_185_44, 0.5), [0.99; 3], 1e-4);
        near(lit(0.0, 0.0, 1.0, 0.0), [0.0588; 3], 1e-4);
        near(
            lit(12.0, 0.5, 0.823_461_03, 0.5),
            [0.74059, 0.7359, 0.73258],
            1e-4,
        );
    }

    #[test]
    fn the_sunset_colours_the_sky_light() {
        near(fancy_sky_colour(-0.0057), [0.32175, 0.24534, 0.35402], 1e-4);
        near(fancy_sky_colour(0.2), [0.58138, 0.55466, 0.65599], 1e-4);
        near(fancy_sky_colour(-0.4), [0.11521, 0.1152, 0.24], 1e-5);
        near(fancy_sky_colour(0.41), [1.0; 3], 1e-6);
        near(fancy_sky_colour(-1.0), [0.11520, 0.11520, 0.24], 1e-5);
    }

    #[test]
    fn full_brightness_shows_the_even_light_of_the_nether_and_the_end() {
        for place in [Place::NETHER, Place::End { glow: true }] {
            let sides = fancy_even_sides(place).unwrap();
            for (n, side) in [
                ([0.0, 1.0, 0.0], sides[0]),
                ([0.0, 0.0, 1.0], sides[1]),
                ([1.0, 0.0, 0.0], sides[2]),
                ([0.0, -1.0, 0.0], sides[3]),
            ] {
                let ambient = fancy_even_ambient(place, n, side).unwrap();
                let shown = ambient.map(|s| fancy_shown(s, 1.0) * side);
                near(shown, place.even_light(n).unwrap().map(display), 1e-4);
            }
        }
        assert_eq!(fancy_even_sides(Place::Overworld), None);
    }
}
