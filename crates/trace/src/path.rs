//! Path mode: diffuse surfaces lit by the sun and the sky, with shadows and bounced light.

use std::f64::consts::TAU;
use std::time::Instant;

use crate::colour::{Tone, srgb_encode, tone_map};
use crate::emitter::day_factor;
use crate::render::{Image, Pixel, Render, RenderStats, draw_with, fnv1a, in_pool, jitter, mix};
use crate::sky::{
    CLOUD_BASE, Lamp, SUN_IRRADIANCE, SUN_RADIUS_DEGREES, SeenSky, end_sky, sky_k, sky_luminance,
    sky_radiance,
};
use crate::walk::MAX_PARTIAL;
use crate::water::{WATER_DEEP, Wet, water_level};
use crate::{Camera, Hit, Place, Settings, Spot, Tracer, Unwatched, Watch};

/// How far (in blocks) a ray starts from the surface it leaves, along the surface normal.
pub(crate) const OFFSET: f64 = 1e-3;

/// What a path render adds to [`Settings`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathSettings {
    /// Bounces after the first hit (0 gives direct light only).
    pub depth: u32,
    /// The unit vector towards the sun.
    pub sun: [f64; 3],
    /// Exposure in stops: the output is the light times `2^exposure`.
    pub exposure: f32,
    /// How light above the display range is brought into it.
    pub tone: Tone,
    /// The distance in blocks from which on nothing but fog is seen; 0 for no fog.
    pub fog: f32,
    /// The clouds are drawn, whatever the camera's height: in the sky, in front of what is behind
    /// them and as shadows; never in parallel views.
    pub clouds: bool,
    /// The height of the clouds' under side; usually [`CLOUD_BASE`].
    pub cloud_height: f64,
    /// The dimension; the sun, the clouds and the seen sky count only in the overworld.
    pub place: Place,
    /// How strongly the light of the sun or the moon shows in the air, 0 (not at all) to 1.
    pub sunbeams: f32,
    /// The look Vibrant: its sky, light and water in the path shader, its mood in the finishing.
    /// Only a graphics card draws it.
    pub vibrant: bool,
}

impl Default for PathSettings {
    fn default() -> PathSettings {
        PathSettings {
            depth: 5,
            sun: crate::sun_at_time(6000.0),
            exposure: 0.0,
            tone: Tone::Shoulder,
            fog: 0.0,
            clouds: true,
            cloud_height: CLOUD_BASE,
            place: Place::Overworld,
            sunbeams: 0.0,
            vibrant: false,
        }
    }
}

/// The share of fog of a point `distance` blocks from the camera, with nothing but fog from `end`
/// blocks on (0: no fog). `fog_share` in `light.wgsl`.
fn fog_share(distance: f32, end: f32) -> f32 {
    if end <= 0.0 {
        return 0.0;
    }
    let s = ((distance - 0.2 * end) / (0.8 * end)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    a.map(|c| c / l)
}

/// Two unit vectors that with `n` (a unit vector) make a right-handed frame.
pub(crate) fn frame(n: V3) -> (V3, V3) {
    let sign = 1f64.copysign(n[2]);
    let a = -1.0 / (sign + n[2]);
    let b = n[0] * n[1] * a;
    (
        [1.0 + sign * n[0] * n[0] * a, sign * b, -sign * n[0]],
        [b, sign + n[1] * n[1] * a, -n[1]],
    )
}

/// Everything a sample needs, fixed for the render.
struct Light {
    depth: u32,
    /// Towards the sun, or the moon with the sun below the horizon, and two vectors across it.
    towards: V3,
    towards_t: V3,
    towards_b: V3,
    /// Cosine of the angular radius of the sun's disc and the moon's.
    cos_radius: f64,
    k: f32,
    /// What stands at `towards`; `None` has no term.
    lamp: Lamp,
    /// The factor on the plain sky as parallel rays see it: 1 by day, 0.005 at night.
    day: f32,
    /// The factor on the sky as light, per channel.
    sky: [f32; 3],
    /// The sky as camera rays and mirrored rays see it.
    seen: SeenSky,
    /// The colour of the sunlight or the moonlight.
    colour: [f32; 3],
    /// The distance of the full fog (0: none) and the linear light of the fog.
    fog: f32,
    fog_colour: [f32; 3],
    /// The dimension, for its even light.
    place: Place,
    /// The light at the surface of water.
    water: [f32; 3],
    /// Parallel rays see the plain sky.
    parallel: bool,
    /// [`PathSettings::sunbeams`].
    sunbeams: f32,
}

/// Two uniform values in [0, 1) for one use at one bounce of a sample; a pure function of its
/// inputs. `key` identifies the seed, the pixel and the sample.
pub(crate) fn random(key: u64, bounce: u32, usage: u32) -> (f64, f64) {
    let counter = (u64::from(bounce) << 8) | u64::from(usage);
    let h = mix(key ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let unit = |bits: u64| (bits & 0xff_ffff) as f64 / (1u64 << 24) as f64;
    (unit(h >> 40), unit(h >> 8))
}

/// Schlick's share of light a surface of index `ior` mirrors at `cos_i` to the normal.
fn schlick(ior: f64, cos_i: f64) -> f64 {
    let r0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
    r0 + (1.0 - r0) * (1.0 - cos_i).powi(5)
}

/// `d` mirrored in the plane of the unit normal `n`.
fn reflect(d: V3, n: V3) -> V3 {
    let k = 2.0 * dot(d, n);
    std::array::from_fn(|a| d[a] - k * n[a])
}

/// `d` bent by Snell's law going from air into a medium of index `ior`; `n` is the unit normal
/// facing the ray.
fn refract(d: V3, n: V3, ior: f64) -> V3 {
    let eta = 1.0 / ior;
    let cos_i = -dot(d, n);
    let k = eta * cos_i - (1.0 - eta * eta * (1.0 - cos_i * cos_i)).max(0.0).sqrt();
    unit(std::array::from_fn(|a| eta * d[a] + k * n[a]))
}

/// What a ray met, see [`first_stop`].
enum Stop {
    /// The ray left the scene, along this direction.
    Miss(V3),
    /// A surface stopped it: the hit, the origin and direction of the last segment (the hit
    /// distance counts from that origin) and the length of the whole way there.
    Hit(Hit, V3, V3, f64),
    /// A see-through surface mirrored it: the new origin, direction and the surface left, and the
    /// length of the way to it.
    Mirror(V3, V3, Spot, f64),
}

/// How much the air adds, per block of lit way at full strength and a phase of 1.
const BEAM_STRENGTH: f32 = 0.05;
/// The share of that which air under the open sky adds: beams show where there is a roof, and
/// the open is not veiled.
const OPEN: f32 = 0.05;
/// The way (in blocks) over which the air's own light is thinned to 1/e on its way to the camera,
/// so that the long ways of the open do not drown the picture while a short beam still shows.
/// The scene behind is not dimmed.
const BEAM_DEPTH: f64 = 12.0;
/// The farthest (in blocks) the air is looked at.
const BEAM_REACH: f64 = 256.0;
/// The share of the air's light that goes evenly to all sides; the rest goes mostly forward.
const BEAM_EVEN: f64 = 0.2;
/// How narrowly the rest goes forward (Henyey-Greenstein).
const BEAM_FORWARD: f64 = 0.5;

/// How much of the light the air sends to the camera when `cos` is the cosine between the camera
/// ray and the way to the sun; its mean over all directions is 1.
fn beam_phase(cos: f64) -> f64 {
    let g = BEAM_FORWARD;
    let forward = (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cos).powf(1.5);
    BEAM_EVEN + (1.0 - BEAM_EVEN) * forward
}

/// The light the air adds on the camera's way from `origin` along `dir`, `reach` blocks long, by
/// one shadow ray from the point of the way that `u` (0 to 1) says. A second ray from there,
/// straight up, says whether the point is under the open sky.
fn sunbeam(
    tracer: &Tracer<'_>,
    light: &Light,
    origin: V3,
    dir: V3,
    reach: f64,
    u: f64,
) -> [f32; 3] {
    // Parallel rays may start far outside the box; the way is then counted from where they enter.
    let start = if light.parallel {
        tracer.entry_distance(origin, dir)
    } else {
        0.0
    };
    let length = (reach - start).min(BEAM_REACH);
    let eye = origin.map(|c| c.floor() as i64);
    if length <= 0.0 || tracer.holds_water(eye) {
        return [0.0; 3];
    }
    // What the whole way counts for, and a point of it, near ones more often, as they count more.
    let share = 1.0 - (-length / BEAM_DEPTH).exp();
    let at = start - BEAM_DEPTH * (1.0 - u * share).ln();
    let point: V3 = std::array::from_fn(|a| origin[a] + dir[a] * at);
    let lit = tracer.transmittance(point, light.towards, None);
    if lit == [0.0; 3] {
        return [0.0; 3];
    }
    let past_clouds = if light.parallel {
        1.0
    } else {
        light
            .seen
            .cloud_shadow(point, light.towards, tracer.sky_pictures())
    };
    let phase = beam_phase(dot(dir, light.towards));
    let sky = tracer.transmittance(point, [0.0, 1.0, 0.0], None) != [0.0; 3];
    let open = if sky { OPEN } else { 1.0 };
    let w = BEAM_STRENGTH * light.sunbeams * (phase * BEAM_DEPTH * share) as f32 * past_clouds;
    let w = w * open;
    std::array::from_fn(|k| w * lit[k] * light.colour[k])
}

/// The first surface a ray stops at. A surface with coverage `c` below 1 stops it with chance
/// `c` (a draw of usage 16 plus the number of partial surfaces already crossed); otherwise the
/// ray goes on from there, ignoring that surface. After 16 crossings the next partial surface
/// stops it. On a part with an index of refraction the ray is first mirrored with the Fresnel
/// chance (a draw of usage 32 plus the crossings); a ray that goes on through water bends. `see`
/// is set when the ray met a partial surface or skipped a same-medium face. With `wet`, the water
/// the ray goes through from where it bends into it is added to it. `stain` is multiplied by
/// what each stained surface the ray goes on through changes of the light.
#[allow(clippy::too_many_arguments)]
fn first_stop(
    tracer: &Tracer<'_>,
    origin: V3,
    dir: V3,
    skip: Option<Spot>,
    (key, bounce): (u64, u32),
    see: &mut bool,
    mut wet: Option<&mut Wet>,
    stain: &mut [f32; 3],
) -> Stop {
    // The segment: where it starts, where it points and how far the ray has gone along it.
    let (mut base, mut dir, mut skip, mut travelled) = (origin, dir, skip, 0.0f64);
    let mut from = origin;
    let mut crossed = 0;
    // The length of the segments before the one in hand.
    let mut before = 0.0f64;
    // The normal of the water surface the segment in hand starts on, when it goes into water.
    let mut water: Option<V3> = None;
    // Adds the water of the segment from `base` along `dir`, at most `most` blocks of it.
    let close = |wet: &mut Option<&mut Wet>, water: Option<V3>, base: V3, dir: V3, most: f64| {
        if let (Some(wet), Some(n)) = (wet.as_deref_mut(), water) {
            wet.add(tracer.water_length(base, n, dir, most));
        }
    };
    loop {
        let (hit, skipped) = tracer.trace_counting(from, dir, skip);
        *see |= skipped > 0;
        let Some(mut hit) = hit else {
            close(&mut wet, water, base, dir, f64::INFINITY);
            return Stop::Miss(dir);
        };
        if hit.coverage < 1.0 {
            *see = true;
            let n: V3 = hit.normal.map(f64::from);
            let (b0, d0) = (base, dir);
            let at = |t: f64| -> V3 { std::array::from_fn(|a| b0[a] + d0[a] * t) };
            if hit.ior > 0.0 {
                let cos_i = (-dot(dir, n)).clamp(0.0, 1.0);
                if random(key, bounce, 32 + crossed).0 < schlick(f64::from(hit.ior), cos_i) {
                    let p = at(travelled + hit.t);
                    let point = std::array::from_fn(|a| p[a] + n[a] * OFFSET);
                    let way = before + travelled + hit.t;
                    close(&mut wet, water, base, dir, travelled + hit.t);
                    return Stop::Mirror(point, reflect(dir, n), hit.spot, way);
                }
            }
            if crossed < MAX_PARTIAL
                && random(key, bounce, 16 + crossed).0 >= f64::from(hit.coverage)
            {
                crossed += 1;
                if let Some(through) = hit.stain() {
                    for k in 0..3 {
                        stain[k] *= through[k] / (1.0 - hit.coverage);
                    }
                }
                travelled += hit.t;
                skip = Some(hit.spot);
                from = at(travelled);
                if hit.water && hit.ior > 0.0 {
                    // Into the water: a new segment from the hit point, bent.
                    close(&mut wet, water, base, dir, travelled);
                    water = Some(n);
                    if let Some(wet) = wet.as_deref_mut() {
                        let point = std::array::from_fn(|a| from[a] + n[a] * OFFSET);
                        wet.entry.get_or_insert((point, before + travelled));
                    }
                    base = from;
                    dir = refract(dir, n, f64::from(hit.ior));
                    before += travelled;
                    travelled = 0.0;
                }
                continue;
            }
        }
        hit.t += travelled;
        close(&mut wet, water, base, dir, hit.t);
        let way = before + hit.t;
        return Stop::Hit(hit, base, dir, way);
    }
}

/// The share of the even light a surface has whose bounce ray stopped `length` blocks on: less in
/// corners.
fn openness(length: f64) -> f32 {
    (0.1 + 0.9 * (length / 2.5).min(1.0)) as f32
}

/// The fog's light takes the share `f` of the path; all that is met later is dimmed by it.
fn add_fog(light: &Light, f: f32, throughput: &mut [f32; 3], sum: &mut [f32; 3]) {
    if f > 0.0 {
        for k in 0..3 {
            sum[k] += throughput[k] * light.fog_colour[k] * f;
            throughput[k] *= 1.0 - f;
        }
    }
}

/// The path takes the colour of the stained glass passed; none is left to take after it.
fn stain_path(throughput: &mut [f32; 3], stain: &mut [f32; 3]) {
    for (t, s) in throughput
        .iter_mut()
        .zip(std::mem::replace(stain, [1.0; 3]))
    {
        *t *= s;
    }
}

/// Takes the water of a segment into the path: its deep colour is seen when a ray upward from
/// where the path went into it leaves the box, so that water in a cave stays dark.
fn through_water(
    tracer: &Tracer<'_>,
    light: &Light,
    wet: Option<Wet>,
    (key, bounce): (u64, u32),
    throughput: &mut [f32; 3],
    sum: &mut [f32; 3],
) {
    let Some(wet) = wet else {
        return;
    };
    let Some((entry, _)) = wet.entry else {
        return;
    };
    // Cosine-weighted about straight up.
    let (u1, u2) = random(key, bounce, 48);
    let r = u1.sqrt();
    let (s, c) = (u2 * TAU).sin_cos();
    let up = [r * c, (1.0 - u1).max(0.0).sqrt(), r * s];
    if tracer.transmittance(entry, up, None) != [0.0; 3] {
        for k in 0..3 {
            sum[k] += throughput[k] * WATER_DEEP[k] * light.water[k] * wet.glow[k];
        }
    }
    for (t, w) in throughput.iter_mut().zip(wet.through) {
        *t *= w;
    }
}

/// Light arriving along one camera ray, in linear RGB, whether its first hit was a fallback and
/// whether the ray met a see-through surface.
fn radiance(
    tracer: &Tracer<'_>,
    light: &Light,
    camera: &Camera,
    px: f64,
    py: f64,
    key: u64,
) -> ([f32; 3], bool, bool) {
    let mut see = false;
    let (mut origin, mut dir) = camera.lens_ray(px, py, random(key, 0, 4));
    let mut skip: Option<Spot> = None;
    let mut throughput = [1f32; 3];
    let mut sum = [0f32; 3];
    let mut fallback = false;
    // True while the path has only been mirrored since the camera or a diffuse bounce.
    let mut specular = false;
    // The length of the way from the camera while no surface has scattered the path, mirrors and
    // see-through surfaces passed; `None` after that. In the Nether it counts from where the ray
    // enters the box, so that a box seen from outside is not lost in its fog.
    let mut way = Some(match light.place {
        Place::Nether { .. } => -tracer.entry_distance(origin, dir),
        Place::Overworld | Place::End { .. } => 0.0,
    });
    // The place, the point and the shading normal the last bounce ray left from, when aimed rays
    // are on.
    let mut from: Option<(usize, V3, V3)> = None;
    // The even light of the first surface that scatters, waiting for the length of its bounce ray.
    let mut even: Option<[f32; 3]> = None;
    let aims = tracer.aims();
    // The colour of the stained glass passed since the last surface that scattered.
    let mut stain = [1f32; 3];
    for bounce in 0..=light.depth {
        // Only the camera ray (bounce 0) counts for the see-through statistic.
        let mut seen = false;
        // Water darkens only the camera's direct way.
        let mut wet = way.is_some().then(Wet::default);
        let found = first_stop(
            tracer,
            origin,
            dir,
            skip,
            (key, bounce),
            &mut seen,
            wet.as_mut(),
            &mut stain,
        );
        see |= seen && bounce == 0;
        if let Some(term) = even.take() {
            let w = match found {
                Stop::Hit(_, _, _, length) | Stop::Mirror(_, _, _, length) => openness(length),
                Stop::Miss(_) => 1.0,
            };
            for k in 0..3 {
                sum[k] += term[k] * w;
            }
        }
        // A cloud on the camera's direct way covers what is behind it, at its own distance: before
        // the fog and the water of what it covers. Against the sky it is part of the sky.
        let reach = match wet.as_ref().and_then(|w| w.entry) {
            Some((_, to_water)) => Some(to_water),
            None => match found {
                Stop::Hit(_, _, _, length) | Stop::Mirror(_, _, _, length) => Some(length),
                Stop::Miss(_) => None,
            },
        };
        if bounce == 0 && light.sunbeams > 0.0 && light.lamp != Lamp::None {
            let u = random(key, 0, 5).0;
            let reach = reach.unwrap_or(f64::INFINITY);
            let beam = sunbeam(tracer, light, origin, dir, reach, u);
            for k in 0..3 {
                sum[k] += beam[k];
            }
        }
        if way.is_some()
            && !light.parallel
            && let Some(reach) = reach
            && let Some((cover, colour)) =
                light
                    .seen
                    .cloud_before(origin, dir.map(|c| c as f32), reach, tracer.sky_pictures())
        {
            for k in 0..3 {
                sum[k] += throughput[k] * colour[k] * cover;
                throughput[k] *= 1.0 - cover;
            }
        }
        let mut first = false;
        let (hit, seg_origin, seg_dir) = match found {
            Stop::Hit(hit, o, d, length) => {
                // The first surface that scatters: what it and all behind it give is dimmed, and
                // the fog's light stands for the rest.
                if let Some(way) = way.take() {
                    first = true;
                    let f = fog_share((way + length) as f32, light.fog);
                    add_fog(light, f, &mut throughput, &mut sum);
                }
                // After the fog, which is as grey behind the glass as beside it.
                stain_path(&mut throughput, &mut stain);
                let at = (key, bounce);
                through_water(tracer, light, wet, at, &mut throughput, &mut sum);
                (hit, o, d)
            }
            Stop::Mirror(point, mirrored, spot, length) => {
                let at = (key, bounce);
                through_water(tracer, light, wet, at, &mut throughput, &mut sum);
                way = way.map(|w| w + length);
                // A white mirror: no light is gathered here, the path just turns.
                origin = point;
                dir = mirrored;
                skip = Some(spot);
                specular = true;
                from = None;
                continue;
            }
            Stop::Miss(dir) => {
                // Water with nothing behind it is as far as its surface.
                if let Some(way) = way
                    && let Some((_, to_water)) = wet.as_ref().and_then(|w| w.entry)
                {
                    let f = fog_share((way + to_water) as f32, light.fog);
                    add_fog(light, f, &mut throughput, &mut sum);
                }
                stain_path(&mut throughput, &mut stain);
                let at = (key, bounce);
                through_water(tracer, light, wet, at, &mut throughput, &mut sum);
                if bounce == 0 || specular {
                    // The sky as seen; a mirrored ray sees the same as a camera ray. Parallel
                    // rays see the plain sky and the sun's disc, white (the output clamps it).
                    let seen = if let Place::End { glow } = light.place
                        && !light.parallel
                    {
                        end_sky(dir.map(|c| c as f32), glow, tracer.sky_pictures())
                    } else if let Some(plain) = light.place.plain_sky() {
                        plain
                    } else if !light.parallel {
                        light
                            .seen
                            .seen(origin, dir.map(|c| c as f32), tracer.sky_pictures())
                    } else if light.lamp == Lamp::Sun && dot(dir, light.towards) >= light.cos_radius
                    {
                        [1.0; 3]
                    } else {
                        sky_radiance(dir[1]).map(|c| c * light.day)
                    };
                    // At the camera ray `sum` is 0 and `throughput` 1 but for water.
                    for k in 0..3 {
                        sum[k] += throughput[k] * seen[k];
                    }
                } else {
                    // Light from the sky has the plain sky's luminance: grey by day, tinted by
                    // the moon at night.
                    let s = light.k * sky_luminance(dir[1]);
                    for k in 0..3 {
                        sum[k] += throughput[k] * (s * light.sky[k]);
                    }
                }
                break;
            }
        };
        if bounce == 0 {
            fallback = hit.fallback;
        }
        if hit.emits {
            // Seen: the texel as it is, nothing else. Cast: what a bounce ray from a surface
            // receives from this texel.
            if bounce == 0 {
                for k in 0..3 {
                    sum[k] += throughput[k] * hit.albedo[k];
                }
            } else {
                // Weighted against the aimed ray from the last hit, which can reach the same
                // point (the weights of the two sum to 1).
                let mut w = 1.0;
                if let Some((place, from_point, from_shade)) = from {
                    let cos_e = -dot(hit.normal.map(f64::from), seg_dir);
                    let cell = hit.spot.cell;
                    let p_a = tracer.aim_density(from_point, place, from_shade, cell, hit.t, cos_e);
                    let p_b = dot(from_shade, seg_dir).max(0.0) / std::f64::consts::PI;
                    if p_a > 0.0 {
                        w = p_b / (p_a + p_b);
                    }
                }
                for k in 0..3 {
                    sum[k] += throughput[k] * hit.cast * w as f32;
                }
            }
            break;
        }
        let n: V3 = hit.normal.map(f64::from);
        let shade: V3 = hit.shade_normal.map(f64::from);
        let up_plant = hit.shade_normal != hit.normal;
        let skip_here = up_plant.then_some(hit.spot);
        let point: V3 = std::array::from_fn(|a| seg_origin[a] + seg_dir[a] * hit.t + n[a] * OFFSET);
        if first && let Some(f) = light.place.even_light(hit.shade_normal) {
            even = Some(std::array::from_fn(|k| {
                throughput[k] * hit.albedo[k] * f[k]
            }));
        }

        // The sun or the moon: one shadow ray to a point of the disc, uniform in solid angle.
        if light.lamp != Lamp::None && dot(shade, light.towards) > 0.0 {
            let (u1, u2) = random(key, bounce, 0);
            let cos_t = 1.0 - u1 * (1.0 - light.cos_radius);
            let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
            let (s, c) = (u2 * TAU).sin_cos();
            let l: V3 = std::array::from_fn(|a| {
                light.towards[a] * cos_t + (light.towards_t[a] * c + light.towards_b[a] * s) * sin_t
            });
            let cos_l = dot(shade, l);
            let lit = if cos_l > 0.0 {
                // No shadows of clouds in parallel views.
                let past_clouds = if light.parallel {
                    1.0
                } else {
                    light.seen.cloud_shadow(point, l, tracer.sky_pictures())
                };
                tracer
                    .transmittance(point, l, skip_here)
                    .map(|t| t * past_clouds)
            } else {
                [0.0; 3]
            };
            if lit != [0.0; 3] {
                let w = (SUN_IRRADIANCE / std::f64::consts::PI * cos_l) as f32;
                for k in 0..3 {
                    sum[k] += throughput[k] * hit.albedo[k] * (w * lit[k]) * light.colour[k];
                }
            }
        }
        if bounce == light.depth {
            break;
        }
        if aims {
            // One ray at a nearby emitter; it takes the place of the bounce ray's chance of
            // meeting one, so it is not sent where no bounce ray follows.
            let place = tracer.place_of(point, shade);
            from = Some((place, point, shade));
            let (c1, c2) = random(key, bounce, 2);
            let (c3, c4) = random(key, bounce, 3);
            let w = tracer.aim(point, place, shade, skip_here, [c1, c2, c3, c4]);
            let w = w.map(|w| w as f32);
            if w != [0.0; 3] {
                for k in 0..3 {
                    sum[k] += throughput[k] * hit.albedo[k] * w[k];
                }
            }
        }
        for (t, a) in throughput.iter_mut().zip(hit.albedo) {
            *t *= a;
        }
        // A cosine-weighted bounce about the shading normal.
        let (u1, u2) = random(key, bounce, 1);
        let r = u1.sqrt();
        let (s, c) = (u2 * TAU).sin_cos();
        let (t, b) = frame(shade);
        let z = (1.0 - u1).max(0.0).sqrt();
        dir = std::array::from_fn(|a| t[a] * r * c + b[a] * r * s + shade[a] * z);
        origin = point;
        skip = skip_here;
        specular = false;
    }
    // No bounce ray followed, so nothing says how open the place is.
    if let Some(term) = even {
        for k in 0..3 {
            sum[k] += term[k];
        }
    }
    (sum, fallback, see)
}

/// Renders `camera`'s view lit by the sun and the sky; see [`PathSettings`].
///
/// Each sample is a path of at most `depth + 1` rays with a shadow ray at every hit. All samples of
/// a pixel are taken in order by one thread and every random number is a function of the seed,
/// the pixel, the sample and the bounce, so the image is the same for any thread count.
pub fn render_path(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    path: &PathSettings,
) -> Result<Render, String> {
    render_path_watched(tracer, camera, settings, path, &Unwatched)?
        .ok_or_else(|| "the render was cancelled".to_string())
}

/// Like [`render_path`], reporting to `watch`; `None` when it cancelled the render.
pub fn render_path_watched(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    path: &PathSettings,
    watch: &dyn Watch,
) -> Result<Option<Render>, String> {
    camera.validate()?;
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let len = dot(path.sun, path.sun).sqrt();
    if !(len.is_finite() && len > 0.0)
        || !path.exposure.is_finite()
        || !path.fog.is_finite()
        || !(0.0..=1.0).contains(&path.sunbeams)
    {
        return Err(
            "the sun direction, the exposure and the fog must be finite, sunbeams 0 to 1"
                .to_string(),
        );
    }
    let sun = unit(path.sun);
    let from_sky = path.place.sky_light(sun);
    let plain = path.place.plain_sky();
    let (towards_t, towards_b) = frame(from_sky.towards);
    let light = Light {
        depth: path.depth,
        towards: from_sky.towards,
        towards_t,
        towards_b,
        cos_radius: SUN_RADIUS_DEGREES.to_radians().cos(),
        k: sky_k(),
        lamp: from_sky.lamp,
        day: day_factor(sun[1]),
        sky: from_sky.sky,
        seen: SeenSky::new(sun)
            .with_clouds(path.clouds)
            .at_height(path.cloud_height),
        colour: from_sky.colour,
        fog: path.fog,
        fog_colour: plain.unwrap_or_else(|| SeenSky::new(sun).horizon_light()),
        place: path.place,
        water: water_level(path.place, sun),
        parallel: camera.ortho.is_some(),
        sunbeams: path.sunbeams,
    };
    let gain = path.exposure.exp2();
    // The lamp lists of the aimed rays are made here, with all cores, before the threads of the
    // render ask for them.
    if tracer.aims() {
        tracer.reach();
    }
    let started = Instant::now();
    let out = in_pool(settings.threads, || {
        draw_with(camera, settings.samples, watch, |x, y| {
            pixel(tracer, &light, camera, settings, x, y, (gain, path.tone))
        })
    })?;
    let Some(out) = out else {
        return Ok(None);
    };
    let render_time = started.elapsed();
    let samples = u64::from(camera.width) * u64::from(camera.height) * u64::from(settings.samples);
    let stats = RenderStats {
        width: camera.width,
        height: camera.height,
        samples: settings.samples,
        render_time,
        samples_per_second: samples as f64 / render_time.as_secs_f64().max(1e-9),
        magenta_pixels: out.magenta,
        clipped_pixels: out.clipped,
        see_through_pixels: out.see_through,
        checksum: fnv1a(&out.image.rgb),
    };
    Ok(Some(Render {
        image: out.image,
        rgb16: out.rgb16,
        linear: out.linear,
        stats,
    }))
}

/// One pixel: sample 0 through the centre, the others jittered; averaged in linear light.
fn pixel(
    tracer: &Tracer<'_>,
    light: &Light,
    camera: &Camera,
    settings: &Settings,
    x: u32,
    y: u32,
    (gain, tone): (f32, Tone),
) -> Pixel {
    let index = u64::from(y) * u64::from(camera.width) + u64::from(x);
    let base = mix(mix(settings.seed) ^ index);
    let mut sum = [0f32; 3];
    let mut fallback = false;
    let mut see_through = false;
    for s in 0..settings.samples {
        let (px, py) = if s == 0 {
            (f64::from(x) + 0.5, f64::from(y) + 0.5)
        } else {
            let (jx, jy) = jitter(settings.seed, x, y, s);
            (f64::from(x) + jx, f64::from(y) + jy)
        };
        let key = mix(base ^ u64::from(s));
        let (c, f, st) = radiance(tracer, light, camera, px, py, key);
        if s == 0 {
            fallback = f;
            see_through = st;
        }
        for k in 0..3 {
            sum[k] += c[k];
        }
    }
    let (rgb, rgb16, linear, clipped) = finish_pixel(sum, settings.samples, gain, tone, false);
    Pixel {
        rgb,
        rgb16,
        linear,
        fallback,
        clipped,
        see_through,
    }
}

/// One finished pixel of a path render: its 8-bit and 16-bit sRGB values, its linear light
/// and whether any channel reached 1 before the tone curve.
type Finished = ([u8; 3], [u16; 3], [f32; 3], bool);

/// Turns the sum of `samples` linear samples into the outputs of a pixel, with the exposure
/// `gain` (a factor) and the tone curve.
fn finish_pixel(sum: [f32; 3], samples: u32, gain: f32, tone: Tone, vibrant: bool) -> Finished {
    let n = samples as f32;
    let linear = sum.map(|v| v / n);
    // Scaled as before the tone curve existed, so `Tone::None` keeps its bytes.
    let scale = sample_scale(gain, samples);
    let v = sum.map(|s| s * scale);
    // Rounded values: the 8-bit and the 16-bit output come from the same tone-mapped number.
    let mut encoded = v.map(|v| srgb_encode(tone_map(v, tone)));
    if vibrant {
        encoded = crate::vibrant::grade(encoded);
    }
    (
        encoded.map(|c| (c * 255.0).round() as u8),
        encoded.map(|c| (c * 65535.0).round() as u16),
        linear,
        v.iter().any(|&c| c >= 1.0),
    )
}

/// The factor that brings the sum of `samples` samples to the value the tone curve takes, with the
/// exposure `gain` (a factor).
pub fn sample_scale(gain: f32, samples: u32) -> f32 {
    gain / samples as f32
}

/// The 8-bit value of a channel as steps: entry `i` is the smallest `sum * sample_scale(..)` that
/// finishes to at least the byte `i + 1`, so the byte of a value is the number of entries at or
/// below it. Infinity where no finite value reaches the byte.
pub fn byte_steps(tone: Tone) -> [f32; 255] {
    // With one sample and no gain the scaled value is the sum itself.
    let byte = |bits: u32| finish_pixel([f32::from_bits(bits); 3], 1, 1.0, tone, false).0[0];
    std::array::from_fn(|i| {
        // Bisection over the bit patterns, which are in the order of the values from 0 up.
        let (mut low, mut high) = (0, f32::INFINITY.to_bits());
        while low < high {
            let mid = low + (high - low) / 2;
            if usize::from(byte(mid)) > i {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        f32::from_bits(low)
    })
}

/// The outputs of a path render finished from per-pixel sums, see [`finish_path`].
#[derive(Debug, Clone, PartialEq)]
pub struct PathOutput {
    /// The 8-bit picture.
    pub image: Image,
    /// The 16-bit sRGB values, `width * height * 3`.
    pub rgb16: Vec<u16>,
    /// The linear light per pixel before exposure and tone curve, `width * height * 3`.
    pub linear: Vec<f32>,
    /// Pixels with any channel at or above 1 before the tone curve.
    pub clipped: u64,
}

/// Finishes a path render the way [`render_path`] does: `sums` holds `width * height * 3` sums of
/// `samples` linear samples per pixel; the exposure and tone of `path` are applied.
pub fn finish_path(
    width: u32,
    height: u32,
    sums: &[f32],
    samples: u32,
    path: &PathSettings,
) -> Result<PathOutput, String> {
    let n = width as usize * height as usize;
    if sums.len() != n * 3 {
        return Err("the sum buffer does not match the size".to_string());
    }
    if samples == 0 || !path.exposure.is_finite() {
        return Err("samples must be at least 1 and the exposure finite".to_string());
    }
    let gain = path.exposure.exp2();
    let mut out = PathOutput {
        image: Image {
            width,
            height,
            rgb: Vec::with_capacity(n * 3),
        },
        rgb16: Vec::with_capacity(n * 3),
        linear: Vec::with_capacity(n * 3),
        clipped: 0,
    };
    for s in sums.as_chunks::<3>().0 {
        let (rgb, rgb16, linear, clipped) =
            finish_pixel(*s, samples, gain, path.tone, path.vibrant);
        out.image.rgb.extend(rgb);
        out.rgb16.extend(rgb16);
        out.linear.extend(linear);
        out.clipped += u64::from(clipped);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The formulas `pixel` used before `finish_pixel` existed.
    fn old_pixel(sum: [f32; 3], samples: u32, gain: f32, tone: Tone) -> Finished {
        let n = samples as f32;
        let linear = sum.map(|v| v / n);
        let scale = gain / n;
        let v = sum.map(|s| s * scale);
        let encoded = v.map(|v| srgb_encode(tone_map(v, tone)));
        (
            encoded.map(|c| (c * 255.0).round() as u8),
            encoded.map(|c| (c * 65535.0).round() as u16),
            linear,
            v.iter().any(|&c| c >= 1.0),
        )
    }

    #[test]
    fn finishing_reproduces_the_pixel_bytes() {
        let samples = 7;
        let mut sums = Vec::new();
        for i in 0..400 {
            let v = i as f32 * 0.037;
            sums.extend([v, v * 0.6 + 0.01, (v * 1.7) % 9.0]);
        }
        for tone in [Tone::Shoulder, Tone::None] {
            for exposure in [0.0f32, 1.5, -2.0] {
                let path = PathSettings {
                    tone,
                    exposure,
                    ..PathSettings::default()
                };
                let out = finish_path(400, 1, &sums, samples, &path).unwrap();
                let mut clipped = 0;
                for (p, s) in sums.as_chunks::<3>().0.iter().enumerate() {
                    let (rgb, rgb16, linear, c) = old_pixel(*s, samples, exposure.exp2(), tone);
                    assert_eq!(out.image.rgb[p * 3..p * 3 + 3], rgb);
                    assert_eq!(out.rgb16[p * 3..p * 3 + 3], rgb16);
                    assert_eq!(out.linear[p * 3..p * 3 + 3], linear);
                    clipped += u64::from(c);
                }
                assert_eq!(out.clipped, clipped);
            }
        }
        assert!(finish_path(2, 1, &sums, samples, &PathSettings::default()).is_err());
    }

    #[test]
    fn the_byte_steps_give_the_bytes_of_finish_path() {
        // The 8-bit values of the sums `v` of one sample each.
        let bytes = |v: &[f32], tone| {
            let path = PathSettings {
                tone,
                ..PathSettings::default()
            };
            let sums: Vec<f32> = v.iter().flat_map(|&v| [v; 3]).collect();
            let out = finish_path(v.len() as u32, 1, &sums, 1, &path).unwrap();
            out.image.rgb.into_iter().step_by(3).collect::<Vec<u8>>()
        };
        for tone in [Tone::Shoulder, Tone::None] {
            let steps = byte_steps(tone);
            for (i, &step) in steps.iter().enumerate() {
                assert!(step > 0.0 && step.is_finite(), "{tone:?} {i}: {step}");
                let below = f32::from_bits(step.to_bits() - 1);
                let got = bytes(&[below, step], tone);
                assert_eq!(usize::from(got[0]), i, "{tone:?} below step {i}");
                assert_eq!(usize::from(got[1]), i + 1, "{tone:?} at step {i}");
            }
            // Spread evenly over 0 to 4, and over the bit patterns up to infinity.
            let top = u64::from(f32::INFINITY.to_bits());
            let values: Vec<f32> = (0..200_000u32)
                .map(|i| i as f32 * 2e-5)
                .chain((0..=200_000u64).map(|i| f32::from_bits((top * i / 200_000) as u32)))
                .collect();
            for (&v, byte) in values.iter().zip(bytes(&values, tone)) {
                let count = steps.iter().filter(|&&s| s <= v).count();
                assert_eq!(count, usize::from(byte), "{tone:?} {v}");
            }
        }
    }

    #[test]
    fn schlick_values() {
        assert!((schlick(1.33, 1.0) - 0.0201).abs() < 1e-4);
        assert!((schlick(1.5, 1.0) - 0.04).abs() < 1e-6);
        let r = schlick(1.5, 80f64.to_radians().cos());
        assert!((r - 0.39).abs() < 0.02, "{r}");
    }

    #[test]
    fn reflected_and_refracted_directions_on_a_flat_top() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let d = [s, -s, 0.0];
        let n = [0.0, 1.0, 0.0];
        let r = reflect(d, n);
        assert!((r[0] - s).abs() < 1e-12 && (r[1] - s).abs() < 1e-12 && r[2].abs() < 1e-12);
        let t = refract(d, n, 1.33);
        // The angle from straight down.
        let angle = (-t[1]).acos().to_degrees();
        assert!((angle - 32.1).abs() < 0.1, "{angle}");
        assert!(t[0] > 0.0 && t[2].abs() < 1e-12);
        assert!((dot(t, t) - 1.0).abs() < 1e-12);
    }
}
