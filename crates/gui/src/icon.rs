//! The program's icon, drawn from a few shapes; no image file is stored.
//!
//! The build script takes this file in too, so it uses nothing of the crate.

/// The radius of the tile's corners, in sides of the icon (as all lengths here; y is down).
const CORNER: f32 = 0.22;
const TILE_TOP: [f32; 3] = [26.0, 142.0, 98.0];
const TILE_BOTTOM: [f32; 3] = [14.0, 34.0, 88.0];
/// The white ray that goes into the block.
const RAY: [[f32; 2]; 4] = [
    [-0.02, 0.735],
    [-0.02, 0.85],
    [0.2907, 0.6863],
    [0.2907, 0.60],
];
/// The five colours that come out of it, from the top.
const FAN: [[f32; 3]; 5] = [
    [255.0, 92.0, 84.0],
    [255.0, 176.0, 58.0],
    [255.0, 226.0, 84.0],
    [86.0, 204.0, 120.0],
    [66.0, 150.0, 255.0],
];
/// The fan's narrow and wide ends: `[x, top, bottom]`.
const FAN_FROM: [f32; 3] = [0.6193, 0.515, 0.655];
const FAN_TO: [f32; 3] = [1.02, 0.30, 0.92];
/// The block's faces (top, left, right) and their colours.
const BLOCK: [([[f32; 2]; 4], [f32; 3]); 3] = [
    (
        [
            [0.455, 0.155],
            [0.7538, 0.3275],
            [0.455, 0.5],
            [0.1562, 0.3275],
        ],
        [255.0, 255.0, 255.0],
    ),
    (
        [
            [0.1562, 0.3275],
            [0.455, 0.5],
            [0.455, 0.845],
            [0.1562, 0.6725],
        ],
        [150.0, 196.0, 240.0],
    ),
    (
        [
            [0.455, 0.5],
            [0.7538, 0.3275],
            [0.7538, 0.6725],
            [0.455, 0.845],
        ],
        [204.0, 228.0, 250.0],
    ),
];
/// Up to this size the block's corners are moved to whole pixels, for sharp edges.
const SNAP_UP_TO: u32 = 32;

/// The icon at `size` pixels a side: RGBA rows from the top, not premultiplied.
pub fn rgba(size: u32) -> Vec<u8> {
    // Samples per pixel along each axis; large icons need fewer.
    let samples: u32 = if size <= 64 { 8 } else { 4 };
    let block = BLOCK.map(|(face, colour)| (face.map(|p| snapped(p, size)), colour));
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let step = 1.0 / (size * samples) as f32;
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0.0f32; 3];
            let mut covered = 0u32;
            for sy in 0..samples {
                for sx in 0..samples {
                    let x = ((px * samples + sx) as f32 + 0.5) * step;
                    let y = ((py * samples + sy) as f32 + 0.5) * step;
                    if let Some(colour) = sample(x, y, &block) {
                        covered += 1;
                        for (s, c) in sum.iter_mut().zip(colour) {
                            *s += c;
                        }
                    }
                }
            }
            let n = covered.max(1) as f32;
            out.extend(sum.map(|s| (s / n).round() as u8));
            out.push((covered as f32 * 255.0 / (samples * samples) as f32).round() as u8);
        }
    }
    out
}

/// A corner of the block, on a whole pixel at the small sizes.
fn snapped(p: [f32; 2], size: u32) -> [f32; 2] {
    if size > SNAP_UP_TO {
        return p;
    }
    p.map(|v| (v * size as f32).round() / size as f32)
}

/// The colour at a point, or `None` outside the tile.
fn sample(x: f32, y: f32, block: &[([[f32; 2]; 4], [f32; 3]); 3]) -> Option<[f32; 3]> {
    let dx = x - x.clamp(CORNER, 1.0 - CORNER);
    let dy = y - y.clamp(CORNER, 1.0 - CORNER);
    if dx * dx + dy * dy > CORNER * CORNER {
        return None;
    }
    // The shape drawn last wins, so they are asked from the last one.
    if let Some((_, colour)) = block.iter().find(|(face, _)| inside(face, x, y)) {
        return Some(*colour);
    }
    if let Some(colour) = fan(x, y) {
        return Some(colour);
    }
    if inside(&RAY, x, y) {
        return Some([255.0; 3]);
    }
    Some(std::array::from_fn(|i| {
        TILE_TOP[i] + (TILE_BOTTOM[i] - TILE_TOP[i]) * y
    }))
}

/// The fan's colour at a point, if the point is in it.
fn fan(x: f32, y: f32) -> Option<[f32; 3]> {
    let [x0, top0, bottom0] = FAN_FROM;
    let [x1, top1, bottom1] = FAN_TO;
    let t = (x - x0) / (x1 - x0);
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let top = top0 + (top1 - top0) * t;
    let bottom = bottom0 + (bottom1 - bottom0) * t;
    let band = (y - top) / (bottom - top) * FAN.len() as f32;
    if band < 0.0 {
        return None;
    }
    FAN.get(band as usize).copied()
}

/// True when the point is inside the polygon: an odd number of edges lie to its right.
fn inside(polygon: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut odd = false;
    let mut a = polygon[polygon.len() - 1];
    for &b in polygon {
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            odd = !odd;
        }
        a = b;
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * 256 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn size_corners_and_colours() {
        for size in [16, 48, 256] {
            assert_eq!(rgba(size).len(), (size * size * 4) as usize);
        }
        let p = rgba(256);
        for (x, y) in [(0, 0), (255, 0), (0, 255), (255, 255)] {
            assert_eq!(at(&p, x, y)[3], 0);
        }
        // The top face, the left face and the fan's middle band at the right edge.
        assert_eq!(at(&p, 116, 80), [255, 255, 255, 255]);
        assert_eq!(at(&p, 70, 140), [150, 196, 240, 255]);
        assert_eq!(at(&p, 250, 156), [255, 226, 84, 255]);
    }
}
