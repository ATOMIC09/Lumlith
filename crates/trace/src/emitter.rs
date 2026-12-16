//! Emitters and the night: how much light a block of a given light level casts, and how bright
//! the sky is for a sun at a given height.

/// The radiance (daylight level 1.0 is an open white face at noon) of a full-cube emitter of
/// light level 15 with a plain white texture, so that the cell of floor beside it reflects
/// radiance 1.0 at the centre of its top face.
///
/// The cube is seen from that point only through its one face towards the point; with `F` the
/// integral of `cos(theta_point) cos(theta_face) / r^2` over that face, the irradiance is
/// `C * F` and the reflected radiance of a white face `C * F / pi`, so `C = pi / F`. The unit
/// test `the_constant_lights_the_floor_beside_it_to_one` computes `F` and checks this value.
pub const EMITTER_C: f64 = 5.2594;

/// The area of the six faces of a full cube, in (1/16 block)^2.
pub(crate) const CUBE_AREA: f64 = 6.0 * 16.0 * 16.0;

/// The sky brightness factor for a sun at height `sun_y` (the vertical part of the unit vector
/// towards the sun): 1 from 10 degrees of altitude up, 0.005 from -10 degrees down, linear in
/// the altitude between.
pub(crate) fn day_factor(sun_y: f64) -> f32 {
    let altitude = sun_y.clamp(-1.0, 1.0).asin().to_degrees();
    if altitude >= 10.0 {
        1.0
    } else if altitude <= -10.0 {
        0.005
    } else {
        (0.005 + (1.0 - 0.005) * (altitude + 10.0) / 20.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_runs_from_night_to_full() {
        assert_eq!(day_factor(1.0), 1.0);
        assert_eq!(day_factor(10f64.to_radians().sin()), 1.0);
        assert_eq!(day_factor(-1.0), 0.005);
        assert!((day_factor(0.0) - 0.5025).abs() < 1e-6);
    }

    #[test]
    fn the_constant_lights_the_floor_beside_it_to_one() {
        // The floor point is the centre of the top face of the cell next to the emitter's
        // cell, at (1.5, 1, 0.5); the emitter's face towards it is x = 1, y 1 to 2, z 0 to 1
        // (the other faces face away from the point).
        let n = 4000;
        let mut f = 0.0;
        for i in 0..n {
            for j in 0..n {
                let y = (f64::from(i) + 0.5) / f64::from(n);
                let z = (f64::from(j) + 0.5) / f64::from(n) - 0.5;
                let r2: f64 = 0.25 + y * y + z * z;
                // cos(point) = y / r, cos(face) = 0.5 / r.
                f += y * 0.5 / (r2 * r2);
            }
        }
        f /= f64::from(n) * f64::from(n);
        let c = std::f64::consts::PI / f;
        assert!((c / EMITTER_C - 1.0).abs() < 1e-4, "C = {c}");
    }
}
