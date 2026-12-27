// The picture of a `ViewImage` (`view_image.rs`), written into its texture: either the pixel words
// of the albedo shader, or the sums of a path session finished like `trace`'s `finish_pixel`.

struct ViewU {
    // Image width, and the number of rows from the top to write.
    size: vec2<u32>,
    // The rows above this one have `above` as their factor, the others `below`.
    split: u32,
    // `trace::sample_scale` for the two row parts, computed on the CPU.
    above: f32,
    below: f32,
    // The rows and columns of the sums left out on each side.
    skip: u32,
    // The mood of the look Vibrant, see `vibrant.rs` of `trace`; a contrast of 0 for none.
    contrast: f32,
    saturation: f32,
}

@group(0) @binding(0) var<uniform> view: ViewU;
// `albedo_image`: one word per pixel, the RGB bytes from the low end.
@group(0) @binding(1) var<storage, read> pixels: array<u32>;
// `path_image`: three sums per pixel.
@group(0) @binding(2) var<storage, read> sums: array<f32>;
// `path_image`: `trace::byte_steps`, 255 rising values.
@group(0) @binding(3) var<storage, read> steps: array<f32>;
@group(0) @binding(4) var image: texture_storage_2d<rgba8unorm, write>;
// `fancy_image`: `trace::byte_steps` without a tone curve.
@group(0) @binding(5) var<storage, read> plain: array<f32>;

// `albedo_image`: the colour of the word, opaque (the top byte of the word is a flag).
@compute @workgroup_size(8, 8)
fn albedo_image(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= view.size.x || gid.y >= view.size.y {
        return;
    }
    let word = pixels[gid.y * view.size.x + gid.x];
    textureStore(image, gid.xy, unpack4x8unorm(word | 0xff000000u));
}

// `path_image`: the byte of a scaled value, which is the number of steps at or below it. The
// comparisons are exact, unlike a tone curve computed here.
fn byte_of(v: f32) -> f32 {
    var low = 0u;
    var high = 255u;
    // Ends: `i` counts to 8, and 8 halvings bring 256 possible values down to one.
    for (var i = 0u; i < 8u; i++) {
        if low < high {
            let mid = (low + high) / 2u;
            if steps[mid] <= v {
                low = mid + 1u;
            } else {
                high = mid;
            }
        }
    }
    return f32(low);
}

// `grade` of `vibrant.rs` on the bytes of a pixel, as values of 0 to 1.
fn grade(c: vec3<f32>) -> vec3<f32> {
    let bend = 2.0 * (view.contrast - 1.0);
    let grey = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let v = clamp(vec3<f32>(grey) + (c - vec3<f32>(grey)) * view.saturation, vec3<f32>(0.0), vec3<f32>(1.0));
    return v + bend * v * (vec3<f32>(1.0) - v) * (2.0 * v - vec3<f32>(1.0));
}

// `path_image`: one multiplication per sum, then the byte of the result.
@compute @workgroup_size(8, 8)
fn path_image(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= view.size.x || gid.y >= view.size.y {
        return;
    }
    let factor = select(view.below, view.above, gid.y < view.split);
    let i = ((gid.y + view.skip) * (view.size.x + 2u * view.skip) + gid.x + view.skip) * 3u;
    // A hole of a draft (`quick.wgsl`).
    if sums[i] < 0.0 {
        textureStore(image, gid.xy, vec4<f32>(0.0));
        return;
    }
    let bytes = vec3<f32>(
        byte_of(sums[i] * factor),
        byte_of(sums[i + 1u] * factor),
        byte_of(sums[i + 2u] * factor),
    );
    var shown = bytes / 255.0;
    if view.contrast != 0.0 {
        // Rounded here as the CPU rounds: the card's own rounding may go either way near a half.
        shown = floor(grade(shown) * 255.0 + 0.5) / 255.0;
    }
    textureStore(image, gid.xy, vec4<f32>(shown, 1.0));
}

// `byte_of` without a tone curve.
fn plain_byte_of(v: f32) -> f32 {
    var low = 0u;
    var high = 255u;
    // Ends: as in `byte_of`.
    for (var i = 0u; i < 8u; i++) {
        if low < high {
            let mid = (low + high) / 2u;
            if plain[mid] <= v {
                low = mid + 1u;
            } else {
                high = mid;
            }
        }
    }
    return f32(low);
}

// The game's own light (`fancy.wgsl`): four numbers per pixel, the last the rays that met a
// surface. A surface takes no tone curve; the sky alone is finished as in quick light.
@compute @workgroup_size(8, 8)
fn fancy_image(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= view.size.x || gid.y >= view.size.y {
        return;
    }
    let i = (gid.y * view.size.x + gid.x) * 4u;
    // A hole of a draft (`fancy.wgsl`).
    if sums[i] < 0.0 {
        textureStore(image, gid.xy, vec4<f32>(0.0));
        return;
    }
    let v = vec3<f32>(sums[i], sums[i + 1u], sums[i + 2u]) * view.above;
    var bytes: vec3<f32>;
    if sums[i + 3u] == 0.0 {
        bytes = vec3<f32>(byte_of(v.x), byte_of(v.y), byte_of(v.z));
    } else {
        bytes = vec3<f32>(plain_byte_of(v.x), plain_byte_of(v.y), plain_byte_of(v.z));
    }
    textureStore(image, gid.xy, vec4<f32>(bytes / 255.0, 1.0));
}
