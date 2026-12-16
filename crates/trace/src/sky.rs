//! The sky and the sun: radiance of the sky by direction, the constant that turns it into light,
//! and where the sun is.

use crate::colour::to_linear;

/// The angular radius of the sun's disc, in degrees.
pub const SUN_RADIUS_DEGREES: f64 = 1.0;

/// The irradiance of the sun on a face square to it, in units where a white upward face under a
/// sun overhead and an open sky reflects radiance 1.
pub const SUN_IRRADIANCE: f64 = 0.75 * std::f64::consts::PI;

/// The irradiance of the sky on an unoccluded upward face.
pub const SKY_IRRADIANCE: f64 = 0.25 * std::f64::consts::PI;

/// The elevation (degrees) from which the sky shows its zenith colour.
const ZENITH_DEGREES: f64 = 70.0;

/// The sky colour at the horizon, sRGB.
const HORIZON: [u8; 3] = [170, 209, 254];

/// The sky colour at 70 degrees and above, sRGB.
const ZENITH: [u8; 3] = [143, 183, 248];

/// The seen radiance of the sky (linear RGB) in the direction with vertical component `y` of a
/// unit vector: the horizon colour at elevation 0 and below, a smooth blend up to the zenith
/// colour at 70 degrees and above.
pub fn sky_radiance(y: f64) -> [f32; 3] {
    let elevation = y.clamp(-1.0, 1.0).asin().to_degrees();
    let t = (elevation / ZENITH_DEGREES).clamp(0.0, 1.0);
    let s = (t * t * (3.0 - 2.0 * t)) as f32;
    std::array::from_fn(|k| {
        let (a, b) = (to_linear(HORIZON[k]), to_linear(ZENITH[k]));
        a + (b - a) * s
    })
}

/// The luminance of a linear RGB colour.
fn luminance(c: [f32; 3]) -> f64 {
    0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])
}

/// The neutral (grey) sky light in the direction with vertical component `y`, before the factor
/// [`sky_k`]: the luminance of [`sky_radiance`] in all three channels. Light from the sky has no
/// tint; only the sky as the camera sees it does.
pub fn sky_luminance(y: f64) -> f32 {
    luminance(sky_radiance(y)) as f32
}

/// The constant `k` such that the sky, as light (`k` times [`sky_luminance`], grey), gives an
/// unoccluded upward face an irradiance of [`SKY_IRRADIANCE`] in every channel.
///
/// Computed numerically: the irradiance is `2 pi` times the integral over elevation of the
/// radiance times `sin(e) cos(e)`.
pub fn sky_k() -> f32 {
    sky_k_with(20_000)
}

/// [`sky_k`] with `steps` midpoint steps.
fn sky_k_with(steps: u32) -> f32 {
    let h = std::f64::consts::FRAC_PI_2 / f64::from(steps);
    let mut sum = 0.0;
    for i in 0..steps {
        let e = (f64::from(i) + 0.5) * h;
        sum += f64::from(sky_luminance(e.sin())) * e.sin() * e.cos() * h;
    }
    (SKY_IRRADIANCE / (2.0 * std::f64::consts::PI * sum)) as f32
}

/// The unit vector towards the sun at game time `ticks`: it rises in the east at tick 0, is
/// overhead at 6000 and sets in the west at 12000.
pub fn sun_at_time(ticks: f64) -> [f64; 3] {
    let phi = ticks / 24000.0 * std::f64::consts::TAU;
    [phi.cos(), phi.sin(), 0.0]
}

/// The unit vector towards a sun at compass `azimuth` (0 north, -z; 90 east, +x) and `altitude`
/// above the horizon, both in degrees.
pub fn sun_at_angles(azimuth: f64, altitude: f64) -> [f64; 3] {
    let (sa, ca) = azimuth.to_radians().sin_cos();
    let (sh, ch) = altitude.to_radians().sin_cos();
    [sa * ch, sh, -ca * ch]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k_gives_the_sky_its_irradiance() {
        let k = f64::from(sky_k());
        // Integrate again, on another grid, with the radiance of a different step count.
        let steps = 7001;
        let h = std::f64::consts::FRAC_PI_2 / f64::from(steps);
        let mut e = 0.0;
        for i in 0..steps {
            let el = (f64::from(i) + 0.5) * h;
            e += k * f64::from(sky_luminance(el.sin())) * el.sin() * el.cos() * h;
        }
        e *= 2.0 * std::f64::consts::PI;
        assert!(
            (e / SKY_IRRADIANCE - 1.0).abs() < 0.005,
            "irradiance {e}, k {k}"
        );
    }

    #[test]
    fn the_sky_runs_from_the_horizon_to_the_zenith_colour() {
        let lin = |c: [u8; 3]| c.map(to_linear);
        assert_eq!(sky_radiance(0.0), lin(HORIZON));
        assert_eq!(sky_radiance(-0.5), lin(HORIZON));
        assert_eq!(sky_radiance(1.0), lin(ZENITH));
        assert_eq!(sky_radiance(70f64.to_radians().sin()), lin(ZENITH));
    }

    #[test]
    fn sun_directions() {
        let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        assert!(close(sun_at_time(0.0), [1.0, 0.0, 0.0]));
        assert!(close(sun_at_time(6000.0), [0.0, 1.0, 0.0]));
        assert!(close(sun_at_time(12000.0), [-1.0, 0.0, 0.0]));
        assert!(close(sun_at_angles(0.0, 0.0), [0.0, 0.0, -1.0]));
        assert!(close(sun_at_angles(90.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(close(sun_at_angles(123.0, 90.0), [0.0, 1.0, 0.0]));
    }
}
