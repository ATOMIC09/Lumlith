//! The sky and the sun: the plain sky that gives light and the constant that turns it into light,
//! the sky as it is seen (colours by the sun's height, the sun, the moon and the stars), the
//! colour of sunlight and where the sun is.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::colour::to_linear;
use crate::emitter::day_factor;
use crate::place::END_SKY;

/// The angular radius of the sun's disc, in degrees: the size of its light and shadows.
pub const SUN_RADIUS_DEGREES: f64 = 1.0;

/// The irradiance of the sun on a face square to it, in units where a white upward face under a
/// sun overhead and an open sky reflects radiance 1.
pub const SUN_IRRADIANCE: f64 = 0.75 * std::f64::consts::PI;

/// The irradiance of the sky on an unoccluded upward face.
pub const SKY_IRRADIANCE: f64 = 0.25 * std::f64::consts::PI;

// The plain sky: what lights the surfaces, and what parallel rays see.

/// The elevation (degrees) from which the plain sky shows its zenith colour.
const ZENITH_DEGREES: f64 = 70.0;

/// The plain sky's colour at the horizon, sRGB.
const HORIZON: [u8; 3] = [170, 209, 254];

/// The plain sky's colour at 70 degrees and above, sRGB.
const ZENITH: [u8; 3] = [143, 183, 248];

// The seen sky and the sunlight. All its numbers are here.

/// The seen sky by the sun's altitude in degrees: the colour at the horizon, at the zenith and of
/// the clouds, sRGB; linear between the rows.
const SKY_ROWS: [SkyRow; 6] = [
    (-14.0, [10, 13, 23], [0, 0, 1], [25, 25, 40]),
    (-8.0, [34, 26, 40], [5, 8, 22], [42, 36, 50]),
    (-2.0, [104, 44, 32], [20, 30, 60], [82, 60, 62]),
    // The sun's altitude at tick 12500, where these colours were measured.
    (4.56, [169, 71, 18], [43, 64, 112], [145, 108, 92]),
    (11.0, [206, 168, 138], [94, 130, 208], [222, 200, 190]),
    (20.0, [170, 209, 254], [122, 168, 255], [255, 255, 255]),
];

/// The altitude and the three colours of one row of [`SKY_ROWS`].
type SkyRow = (f64, [u8; 3], [u8; 3], [u8; 3]);

/// The sunlight's colour by the sun's altitude in degrees, sRGB; linear between the rows, and
/// used at a luminance of 1.
const SUNLIGHT_ROWS: [(f64, [u8; 3]); 4] = [
    (0.0, [255, 150, 92]),
    (3.0, [255, 184, 120]),
    (10.0, [255, 228, 196]),
    (20.0, [255, 255, 255]),
];

/// The altitude from which the sunlight has its full strength; it falls to nothing at 0.
const SUNLIGHT_FULL_DEGREES: f64 = 5.0;

/// The cotangent of the elevation from which (and below) the seen sky has the colour of the
/// horizon.
const HORIZON_COT: f32 = 7.3;

/// The cotangent of the elevation up from which it has the colour of the zenith; linear in the
/// cotangent between the two.
const ZENITH_COT: f32 = 0.5;

/// The sun, the moon and the stars fade out from the horizon down to this many degrees below it.
const FADE_DEGREES: f32 = 6.0;

/// The side of the whole sun picture over its distance: this, plus the next number times
/// `1 - sine of its altitude`. The bright core is a quarter of the picture.
const SUN_SIDE: (f64, f64) = (0.505, 0.17);

/// The same for the moon.
const MOON_SIDE: (f64, f64) = (0.335, 0.11);

/// The sun's texels are multiplied by 1 plus this times `1 - sine of its altitude`.
const SUN_LOW_GLOW: f64 = 0.9;

/// The factor on the moon's texels.
const MOON_GAIN: f32 = 1.0;

/// About this many stars are on the whole sky.
const STARS: f64 = 900.0;

/// The cells along a side of each of the six faces of the cube the stars are drawn from.
const STAR_CELLS: u32 = 32;

/// The least and most width of a star, in degrees.
const STAR_WIDTH: (f32, f32) = (0.13, 0.30);

/// The least and most grey a star adds, as an sRGB value of 0 to 1.
const STAR_GREY: (f32, f32) = (0.35, 0.5);

/// The sun's altitude where the stars begin to show, and where they show fully.
const STAR_FADE: (f64, f64) = (-4.0, -14.0);

// The clouds: a flat layer of cells, seen against the sky and in front of what lies behind them.
// The shader has the same numbers.

/// The usual height of the clouds' under side, which a scene may move.
pub const CLOUD_BASE: f64 = 192.0;

/// How thick the clouds are.
const CLOUD_THICKNESS: f64 = 4.0;

/// The side of a cell of the clouds in blocks; one texel of their picture is one cell.
const CLOUD_CELL: f64 = 16.0;

/// The least alpha of a texel that is a cloud.
const CLOUD_ALPHA_BORDER: u8 = 128;

/// The factor on the clouds' colour of their under side and of the sides met going along z and
/// along x (the last are the sides that run along z, facing east and west).
const CLOUD_UNDER: f32 = 0.75;
const CLOUD_OVER: f32 = 1.0;
const CLOUD_SIDE_Z: f32 = 1.0;
const CLOUD_SIDE_X: f32 = 0.92;

/// How much of the sky a near cloud covers.
const CLOUD_COVER: f64 = 0.70;

/// How much of the land or water behind it a near cloud covers.
const CLOUD_BEFORE: f64 = 0.60;

/// The level distance up to which a cloud covers that much, and from which it covers nothing;
/// linear between.
const CLOUD_NEAR: f64 = 340.0;
const CLOUD_FAR: f64 = 890.0;

/// The words before the texels in the block of the sky's pictures.
const PICTURE_HEADER: usize = 8;

// The End's sky: the pack's pattern on the inner faces of a cube, and a purple glow.

/// How often the pattern repeats along an edge of a face of the cube.
const END_REPEATS: f32 = 16.0;

/// The factor on the pattern's texels per channel: its mean, 121.26, shows as 10.49 7.6 11.46.
const END_GAIN: [f32; 3] = [10.49 / 121.26, 7.6 / 121.26, 11.46 / 121.26];

/// The factor on the glow's texels.
const GLOW_GAIN: f32 = 0.57;

/// The side of the glow's picture at distance 1.
const GLOW_SIDE: f32 = 2.0;

/// The middle of the glow (25 degrees high at yaw 155), and the ways the columns and the rows of
/// its picture run.
const GLOW_AT: F3 = [-0.383_022_2, 0.422_618_27, -0.821_393_8];
const GLOW_ACROSS: F3 = [0.906_307_8, 0.0, -0.422_618_27];
const GLOW_DOWN: F3 = [-0.178_606_2, -0.906_307_8, -0.383_022_2];

/// The linear light of the End's sky towards the unit vector `dir`, for camera and mirrored rays
/// of a perspective view: the pattern (the plain colour without its picture) and, with `glow`,
/// the purple glow on it. `pictures` are those of [`sky_pictures`] with the pattern in the sun's
/// place and the glow in the moon's. `end_sky` in `light.wgsl`.
pub(crate) fn end_sky(dir: [f32; 3], glow: bool, pictures: &[u32]) -> [f32; 3] {
    let head = |k: usize| pictures.get(k).copied().unwrap_or(0) as usize;
    let word = |at: usize| pictures.get(at).copied().unwrap_or(0);
    let channel = |w: u32, k: usize| ((w >> (8 * k)) & 255) as f32 / 255.0;
    let mut colour = END_SKY.map(|c| f32::from(c) / 255.0);
    let (first, side) = (head(0), head(1));
    if first != 0 {
        let a = dir.map(f32::abs);
        let axis = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        let texel = |k: usize| {
            let t = (dir[(axis + k) % 3] / a[axis] + 1.0) * 0.5 * END_REPEATS * side as f32;
            t as usize % side
        };
        let w = word(first + texel(2) * side + texel(1));
        colour = std::array::from_fn(|k| channel(w, k) * END_GAIN[k]);
    }
    let (first, side) = (head(2), head(3));
    let c = dot(dir, GLOW_AT);
    if glow && first != 0 && c > 0.0 {
        let p: F3 = std::array::from_fn(|k| dir[k] / c - GLOW_AT[k]);
        let u = dot(p, GLOW_ACROSS) / GLOW_SIDE;
        let v = dot(p, GLOW_DOWN) / GLOW_SIDE;
        if (-0.5..0.5).contains(&u) && (-0.5..0.5).contains(&v) {
            // Between the four nearest texels, those of the border held outwards.
            let split = |s: f32| {
                let x = (s + 0.5) * side as f32 - 0.5;
                let low = x.floor();
                let at = |i: f32| (i.max(0.0) as usize).min(side - 1);
                ([at(low), at(low + 1.0)], x - low)
            };
            let ((xs, fx), (ys, fy)) = (split(u), split(v));
            for (k, out) in colour.iter_mut().enumerate() {
                let row = |y: usize| {
                    let [a, b] = xs.map(|x| channel(word(first + y * side + x), k));
                    a + (b - a) * fx
                };
                let [a, b] = ys.map(row);
                *out += (a + (b - a) * fy) * GLOW_GAIN;
            }
        }
    }
    colour.map(|c| decode(c.min(1.0)))
}

/// The plain radiance of the sky (linear RGB) in the direction with vertical component `y` of a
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
/// tint.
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

/// The value at `x` of rows that are in the order of their first number, linear between them and
/// held at the ends; the colour is in sRGB values of 0 to 1.
fn between<T>(
    rows: &[T],
    x: f64,
    key: impl Fn(&T) -> f64,
    colour: impl Fn(&T) -> [u8; 3],
) -> [f64; 3] {
    let above = rows.iter().position(|r| key(r) > x).unwrap_or(rows.len());
    let (low, high) = (
        &rows[above.saturating_sub(1)],
        &rows[above.min(rows.len() - 1)],
    );
    let span = key(high) - key(low);
    let t = if span > 0.0 {
        (x - key(low)) / span
    } else {
        0.0
    };
    let (a, b) = (colour(low), colour(high));
    std::array::from_fn(|k| (f64::from(a[k]) + (f64::from(b[k]) - f64::from(a[k])) * t) / 255.0)
}

/// The altitude in degrees of the unit direction `sun`.
fn altitude(sun: [f64; 3]) -> f64 {
    sun[1].clamp(-1.0, 1.0).asin().to_degrees()
}

/// An sRGB value of 0 to 1 as linear light.
fn decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The colour of the sunlight (linear, a factor on [`SUN_IRRADIANCE`]) for the unit direction
/// `sun`: white with the sun high, warm and of luminance 1 when it is low, fading out to nothing
/// as it reaches the horizon.
pub fn sun_light(sun: [f64; 3]) -> [f32; 3] {
    let height = altitude(sun);
    let t = (height / SUNLIGHT_FULL_DEGREES).clamp(0.0, 1.0);
    let strength = (t * t * (3.0 - 2.0 * t)) as f32;
    // Exactly white, so that a high sun changes no bit of a picture.
    if height >= SUNLIGHT_ROWS[SUNLIGHT_ROWS.len() - 1].0 {
        return [strength; 3];
    }
    let colour = between(&SUNLIGHT_ROWS, height, |r| r.0, |r| r.1).map(|c| decode(c as f32));
    let scale = strength / luminance(colour) as f32;
    colour.map(|c| c * scale)
}

/// The moon's light, linear, as a factor on [`SUN_IRRADIANCE`] and, for the sky, on the sky's
/// light: half of the light the game's full moon gives an open place, measured in screenshots of
/// the game (stored colours times 0.45 0.45 0.685 against the same place by day), so that lamps
/// still stand out.
pub const MOONLIGHT: [f32; 3] = [0.078, 0.078, 0.194];

/// The altitude from which the moonlight has its full strength; it falls to nothing at 0.
const MOONLIGHT_FULL_DEGREES: f64 = 10.0;

/// What lights the world from one place in the sky.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lamp {
    /// Nothing is up that gives light.
    None = 0,
    /// The sun.
    Sun = 1,
    /// The moon.
    Moon = 2,
}

/// The light of the sky of the overworld for one place of the sun, see [`sky_light`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyLight {
    /// The unit vector towards the lamp in the sky: the sun, or the moon opposite it.
    pub towards: [f64; 3],
    /// Its colour, a factor on [`SUN_IRRADIANCE`].
    pub colour: [f32; 3],
    /// Which of the two it is, if any.
    pub lamp: Lamp,
    /// The sky as light, per channel: a factor on [`sky_k`] times [`sky_luminance`].
    pub sky: [f32; 3],
}

/// The light of the sky for the unit vector `sun`: by day the sun and a grey sky, with the sun
/// below the horizon the moon and a sky tinted by it.
pub fn sky_light(sun: [f64; 3]) -> SkyLight {
    let day = day_factor(sun[1]);
    if sun[1] >= 0.0 {
        return SkyLight {
            towards: sun,
            colour: sun_light(sun),
            lamp: Lamp::Sun,
            sky: [day; 3],
        };
    }
    let towards = sun.map(|c| -c);
    let t = (altitude(towards) / MOONLIGHT_FULL_DEGREES).clamp(0.0, 1.0);
    let fade = (t * t * (3.0 - 2.0 * t)) as f32;
    let colour = MOONLIGHT.map(|c| c * fade);
    SkyLight {
        towards,
        colour,
        lamp: if fade > 0.0 { Lamp::Moon } else { Lamp::None },
        sky: colour.map(|c| day + c),
    }
}

/// The sky as a camera ray or a mirrored ray sees it, for one place of the sun. Colours are sRGB
/// values of 0 to 1. The same numbers go to the GPU, see [`SeenSky::to_array`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeenSky {
    /// The colour at the horizon; then the cotangent of the elevation where it begins.
    horizon: [f32; 4],
    /// The colour at the zenith; then the strength of the stars.
    zenith: [f32; 4],
    /// The unit vector towards the sun; then the side of its picture over its distance.
    sun: [f32; 4],
    /// The way the pictures' columns run; then the factor on the sun's texels.
    across: [f32; 4],
    /// The way the rows of the sun's picture run (the moon's run the other way); then the side of
    /// the moon's picture over its distance.
    down: [f32; 4],
    /// Cosine and sine of the angle the stars have turned by; then the factor on the moon's
    /// texels, then the height of the clouds' under side.
    turn: [f32; 4],
    /// The cells along a cube face, the chance of a star in a cell at a face's middle, the least
    /// and most width of a star in radians.
    grid: [f32; 4],
    /// The least and most grey of a star; then [`ZENITH_COT`] and the sine of
    /// [`FADE_DEGREES`].
    rest: [f32; 4],
    /// The clouds' colour; then 1 when the clouds are shown.
    cloud: [f32; 4],
}

type F3 = [f32; 3];

fn dot(a: F3, b: F3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: F3, b: F3) -> F3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: F3) -> F3 {
    let l = dot(a, a).sqrt();
    a.map(|c| c / l)
}

fn xyz(v: [f32; 4]) -> F3 {
    [v[0], v[1], v[2]]
}

/// The hash the stars are made from; `sky_hash` in `light.wgsl`.
fn hash(v: u32) -> u32 {
    let mut h = v.wrapping_mul(0x9e37_79b1);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

impl SeenSky {
    /// The seen sky with the sun towards the unit vector `sun`.
    pub fn new(sun: [f64; 3]) -> SeenSky {
        let height = altitude(sun);
        let horizon = between(&SKY_ROWS, height, |r| r.0, |r| r.1).map(|c| c as f32);
        let zenith = between(&SKY_ROWS, height, |r| r.0, |r| r.2).map(|c| c as f32);
        let cloud = between(&SKY_ROWS, height, |r| r.0, |r| r.3).map(|c| c as f32);
        // `1 - sine of its altitude` of the sun and of the moon opposite it.
        let low = |y: f64| 1.0 - y.clamp(0.0, 1.0);
        let (sun_low, moon_low) = (low(sun[1]), low(-sun[1]));
        // Across: level, at right angles to the sun's compass direction, towards +z (south) or,
        // where that is level too, +x. Overhead it is the z axis.
        let flat = sun[0].hypot(sun[2]);
        let mut across = if flat < 1e-6 {
            [0.0, 0.0, 1.0]
        } else {
            [-sun[2] / flat, 0.0, sun[0] / flat]
        };
        if across[2] < -1e-9 || (across[2].abs() <= 1e-9 && across[0] < 0.0) {
            across = across.map(|c| -c);
        }
        let s = sun.map(|c| c as f32);
        let a = across.map(|c| c as f32);
        let down = unit(cross(s, a));
        // The sun goes round in the plane of x and y.
        let round = sun[0].hypot(sun[1]);
        let (cos, sin) = if round < 1e-6 {
            (1.0, 0.0)
        } else {
            (sun[0] / round, sun[1] / round)
        };
        let fade = ((height - STAR_FADE.0) / (STAR_FADE.1 - STAR_FADE.0)).clamp(0.0, 1.0);
        // The cube's faces, `cells` cells a side, weigh each cell by the solid angle it takes.
        let chance = STARS / (PI * f64::from(STAR_CELLS * STAR_CELLS));
        SeenSky {
            horizon: [horizon[0], horizon[1], horizon[2], HORIZON_COT],
            zenith: [zenith[0], zenith[1], zenith[2], fade as f32],
            sun: [s[0], s[1], s[2], (SUN_SIDE.0 + SUN_SIDE.1 * sun_low) as f32],
            across: [a[0], a[1], a[2], (1.0 + SUN_LOW_GLOW * sun_low) as f32],
            down: [
                down[0],
                down[1],
                down[2],
                (MOON_SIDE.0 + MOON_SIDE.1 * moon_low) as f32,
            ],
            turn: [cos as f32, sin as f32, MOON_GAIN, CLOUD_BASE as f32],
            grid: [
                STAR_CELLS as f32,
                chance as f32,
                STAR_WIDTH.0.to_radians(),
                STAR_WIDTH.1.to_radians(),
            ],
            rest: [
                STAR_GREY.0,
                STAR_GREY.1,
                ZENITH_COT,
                FADE_DEGREES.to_radians().sin(),
            ],
            cloud: [cloud[0], cloud[1], cloud[2], 0.0],
        }
    }

    /// With the clouds of the pictures shown or not; they are not at first.
    pub fn with_clouds(mut self, shown: bool) -> SeenSky {
        self.cloud[3] = f32::from(u8::from(shown));
        self
    }

    /// With the under side of the clouds at `height`; at first it is [`CLOUD_BASE`].
    pub fn at_height(mut self, height: f64) -> SeenSky {
        self.turn[3] = height as f32;
        self
    }

    /// The heights of the clouds' two sides.
    fn cloud_sides(&self) -> [f64; 2] {
        let base = f64::from(self.turn[3]);
        [base, base + CLOUD_THICKNESS]
    }

    /// The numbers in the order of `SeenSky` in `light.wgsl`.
    pub fn to_array(&self) -> [[f32; 4]; 9] {
        [
            self.horizon,
            self.zenith,
            self.sun,
            self.across,
            self.down,
            self.turn,
            self.grid,
            self.rest,
            self.cloud,
        ]
    }

    /// The linear light of the sky at the horizon and below it, with nothing standing in it: the
    /// colour of the fog.
    pub fn horizon_light(&self) -> [f32; 3] {
        xyz(self.horizon).map(|c| decode(c.min(1.0)))
    }

    /// The linear light seen from `origin` (block coordinates) towards the unit vector `dir`,
    /// with the `pictures` of [`sky_pictures`] (empty: none). `seen_sky` in `light.wgsl`.
    pub fn seen(&self, origin: [f64; 3], dir: [f32; 3], pictures: &[u32]) -> [f32; 3] {
        let mut colour = self.behind_clouds(dir, pictures).map(|c| c.min(1.0));
        // The clouds are mixed over the sky in display values.
        if let Some((far, shade)) = self.cloud(origin, dir, f64::INFINITY, pictures) {
            let cover = (CLOUD_COVER * far) as f32;
            colour =
                std::array::from_fn(|k| colour[k] * (1.0 - cover) + self.cloud[k] * shade * cover);
        }
        colour.map(decode)
    }

    /// The display values towards `dir` without the clouds, not yet held at 1.
    fn behind_clouds(&self, dir: [f32; 3], pictures: &[u32]) -> F3 {
        let head = |k: usize| pictures.get(k).copied().unwrap_or(0) as usize;
        let sun = xyz(self.sun);
        let (sun_at, moon_at) = (head(0), head(2));
        // Without the sun's picture it is a white disc of the size of its light.
        let cos_radius = SUN_RADIUS_DEGREES.to_radians().cos() as f32;
        if sun_at == 0 && sun[1] >= 0.0 && dot(dir, sun) >= cos_radius {
            return [1.0; 3];
        }
        let y = dir[1];
        let [_, _, zenith_cot, fade_sine] = self.rest;
        let t = if y > 0.0 {
            let cot = (1.0 - y * y).max(0.0).sqrt() / y;
            ((cot - zenith_cot) / (self.horizon[3] - zenith_cot)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mut colour: F3 =
            std::array::from_fn(|k| self.zenith[k] + (self.horizon[k] - self.zenith[k]) * t);
        // What stands in the sky fades out below the horizon.
        let low = (1.0 + y / fade_sine).clamp(0.0, 1.0);
        let fade = low * low * (3.0 - 2.0 * low);
        if fade > 0.0 {
            let down = xyz(self.down);
            let mut hidden = false;
            if sun_at != 0 {
                let picture = (pictures, sun_at, head(1));
                self.square(
                    dir,
                    sun,
                    down,
                    self.sun[3],
                    self.across[3] * fade,
                    picture,
                    &mut colour,
                );
            }
            if moon_at != 0 {
                let picture = (pictures, moon_at, head(3));
                let (moon, down) = (sun.map(|c| -c), down.map(|c| -c));
                hidden = self.square(
                    dir,
                    moon,
                    down,
                    self.down[3],
                    self.turn[2] * fade,
                    picture,
                    &mut colour,
                );
            }
            if self.zenith[3] > 0.0 && !hidden {
                let grey = self.zenith[3] * fade * self.star(dir);
                colour = colour.map(|c| c + grey);
            }
        }
        colour
    }

    /// The cloud a ray from `origin` along `dir` meets first, within `reach` blocks: the share of
    /// a near cloud's cover it has at its distance, and the factor on the clouds' colour of the
    /// side it is met on. A ray that starts within the layer passes the cell it starts in.
    /// `cloud_hit` in `light.wgsl`.
    fn cloud(
        &self,
        origin: [f64; 3],
        dir: [f32; 3],
        reach: f64,
        pictures: &[u32],
    ) -> Option<(f64, f32)> {
        if !self.has_clouds(pictures) {
            return None;
        }
        let d = dir.map(f64::from);
        let [base, top] = self.cloud_sides();
        // The part of the ray between the heights of the two sides.
        let (mut enter, mut leave) = if d[1] == 0.0 {
            if !(base..top).contains(&origin[1]) {
                return None;
            }
            (0.0, f64::INFINITY)
        } else {
            let [a, b] = [base, top].map(|h| (h - origin[1]) / d[1]);
            (a.min(b), a.max(b))
        };
        if leave <= 0.0 {
            return None;
        }
        let within = enter <= 0.0;
        enter = enter.max(0.0);
        let level = d[0].hypot(d[2]);
        leave = leave.min(reach);
        if level > 0.0 {
            leave = leave.min(CLOUD_FAR / level);
        }
        if enter > leave {
            return None;
        }
        // Along x and z: the cell, the way it goes, where the ray leaves it and how far apart
        // two borders lie on the ray.
        let flat = [0, 2].map(|a| (origin[a], d[a]));
        let mut cell = flat.map(|(o, d)| ((o + d * enter) / CLOUD_CELL).floor() as i64);
        let step: [i64; 2] = flat.map(|(_, d)| if d < 0.0 { -1 } else { 1 });
        let mut next: [f64; 2] = std::array::from_fn(|k| {
            let (o, d) = flat[k];
            if d == 0.0 {
                return f64::INFINITY;
            }
            ((cell[k] + i64::from(d > 0.0)) as f64 * CLOUD_CELL - o) / d
        });
        let delta = flat.map(|(_, d)| CLOUD_CELL / d.abs());
        let face = if d[1] > 0.0 { CLOUD_UNDER } else { CLOUD_OVER };
        let (mut t, mut shade, mut own) = (enter, face, within);
        loop {
            if !own && cloud_at(cell, pictures) {
                let far = (CLOUD_FAR - level * t) / (CLOUD_FAR - CLOUD_NEAR);
                return Some((far.clamp(0.0, 1.0), shade));
            }
            own = false;
            let k = usize::from(next[1] <= next[0]);
            t = next[k];
            // Ends: `t` grows by `delta` and `leave` is finite.
            if t > leave {
                return None;
            }
            cell[k] += step[k];
            next[k] += delta[k];
            shade = [CLOUD_SIDE_X, CLOUD_SIDE_Z][k];
        }
    }

    /// The cloud that covers what a ray from `origin` along `dir` meets `reach` blocks on: the
    /// share it covers and its light, linear. `cloud_before` in `light.wgsl`.
    pub(crate) fn cloud_before(
        &self,
        origin: [f64; 3],
        dir: [f32; 3],
        reach: f64,
        pictures: &[u32],
    ) -> Option<(f32, [f32; 3])> {
        let (far, shade) = self.cloud(origin, dir, reach, pictures)?;
        let light = std::array::from_fn(|k| decode(self.cloud[k] * shade));
        Some(((CLOUD_BEFORE * far) as f32, light))
    }

    /// Whether clouds are shown and have their picture.
    fn has_clouds(&self, pictures: &[u32]) -> bool {
        self.cloud[3] != 0.0 && pictures.get(4).is_some_and(|&first| first != 0)
    }

    /// The share of the sun's or the moon's light that gets past the clouds to `point` (block
    /// coordinates) from the unit vector `dir`: a cloud stands before it when the ray crosses
    /// one at the height of their under or their top side. `cloud_shadow` in `light.wgsl`.
    pub(crate) fn cloud_shadow(&self, point: [f64; 3], dir: [f64; 3], pictures: &[u32]) -> f32 {
        if !self.has_clouds(pictures) || dir[1] <= 0.0 {
            return 1.0;
        }
        let crosses = |height: f64| {
            if point[1] >= height {
                return false;
            }
            let t = (height - point[1]) / dir[1];
            let cell = [0, 2].map(|a| ((point[a] + dir[a] * t) / CLOUD_CELL).floor() as i64);
            cloud_at(cell, pictures)
        };
        let [base, top] = self.cloud_sides();
        if crosses(base) || crosses(top) {
            (1.0 - CLOUD_COVER) as f32
        } else {
            1.0
        }
    }

    /// Adds to `colour` the texel of a picture that stands towards `at`, a square facing the eye
    /// of side `side` at distance 1; true when `dir` meets its bright core.
    #[allow(clippy::too_many_arguments)]
    fn square(
        &self,
        dir: F3,
        at: F3,
        down: F3,
        side: f32,
        gain: f32,
        (words, first, width): (&[u32], usize, usize),
        colour: &mut F3,
    ) -> bool {
        let c = dot(dir, at);
        if c <= 0.0 {
            return false;
        }
        let p: F3 = std::array::from_fn(|k| dir[k] / c - at[k]);
        let u = dot(p, xyz(self.across)) / side;
        let v = dot(p, down) / side;
        if !(-0.5..0.5).contains(&u) || !(-0.5..0.5).contains(&v) {
            return false;
        }
        let texel = |s: f32| (((s + 0.5) * width as f32) as usize).min(width - 1);
        let word = words
            .get(first + texel(v) * width + texel(u))
            .copied()
            .unwrap_or(0);
        for (k, out) in colour.iter_mut().enumerate() {
            *out += ((word >> (8 * k)) & 255) as f32 / 255.0 * gain;
        }
        u.abs() < 0.125 && v.abs() < 0.125
    }

    /// The grey a star adds towards `dir`; 0 where there is none.
    fn star(&self, dir: F3) -> f32 {
        let [cos, sin, ..] = self.turn;
        // Turned back to where the stars are with the sun at angle 0.
        let d = [
            dir[0] * cos + dir[1] * sin,
            -dir[0] * sin + dir[1] * cos,
            dir[2],
        ];
        let a = d.map(f32::abs);
        let axis = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        let (a1, a2) = ((axis + 1) % 3, (axis + 2) % 3);
        let [cells, chance, narrow, wide] = self.grid;
        let step = 2.0 / cells;
        let cell = |v: f32| (((v + 1.0) / step) as u32).min(cells as u32 - 1);
        let (i, j) = (cell(d[a1] / a[axis]), cell(d[a2] / a[axis]));
        let face = 2 * axis as u32 + u32::from(d[axis] < 0.0);
        let key = (face * cells as u32 + i) * cells as u32 + j;
        let random = |k: u32| (hash(key * 8 + k) >> 8) as f32 / 16_777_216.0;
        let low = |i: u32| -1.0 + i as f32 * step;
        let (mu, mv) = (low(i) + 0.5 * step, low(j) + 0.5 * step);
        let stretch = 1.0 + mu * mu + mv * mv;
        if random(0) >= chance / (stretch * stretch.sqrt()) {
            return 0.0;
        }
        let width = narrow + (wide - narrow) * random(1);
        // The star stays inside its cell, however it is turned.
        let margin = wide * std::f32::consts::FRAC_1_SQRT_2 * stretch;
        let mut centre = [0.0; 3];
        centre[axis] = if d[axis] < 0.0 { -1.0 } else { 1.0 };
        centre[a1] = low(i) + margin + random(2) * (step - 2.0 * margin);
        centre[a2] = low(j) + margin + random(3) * (step - 2.0 * margin);
        let centre = unit(centre);
        let near = dot(d, centre);
        if near <= 0.0 {
            return 0.0;
        }
        let p: F3 = std::array::from_fn(|k| d[k] / near - centre[k]);
        let mut along = [0.0; 3];
        along[a1] = 1.0;
        let e1 = unit(cross(centre, along));
        let e2 = cross(centre, e1);
        let (s, c) = (random(4) * std::f32::consts::FRAC_PI_2).sin_cos();
        let (x, y) = (dot(p, e1), dot(p, e2));
        if (x * c + y * s).abs() < 0.5 * width && (y * c - x * s).abs() < 0.5 * width {
            self.rest[0] + (self.rest[1] - self.rest[0]) * random(5)
        } else {
            0.0
        }
    }
}

/// Whether the cell of column `x` and row `z` of the clouds, whose picture repeats, is a cloud;
/// `pictures` must have the clouds.
fn cloud_at([x, z]: [i64; 2], pictures: &[u32]) -> bool {
    let head = |k: usize| pictures.get(k).copied().unwrap_or(0) as usize;
    let (first, side) = (head(4), head(5));
    let [x, z] = [x, z].map(|c| c.rem_euclid(side as i64) as usize);
    let at = z * side + x;
    let word = pictures.get(first + at / 32).copied().unwrap_or(0);
    word >> (at % 32) & 1 != 0
}

/// The block of words of the sky's pictures, as the tracer and the shaders read it: a header of
/// where each picture begins and its side (both 0: not there), then the texels, one word each
/// (red, green, blue from the low byte). The clouds (words 4 and 5) have one bit per texel, set
/// where its alpha says cloud, from the low bit up. In the End the sun's place holds the sky's
/// pattern and the moon's the purple glow. A picture is its side and `side * side * 4` RGBA bytes,
/// rows from the top; one with another number of bytes is left out.
pub fn sky_pictures(
    sun: Option<(u32, &[u8])>,
    moon: Option<(u32, &[u8])>,
    clouds: Option<(u32, &[u8])>,
) -> Vec<u32> {
    let whole = |&(side, rgba): &(u32, &[u8])| {
        side != 0 && rgba.len() as u64 == u64::from(side) * u64::from(side) * 4
    };
    let mut words = vec![0; PICTURE_HEADER];
    for (k, picture) in [sun, moon].into_iter().enumerate() {
        let Some((side, rgba)) = picture.filter(whole) else {
            continue;
        };
        words[2 * k] = words.len() as u32;
        words[2 * k + 1] = side;
        let texels = rgba.as_chunks::<4>().0.iter();
        words.extend(texels.map(|&[r, g, b, _]| u32::from_le_bytes([r, g, b, 0])));
    }
    if let Some((side, rgba)) = clouds.filter(whole) {
        words[4] = words.len() as u32;
        words[5] = side;
        let texels = rgba.as_chunks::<4>().0.chunks(32);
        words.extend(texels.map(|bits| {
            let set =
                |word, (k, t): (usize, &[u8; 4])| word | u32::from(t[3] >= CLOUD_ALPHA_BORDER) << k;
            bits.iter().enumerate().fold(0, set)
        }));
    }
    words
}

/// The unit vector towards the sun at game time `ticks`: overhead at 6000 and underfoot at
/// 18000; it goes faster near the horizon than at those two, so that at 0 and 12000 it still
/// stands 12.4 degrees high, in the east and in the west.
pub fn sun_at_time(ticks: f64) -> [f64; 3] {
    // The part of a day since noon.
    let f = (ticks / 24000.0 - 0.25).rem_euclid(1.0);
    let g = 0.5 - 0.5 * (PI * f).cos();
    let from_overhead = TAU * (f + (g - f) / 3.0);
    // As an angle from the east.
    let phi = FRAC_PI_2 + from_overhead;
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
    fn a_cloud_cell_shades_the_line_to_the_sun() {
        // One cloud in a picture of 16 cells a side: column 3, row 5.
        let mut rgba = vec![0; 16 * 16 * 4];
        rgba[(5 * 16 + 3) * 4 + 3] = 255;
        let pictures = sky_pictures(None, None, Some((16, &rgba)));
        let sky = SeenSky::new([0.0, 1.0, 0.0]).with_clouds(true);
        // Half way up towards +x: a point moves as far in x as it climbs.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let lit =
            |x: f64, y: f64, z: f64| sky.cloud_shadow([x, y, z], [half, half, 0.0], &pictures);
        let shade = (1.0 - CLOUD_COVER) as f32;
        // The cell of x -208 to -192 and z -176 to -160 is the same as that one of the picture.
        // From y 1 it is met at the under side 191 blocks on in x, at the top side 195 on.
        for (x, want) in [
            (-403.1, 1.0),
            (-402.9, shade),
            (-383.1, shade),
            (-382.9, 1.0),
        ] {
            assert_eq!(lit(x, 1.0, -170.0), want, "x {x}");
        }
        for (z, want) in [
            (-176.1, 1.0),
            (-175.9, shade),
            (-160.1, shade),
            (-159.9, 1.0),
        ] {
            assert_eq!(lit(-390.0, 1.0, z), want, "z {z}");
        }
        // Between the two heights only the top side counts, and above it nothing.
        assert_eq!(lit(-210.1, 194.0, -170.0), 1.0);
        assert_eq!(lit(-209.9, 194.0, -170.0), shade);
        assert_eq!(lit(-200.0, 196.0, -170.0), 1.0);
        // No clouds shown, and no light from below.
        let off = sky.with_clouds(false);
        assert_eq!(
            off.cloud_shadow([-390.0, 1.0, -170.0], [half, half, 0.0], &pictures),
            1.0
        );
        assert_eq!(
            sky.cloud_shadow([-200.0, 200.0, -170.0], [0.0, -1.0, 0.0], &pictures),
            1.0
        );
    }

    #[test]
    fn the_end_shows_its_pattern_at_its_mean_and_the_glow_at_its_place() {
        // Made-up pictures: the pattern grey with the mean of the game's, the glow white.
        let pattern: Vec<u8> = (0..16)
            .flat_map(|i| {
                let v = 121 + 40 * (i % 2) - 20;
                [v, v, v, 255]
            })
            .collect();
        let white = [255; 64];
        let pictures = sky_pictures(Some((4, &pattern)), Some((4, &white)), None);
        let shown = |dir: [f64; 3], glow| {
            end_sky(dir.map(|c| c as f32), glow, &pictures)
                .map(|c| f64::from(crate::colour::srgb_encode(c)) * 255.0)
        };
        let towards = |yaw: f64, pitch: f64| {
            let camera = crate::Camera {
                eye: [0.0; 3],
                yaw,
                pitch,
                fov: 60.0,
                horizontal_fov: false,
                width: 1,
                height: 1,
                ortho: None,
                blur: 0.0,
                sharp: f64::INFINITY,
                panorama: false,
            };
            camera.forward()
        };
        // Over many directions away from the glow.
        let mut sum = [0.0; 3];
        let count = 40_000;
        for i in 0..count {
            let dir = towards(-60.0 + f64::from(i % 200) * 0.3, f64::from(i / 200) * 0.2);
            for (s, c) in sum.iter_mut().zip(shown(dir, true)) {
                *s += c / f64::from(count);
            }
        }
        for (got, want) in sum.iter().zip([10.45, 7.57, 11.42]) {
            assert!((got - want).abs() < 0.3, "{sum:?}");
        }
        for (a, b) in GLOW_AT.iter().zip(towards(155.0, -25.0)) {
            assert!((f64::from(*a) - b).abs() < 1e-6);
        }
        // The glow adds its share at its middle and 40 degrees lower, below the horizon.
        for pitch in [-25.0, 15.0] {
            let dir = towards(155.0, pitch);
            let added = shown(dir, true)[0] - shown(dir, false)[0];
            assert!(
                (added - f64::from(GLOW_GAIN) * 255.0).abs() < 1.0,
                "{pitch}: {added}"
            );
        }
    }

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
    fn nothing_jumps_between_the_rows() {
        let at = |degrees: f64| {
            let sun = sun_at_angles(90.0, degrees);
            (SeenSky::new(sun), sun_light(sun))
        };
        let mut last = at(-30.0);
        for i in -2999..=3000 {
            let next = at(f64::from(i) * 0.01);
            for k in 0..3 {
                for (a, b) in [
                    (last.0.horizon[k], next.0.horizon[k]),
                    (last.0.zenith[k], next.0.zenith[k]),
                    (last.1[k], next.1[k]),
                ] {
                    assert!((a - b).abs() < 0.01, "at {i}: {a} to {b}");
                }
            }
            last = next;
        }
        let at_4 = SeenSky::new(sun_at_angles(90.0, 4.56));
        for (c, v) in at_4.horizon.iter().zip([169.0, 71.0, 18.0]) {
            assert!((c * 255.0 - v).abs() < 0.01);
        }
    }

    #[test]
    fn sunlight_has_luminance_one() {
        for degrees in [5.0, 7.0, 10.0, 15.0, 20.0, 60.0] {
            let l = luminance(sun_light(sun_at_angles(90.0, degrees)));
            assert!((l - 1.0).abs() < 1e-5, "{degrees}: {l}");
        }
        assert_eq!(sun_light([0.0, 1.0, 0.0]), [1.0; 3]);
        assert_eq!(sun_light([1.0, 0.0, 0.0]), [0.0; 3]);
    }

    #[test]
    fn the_sky_lights_with_the_sun_by_day_and_the_moon_by_night() {
        let at = |ticks: f64| (sun_at_time(ticks), sky_light(sun_at_time(ticks)));
        for ticks in [6000.0, 12000.0] {
            let (sun, light) = at(ticks);
            assert_eq!(light.lamp, Lamp::Sun, "{ticks}");
            assert_eq!(light.towards, sun);
            assert_eq!(light.colour, sun_light(sun));
            assert_eq!(light.sky, [1.0; 3]);
        }
        assert_eq!(at(6000.0).1.colour, [1.0; 3]);
        // The sun is a little below the horizon, so the moon is low and not yet at full.
        let (sun, light) = at(13000.0);
        let up = altitude(light.towards);
        assert!(sun[1] < 0.0 && up > 0.0 && up < 10.0, "{up}");
        assert_eq!(light.lamp, Lamp::Moon);
        assert_eq!(light.towards, sun.map(|c| -c));
        let t = up / 10.0;
        let fade = (t * t * (3.0 - 2.0 * t)) as f32;
        for ((colour, sky), full) in light.colour.iter().zip(light.sky).zip(MOONLIGHT) {
            assert!((colour - full * fade).abs() < 1e-7);
            assert!((sky - day_factor(sun[1]) - full * fade).abs() < 1e-7);
        }
        // Midnight: the moon overhead at full.
        let (_, light) = at(18000.0);
        assert_eq!(light.lamp, Lamp::Moon);
        assert!((light.towards[1] - 1.0).abs() < 1e-9);
        assert_eq!(light.colour, MOONLIGHT);
        assert_eq!(light.sky, MOONLIGHT.map(|c| 0.005 + c));
    }

    #[test]
    fn the_sun_at_times_of_the_day() {
        for (ticks, altitude_of, east) in [
            (0.0, 12.43, true),
            (6000.0, 90.0, false),
            (12000.0, 12.43, false),
            (12500.0, 4.56, false),
            (18000.0, -90.0, false),
        ] {
            let sun = sun_at_time(ticks);
            assert!(
                (altitude(sun) - altitude_of).abs() < 0.05,
                "{ticks}: {sun:?}"
            );
            assert_eq!(sun[0] > 1e-9, east, "{ticks}");
            assert_eq!(sun[2], 0.0);
        }
        let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        assert!(close(sun_at_angles(0.0, 0.0), [0.0, 0.0, -1.0]));
        assert!(close(sun_at_angles(90.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(close(sun_at_angles(123.0, 90.0), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn the_zenith_colour_reaches_down_to_its_cotangent() {
        let sky = SeenSky::new(sun_at_angles(90.0, 4.56));
        let at = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            sky.seen([0.0; 3], [0.0, s, c], &[])
        };
        assert_eq!(at(90.0), at(64.0));
        assert_ne!(at(90.0), at(50.0));
    }

    #[test]
    fn a_sun_on_the_horizon_fades_out_below_it() {
        // Dim, so that the sum does not reach white.
        let rgba = [60u8, 60, 60, 255];
        let pictures = sky_pictures(Some((1, &rgba)), None, None);
        // A black sun, so that only what the white one adds is left.
        let black = sky_pictures(Some((1, &[0, 0, 0, 255])), None, None);
        let sky = SeenSky::new(sun_at_angles(90.0, 0.0));
        // The green the sun adds towards this elevation.
        let added = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            let dir = [c, s, 0.0];
            sky.seen([0.0; 3], dir, &pictures)[1] - sky.seen([0.0; 3], dir, &black)[1]
        };
        assert!(added(0.0) > 0.2);
        assert!(added(-3.0) > 0.0 && added(-3.0) < added(0.0));
        assert!(added(-0.01) > 0.99 * added(0.01));
        assert!(added(-6.5).abs() < 1e-6);
    }

    /// Where on the sky the red texel of a picture of 4 x 4 lies that is in column 3, row 0.
    fn marked(sun: [f64; 3], towards: [f32; 3]) -> [f32; 3] {
        let mut rgba = [0u8; 64];
        rgba[3 * 4] = 255;
        let pictures = sky_pictures(Some((4, &rgba)), None, None);
        let sky = SeenSky::new(sun);
        sky.seen([0.0; 3], unit(towards), &pictures)
    }

    #[test]
    fn the_pictures_lie_the_right_way() {
        // A sun 30 degrees up in the east: columns run to the south (+z), rows down. The marked
        // texel is at the top and to the south.
        let sun = sun_at_angles(90.0, 30.0);
        let [x, y, z] = sun.map(|c| c as f32);
        let side = SeenSky::new(sun).sun[3];
        let shift = 0.375 * side;
        // Up along the picture is (-sin 30, cos 30, 0).
        let at = |south: f32, up: f32| [x - 0.5 * up, y + 0.866_025 * up, z + south];
        let red = |dir| {
            let [r, g, _] = marked(sun, dir);
            r - g
        };
        assert!(red(at(shift, shift)) > 0.2);
        for other in [at(-shift, shift), at(shift, -shift), at(-shift, -shift)] {
            assert!(red(other) <= 0.0);
        }
        // Overhead: columns to the south, rows to the east (+x).
        let red = |dir| {
            let [r, g, _] = marked([0.0, 1.0, 0.0], dir);
            r - g
        };
        let shift = 0.375 * SeenSky::new([0.0, 1.0, 0.0]).sun[3];
        assert!(red([-shift, 1.0, shift]) > 0.2);
        for other in [
            [shift, 1.0, shift],
            [shift, 1.0, -shift],
            [-shift, 1.0, -shift],
        ] {
            assert!(red(other) <= 0.0);
        }
    }

    #[test]
    fn about_the_stars_asked_for_are_on_the_sky() {
        let sky = SeenSky::new([0.0, -1.0, 0.0]);
        // The share of directions that meet a star, times the sphere over a star's mean size.
        let n = 2_000_000;
        let mut met = 0u32;
        for i in 0..n {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let turn = i as f64 * 2.399_963_229_728_653;
            let r = (1.0 - y * y).sqrt();
            let dir = [(r * turn.cos()) as f32, y as f32, (r * turn.sin()) as f32];
            met += u32::from(sky.star(dir) > 0.0);
        }
        let (a, b) = (
            f64::from(STAR_WIDTH.0.to_radians()),
            f64::from(STAR_WIDTH.1.to_radians()),
        );
        let size = (a * a + a * b + b * b) / 3.0;
        let stars = f64::from(met) / n as f64 * 4.0 * PI / size;
        assert!((stars / STARS - 1.0).abs() < 0.1, "{stars}");
    }

    /// A picture of clouds of 4 x 4 cells with a cloud in column 1, row 2 only.
    fn one_cloud() -> Vec<u32> {
        let mut rgba = [1u8; 64];
        rgba[(2 * 4 + 1) * 4 + 3] = 255;
        sky_pictures(None, None, Some((4, &rgba)))
    }

    /// The cloud met from `origin` along `dir`: how much of the sky it covers, and its side.
    fn cover(sky: SeenSky, origin: [f64; 3], dir: [f32; 3], words: &[u32]) -> Option<(f32, f32)> {
        let met = sky.cloud(origin, dir, f64::INFINITY, words);
        met.map(|(far, shade)| ((CLOUD_COVER * far) as f32, shade))
    }

    /// The cloud met straight up from above block (`x`, `z`), with its picture.
    fn above(x: f64, z: f64) -> Option<(f32, f32)> {
        let sky = SeenSky::new([0.0, 1.0, 0.0]).with_clouds(true);
        cover(sky, [x, 0.0, z], [0.0, 1.0, 0.0], &one_cloud())
    }

    #[test]
    fn a_texel_stands_over_its_block_also_for_negative_places() {
        let met = Some((0.7, CLOUD_UNDER));
        // Column 1 is x 16 to 32, row 2 is z 32 to 48, repeated every 64 blocks.
        for (x, z) in [
            (16.5, 32.5),
            (31.5, 47.5),
            (80.5, -31.5),
            (-47.5, 96.5),
            (-33.5, -17.5),
        ] {
            assert_eq!(above(x, z), met, "{x} {z}");
        }
        for (x, z) in [
            (15.5, 32.5),
            (32.5, 32.5),
            (16.5, 31.5),
            (16.5, 48.5),
            (-16.5, -32.5),
        ] {
            assert_eq!(above(x, z), None, "{x} {z}");
        }
    }

    #[test]
    fn a_cloud_shows_the_side_it_is_met_on_and_fades_with_distance() {
        let sky = SeenSky::new([0.0, 1.0, 0.0]).with_clouds(true);
        let words = one_cloud();
        // The ray rises 4 blocks over 80, so it is in the layer long enough to reach the side.
        let met = |from: [f64; 3], towards: [f32; 3]| cover(sky, from, unit(towards), &words);
        let side = |from, towards| met(from, towards).map(|c| c.1);
        // Into column 1 from the west at x = 16, into row 2 from the north at z = 32.
        assert_eq!(
            side([4.0, 191.0, 40.0], [1.0, 0.1, 0.0]),
            Some(CLOUD_SIDE_X)
        );
        assert_eq!(
            side([24.0, 191.0, 20.0], [0.0, 0.1, 1.0]),
            Some(CLOUD_SIDE_Z)
        );
        // Level distances of 320, 615 and 896 blocks to under the cloud at x 24.
        let cover = |away: f64| {
            let up = (CLOUD_BASE / away) as f32;
            met([24.0 - away, 0.0, 40.0], [1.0, up, 0.0]).map(|c| c.0)
        };
        assert!((cover(320.0).unwrap() - 0.7).abs() < 1e-6);
        assert!((cover(615.0).unwrap() - 0.35).abs() < 0.01);
        assert_eq!(cover(896.0), None);
    }

    #[test]
    fn clouds_are_met_from_below_within_and_above() {
        let words = one_cloud();
        let sky = SeenSky::new([0.0, 1.0, 0.0]);
        let under = [24.0, 0.0, 40.0];
        let (up, down) = ([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]);
        assert_eq!(cover(sky, under, up, &words), None);
        let sky = sky.with_clouds(true);
        assert_eq!(cover(sky, under, up, &words), Some((0.7, CLOUD_UNDER)));
        assert_eq!(cover(sky, under, down, &words), None);
        let over = [24.0, 250.0, 40.0];
        assert_eq!(cover(sky, over, down, &words), Some((0.7, CLOUD_OVER)));
        assert_eq!(cover(sky, over, up, &words), None);
        // A ray that starts within the layer passes its own cell, and meets the next one.
        assert_eq!(cover(sky, [24.0, 193.0, 40.0], up, &words), None);
        // The next one is a repeat of the picture, 56 blocks on.
        assert_eq!(
            sky.cloud([24.0, 193.0, 40.0], [1.0, 0.0, 0.0], 50.0, &words),
            None
        );
        assert_eq!(
            cover(sky, [8.0, 193.0, 40.0], [1.0, 0.0, 0.0], &words),
            Some((0.7, CLOUD_SIDE_X))
        );
        // Only as far as what stops the ray.
        assert_eq!(sky.cloud(over, down, 50.0, &words), None);
        assert!(sky.cloud(over, down, 60.0, &words).is_some());
    }
}
