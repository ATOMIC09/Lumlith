// Numbers that cover their range evenly over the samples of a pixel, for the path shader. Each use
// is a two-dimensional point set over the sample number: the first two dimensions of the Sobol
// sequence, each scrambled by a nested (Owen) scramble of its own, after the sample number is
// shuffled by one more, so that the uses are independent of each other. Any first 2^n samples put
// one point in each elementary interval of 2^n parts. Its CPU twin, with the tests, is `even.rs`.

// A 32-bit integer hash (a good bijection of u32).
fn hash32(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

// A hash in which a bit of the result depends only on the same and lower bits of `v`: every step
// carries from low to high bits. Applied to the reversed bits of a number it is a nested scramble
// of it: each bit is flipped or not by the bits above it. The constants were found by search, for
// every lower bit to flip each higher one half of the time.
fn low_to_high(v: u32, seed: u32) -> u32 {
    var x = v + seed;
    x ^= x * 0x12d67200u;
    x *= (seed >> 16u) | 1u;
    x ^= x * 0xd5656b44u;
    x ^= x * 0x907effc0u;
    return x;
}

// The point of sample `s` in the set of `seed`: two values in [0, 1) (24 bits each).
fn even_point(s: u32, seed: u32) -> vec2<f32> {
    let shuffle = hash32(seed);
    let seed_x = hash32(shuffle);
    let seed_y = hash32(seed_x);
    // The shuffled sample number: a nested scramble of `s`.
    let i = reverseBits(low_to_high(reverseBits(s), shuffle));
    // The first dimension is `i` with its bits reversed, so its scramble takes `i` itself.
    let x = reverseBits(low_to_high(i, seed_x));
    // The second dimension with its bits reversed: its direction numbers, each the one before
    // xor its half, make bit `j` of that the parity of the bits `k` of `i` where the bits of `j`
    // are among those of `k`.
    var p = i;
    p ^= (p >> 1u) & 0x55555555u;
    p ^= (p >> 2u) & 0x33333333u;
    p ^= (p >> 4u) & 0x0f0f0f0fu;
    p ^= (p >> 8u) & 0x00ff00ffu;
    p ^= p >> 16u;
    let y = reverseBits(low_to_high(p, seed_y));
    return vec2<f32>(f32(x >> 8u), f32(y >> 8u)) * (1.0 / 16777216.0);
}
