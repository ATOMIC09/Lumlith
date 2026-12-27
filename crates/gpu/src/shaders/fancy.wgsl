// The game's own light: no sun or cloud shadows, one brightness per side, soft dark corners and
// lamp light that fades from block to block, by the two light levels of every cell. All of it is
// counted in display values: colour = texel x side x light. The walk is in `walk.wgsl`, the sky in
// `light.wgsl` and the way of a ray in `ray.wgsl`, placed before this file with a scene file and the
// file that looks up the levels of that kind of scene (`fancy_box.wgsl`, `fancy_region.wgsl`):
// `cell_flags`, `cell_levels` and `under_ceiling`.

// The numbers of the look, filled by `fancy.rs`.
struct FancyU {
    // The brightness of a side that looks up, north or south, west or east, and down.
    side: vec4<f32>,
    // The sky's colour at this time of day, then the game's brightness, 0 to 1.
    sky: vec4<f32>,
    // The factor of the lamps and the openness of a cell that darkens corners; the rest is unused.
    numbers: vec4<f32>,
    // For a box, where the top grid and the pool of the levels begin in `levels` and the byte of
    // open air outside it; for regions, `top_at` is where the flags of the scene ids begin and the
    // two others are not used. Then 1 to write the facts instead of the light.
    top_at: u32,
    pool_at: u32,
    outside: u32,
    facts: u32,
}

// The levels of every cell and a word per scene id with what the model does to light (bit 0
// nothing gets in, bit 1 darkens corners), as the scene's file says.
@group(0) @binding(10) var<storage, read> levels: array<u32>;
@group(0) @binding(11) var<uniform> fancy: FancyU;

const SOLID_CELL: u32 = 1u;
const DARK_CELL: u32 = 2u;

// What the facts say of the surface last lit: texel and side, the levels and the openness.
var<private> g_texel: vec3<f32>;
var<private> g_side: f32;
var<private> g_levels: vec2<f32>;
var<private> g_open: f32;
// Set when the ray went through water, and the record of its first full-coverage surface.
var<private> g_wet: bool;
var<private> g_record: array<f32, 8>;
// Set when the ray met a surface: it is not the sky alone.
var<private> g_met: bool;

// The share of a light level of the brightest, `fancy_curve`.
fn curve(level: f32) -> f32 {
    let f = level / 15.0;
    return f / (4.0 - 3.0 * f);
}

// The game's brightness setting on a light, `fancy_shown`.
fn shown(sum: vec3<f32>) -> vec3<f32> {
    let x = clamp(sum * 0.96 + vec3<f32>(0.03), vec3<f32>(0.0), vec3<f32>(1.0));
    let rest = (vec3<f32>(1.0) - x) * (vec3<f32>(1.0) - x);
    let y = mix(x, vec3<f32>(1.0) - rest * rest, fancy.sky.w);
    return clamp(y * 0.96 + vec3<f32>(0.03), vec3<f32>(0.0), vec3<f32>(1.0));
}

// The light of a surface with the sky and block levels `l`, the normal `n` and the brightness
// `side`. In the Nether and the End an ambient light stands for the sky's, `fancy_even_ambient`.
fn light_of_levels(l: vec2<f32>, n: vec3<f32>, side: f32) -> vec3<f32> {
    var ambient = curve(l.x) * fancy.sky.xyz;
    if light.plain.w != 0.0 {
        let wanted = encode(even_light(n)) / side;
        let y = clamp((wanted - vec3<f32>(0.03)) / 0.96, vec3<f32>(0.0), vec3<f32>(1.0));
        ambient = (vec3<f32>(1.0) - sqrt(sqrt(vec3<f32>(1.0) - y)) - vec3<f32>(0.03)) / 0.96;
    }
    let h = fancy.numbers.x * curve(l.y) + 0.008 * min(l.y, 1.0);
    let lamps = h * vec3<f32>(1.0, (h * 0.6 + 0.4) * 0.6 + 0.4, h * h * 0.6 + 0.4);
    return shown(ambient + lamps);
}

// The levels and the openness at `point` on a face with normal `n`: each corner of the cell face
// takes the mean of the four cells in front of the face that meet there, mixed by the place.
fn corner_light(point: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let a = abs(n);
    var axis = 2u;
    if a.y >= max(a.x, a.z) {
        axis = 1u;
    } else if a.x >= a.z {
        axis = 0u;
    }
    let u = (axis + 1u) % 3u;
    let v = (axis + 2u) % 3u;
    var front = vec3<i32>(floor(point + n * OFFSET));
    // A part inside a cell that nothing gets into takes the light of the cell beyond.
    if (cell_flags(front) & SOLID_CELL) != 0u {
        front[axis] += select(-1, 1, n[axis] > 0.0);
    }
    let at = vec2<f32>(
        clamp(point[u] - f32(front[u]), 0.0, 1.0),
        clamp(point[v] - f32(front[v]), 0.0, 1.0),
    );
    let own = cell_levels(front);
    var mixed = vec3<f32>(0.0);
    // Ends: `corner` counts up to 4.
    for (var corner = 0u; corner < 4u; corner++) {
        let high = vec2<u32>(corner & 1u, corner >> 1u);
        var sum = vec2<f32>(0.0);
        var given = 0.0;
        var open = 0.0;
        // Set when both cells beside the corner are walls: what lies behind them is not seen.
        var walls = 0u;
        // Ends: `k` counts up to 4; bit 0 steps along `u`, bit 1 along `v`.
        for (var k = 0u; k < 4u; k++) {
            var c = front;
            if (k & 1u) != 0u {
                c[u] += select(-1, 1, high.x == 1u);
            }
            if (k & 2u) != 0u {
                c[v] += select(-1, 1, high.y == 1u);
            }
            var flags = cell_flags(c);
            if (k == 1u || k == 2u) && (flags & SOLID_CELL) != 0u {
                walls += 1u;
            }
            if k == 3u && walls == 2u {
                flags = SOLID_CELL | DARK_CELL;
            }
            open += select(1.0, fancy.numbers.y, (flags & DARK_CELL) != 0u);
            if (flags & SOLID_CELL) == 0u {
                sum += cell_levels(c);
                given += 1.0;
            }
        }
        var mean = own;
        if given > 0.0 {
            mean = sum / given;
        }
        let w = select(vec2<f32>(1.0) - at, at, high == vec2<u32>(1u));
        mixed += w.x * w.y * vec3<f32>(mean, open * 0.25);
    }
    return mixed;
}

// The see-through surfaces a ray up to a ceiling passes; the next one stops it.
const SKY_CROSSINGS: u32 = 4u;

// True when a ray straight up from `point` leaves the scene without meeting a full surface or
// water, whose own levels are right with and without what a ceiling takes away; the ray starts out
// ignoring the part (`cell`, `part`) when `skip`.
fn sees_the_ceiling(point: vec3<f32>, skip: bool, cell: vec3<i32>, part: u32) -> bool {
    var o = point;
    let up = vec3<f32>(0.0, 1.0, 0.0);
    g_skip_on = skip;
    g_skip_cell = cell;
    g_skip_part = part;
    // Only the distance, the coverage and the spot are read here.
    g_want_linear = false;
    var open = false;
    // Ends: `i` counts up to the fixed `SKY_CROSSINGS`.
    for (var i = 0u; i <= SKY_CROSSINGS; i++) {
        let hit = trace_counting(o, up);
        if !hit.found {
            open = true;
            break;
        }
        if hit.coverage >= 1.0 || words[hit.pword + 2u] == 1u {
            break;
        }
        o = o + up * hit.t;
        g_skip_on = true;
        g_skip_cell = hit.cell;
        g_skip_part = hit.part;
    }
    g_want_linear = true;
    return open;
}

// The display value of a surface met from `origin` along `dir`.
fn surface_light(hit: Hit, origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    g_met = true;
    let flags = words[hit.pword + 3u];
    let texel = vec3<f32>(vec3<u32>(hit.rgb & 255u, (hit.rgb >> 8u) & 255u, (hit.rgb >> 16u) & 255u)) / 255.0;
    let lamp = (flags & 2u) != 0u;
    let as_up = (flags & 1u) != 0u;
    let liquid = words[hit.pword] == 2u;
    g_wet = g_wet || words[hit.pword + 2u] == 1u;
    var n = hit.normal;
    if as_up {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    let square = n * n;
    var side = square.x * fancy.side.z + square.y * select(fancy.side.w, fancy.side.x, n.y > 0.0) + square.z * fancy.side.y;
    let point = origin + dir * hit.t;
    var at: vec3<f32>;
    if lamp || as_up || liquid {
        at = vec3<f32>(cell_levels(hit.cell), 1.0);
    } else {
        at = corner_light(point, hit.normal);
    }
    // The levels are those of the whole world: a ceiling lays places open to the sky.
    // Not under water, where the level falls as before.
    let above = point + hit.normal * OFFSET;
    let under_water = !liquid && holds_water(scene_cell(vec3<i32>(floor(above))));
    if under_ceiling() && !under_water && sees_the_ceiling(above, as_up, hit.cell, hit.part) {
        // A water surface under the open sky has a step less in its own cell.
        at.x = max(at.x, select(15.0, 14.0, liquid));
    }
    g_texel = texel;
    g_levels = at.xy;
    g_open = at.z;
    // The facts' number of the side: up, down, north or south, west or east, as up, lamp.
    g_side = select(3.0, 2.0, square.z >= square.x);
    if square.y >= max(square.x, square.z) {
        g_side = select(1.0, 0.0, n.y > 0.0);
    }
    if as_up {
        g_side = 4.0;
    }
    if lamp {
        g_side = 5.0;
        return texel;
    }
    return texel * side * light_of_levels(at.xy, n, side) * at.z;
}

fn hidden_light() -> vec3<f32> {
    return encode(vec3<f32>(places[0].z));
}

fn in_mix(colour: vec3<f32>) -> vec3<f32> {
    return encode(colour);
}

// Water takes nothing from a surface seen through it: the level under water falls already. Only
// the sky seen through water fades, over the whole length, so that a lake cut off at the box's side
// does not show the sky.
fn fade_from(found: bool, way: f32, entered: f32) -> f32 {
    if found {
        return FAR;
    }
    return entered;
}

fn water_loss() -> vec3<f32> {
    return WATER_LOSS;
}

// The deep colour of water under the open sky's light.
fn deep_colour() -> vec3<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let lit = light_of_levels(vec2<f32>(15.0, 0.0), up, fancy.side.x);
    return encode(WATER_DEEP) * lit;
}

// The ray mixes display values and gives linear light, as the sum of the sub-pictures holds.
fn finish_surface(colour: vec3<f32>, way: f32) -> vec3<f32> {
    if !g_wet {
        g_record = array<f32, 8>(g_texel.r, g_texel.g, g_texel.b, g_side, g_levels.x, g_levels.y, g_open, way);
    }
    return decode(colour);
}

// The sky alone is left as it is, to the same bits as in quick light.
fn finish_ray(sum: vec3<f32>, left: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {
    if !g_met {
        return sky;
    }
    return decode(sum + left * encode(sky));
}

// Per pixel: the sum of linear light and the number of rays that met a surface; with the facts,
// the 8 numbers of the middle ray.
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let gid = vec2<u32>(id.x, id.y + light.row0);
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    g_want_linear = true;
    let stride = select(4u, 8u, fancy.facts != 0u);
    let i = (gid.y * cam.size.x + gid.x) * stride;
    var sum = vec4<f32>(0.0);
    if light.s0 != 0u && fancy.facts == 0u {
        sum = vec4<f32>(linear[i], linear[i + 1u], linear[i + 2u], linear[i + 3u]);
    }
    // Ends: `k` counts up to `light.s1 - light.s0`, fixed for the dispatch.
    for (var k = 0u; k < light.s1 - light.s0; k++) {
        let at = vec2<f32>(gid) + places[k].xy;
        let ray = pixel_ray(at, light.s0 + k, gid);
        g_met = false;
        g_wet = false;
        g_record = array<f32, 8>(0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0);
        let seen = ray_light(ray[0], ray[1]);
        sum += vec4<f32>(seen, f32(g_met));
    }
    if fancy.facts != 0u {
        // Ends: `k` counts up to 8.
        for (var k = 0u; k < 8u; k++) {
            linear[i + k] = g_record[k];
        }
        return;
    }
    if g_hole {
        // No light is below 0: `view.wgsl` draws this as transparent.
        sum = vec4<f32>(-1.0);
    }
    linear[i] = sum.x;
    linear[i + 1u] = sum.y;
    linear[i + 2u] = sum.z;
    linear[i + 3u] = sum.w;
}
