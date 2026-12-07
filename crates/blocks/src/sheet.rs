//! A small CPU drawing of block models for checking shapes and texture orientation by eye.
//!
//! This is a checking tool, not a renderer: orthographic view, no perspective, no lighting
//! except a fixed shade per face direction.

use std::collections::HashMap;

use crate::{Face, Model, ModelFace, Opacity, Part, Rgb, Shape, Tint};

/// The side of the cube the sheet fits into the image, in blocks of 16 units.
const CUBE: f32 = 16.0;

/// The elevation of the view above the horizon, in degrees.
const ELEVATION_DEGREES: f32 = 30.0;

/// How far each view is turned away from its diagonal, in degrees. On a diagonal one plane of a
/// cross of plants is edge-on and cannot be seen.
const TURN_DEGREES: f32 = 20.0;

/// Where the viewer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Looking from the south-east diagonal turned 20 degrees towards south; shows Up, South and
    /// East.
    SouthEast,
    /// Looking from the north-west diagonal turned 20 degrees towards north; shows Up, North and
    /// West.
    NorthWest,
}

/// An RGBA8 image a face can show, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels; larger than `width` for an animation strip (only the top square is used).
    pub height: u32,
    /// `width * height * 4` bytes, rows from the top.
    pub pixels: Vec<u8>,
}

type Vec3 = [f32; 3];

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The camera: a ray direction and the screen axes, all unit vectors.
struct Camera {
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    /// Screen pixels per unit, the same for every model of a given image size.
    scale: f32,
    size: f32,
}

impl Camera {
    fn new(view: View, size: u32) -> Camera {
        let e = ELEVATION_DEGREES.to_radians();
        // The horizontal direction the viewer looks in: along the diagonal, turned.
        let a = (45.0 - TURN_DEGREES).to_radians();
        let (sin, cos) = (a.sin(), a.cos());
        let h: Vec3 = match view {
            View::SouthEast => [-sin, 0.0, -cos],
            View::NorthWest => [sin, 0.0, cos],
        };
        let forward = [h[0] * e.cos(), -e.sin(), h[2] * e.cos()];
        // forward x up(y), normalised: the horizontal direction turned to the screen's right.
        let right = [-h[2], 0.0, h[0]];
        let up = [h[0] * e.sin(), e.cos(), h[2] * e.sin()];
        // The projected height of the unit cube is the larger of its two screen extents.
        let corners = (0..8).map(|i| {
            [
                if i & 1 == 0 { 0.0 } else { CUBE },
                if i & 2 == 0 { 0.0 } else { CUBE },
                if i & 4 == 0 { 0.0 } else { CUBE },
            ]
        });
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for c in corners {
            for (k, axis) in [right, up].into_iter().enumerate() {
                lo[k] = lo[k].min(dot(c, axis));
                hi[k] = hi[k].max(dot(c, axis));
            }
        }
        let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        let size = size as f32;
        let margin = size / 16.0;
        Camera {
            forward,
            right,
            up,
            scale: (size - 2.0 * margin) / extent,
            size,
        }
    }

    /// The ray through the middle of pixel (`px`, `py`): origin and direction.
    fn ray(&self, px: u32, py: u32) -> (Vec3, Vec3) {
        let sx = (px as f32 + 0.5 - self.size / 2.0) / self.scale;
        let sy = -(py as f32 + 0.5 - self.size / 2.0) / self.scale;
        let centre = CUBE / 2.0;
        let mut origin = [centre; 3];
        for (k, o) in origin.iter_mut().enumerate() {
            // Start far in front of the cube, along the reverse view direction.
            *o += self.right[k] * sx + self.up[k] * sy - self.forward[k] * 100.0;
        }
        (origin, self.forward)
    }
}

/// One face of a part met by a ray.
struct Hit<'a> {
    t: f32,
    /// The brightness factor of the face.
    shade: f32,
    part: &'a Part,
    model_face: &'a ModelFace,
    /// The position on the face as the viewer outside sees it: `a` to the right, `b` downwards,
    /// both 0 to 1 across the face.
    position: (f32, f32),
}

/// The shade of every quad.
const QUAD_SHADE: f32 = 0.9;

/// The shade of a face direction.
fn shade(face: Face) -> f32 {
    match face {
        Face::Up => 1.0,
        Face::North | Face::South => 0.8,
        Face::East | Face::West => 0.6,
        Face::Down => 0.5,
    }
}

/// The unit normal of a face.
fn normal(face: Face) -> Vec3 {
    match face {
        Face::Up => [0.0, 1.0, 0.0],
        Face::Down => [0.0, -1.0, 0.0],
        Face::North => [0.0, 0.0, -1.0],
        Face::South => [0.0, 0.0, 1.0],
        Face::East => [1.0, 0.0, 0.0],
        Face::West => [-1.0, 0.0, 0.0],
    }
}

/// The axis (0 x, 1 y, 2 z) a face is perpendicular to, and whether it lies on the max side.
fn plane(face: Face) -> (usize, bool) {
    match face {
        Face::Up => (1, true),
        Face::Down => (1, false),
        Face::North => (2, false),
        Face::South => (2, true),
        Face::East => (0, true),
        Face::West => (0, false),
    }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The hit of a ray on a quad, if any: the distance and the position on the quad's own image
/// (`s` along first to second corner, `t` along first to fourth), both 0 to 1.
fn quad_hit(corners: &[Vec3; 4], origin: Vec3, dir: Vec3) -> Option<(f32, f32, f32)> {
    let right = sub(corners[1], corners[0]);
    let down = sub(corners[3], corners[0]);
    // Both sides count, so only a ray parallel to the plane misses.
    let normal = cross3(right, down);
    let denominator = dot(normal, dir);
    // `dir` is a unit vector, so this is a relative test on the angle to the plane.
    if denominator.abs() < 1e-6 * dot(normal, normal).sqrt() {
        return None;
    }
    let t = dot(normal, sub(corners[0], origin)) / denominator;
    let point = [0, 1, 2].map(|k| origin[k] + dir[k] * t);
    // Solve point - corner0 = s * right + v * down.
    let w = sub(point, corners[0]);
    let (a, b, c) = (dot(right, right), dot(right, down), dot(down, down));
    let (e, f) = (dot(w, right), dot(w, down));
    let det = a * c - b * b;
    if det.abs() < 1e-9 {
        return None;
    }
    let s = (e * c - b * f) / det;
    let v = (a * f - b * e) / det;
    let range = -1e-4..=1.0 + 1e-4;
    (range.contains(&s) && range.contains(&v)).then_some((t, s, v))
}

/// All faces of all parts that face the viewer and lie on the ray, nearest first.
fn hits<'a>(model: &'a Model, origin: Vec3, dir: Vec3) -> Vec<Hit<'a>> {
    let mut list = Vec::new();
    for part in &model.parts {
        match &part.shape {
            Shape::Box { min, max, faces } => {
                for face in Face::ALL {
                    let Some(model_face) = &faces[face.index()] else {
                        continue;
                    };
                    // Faces turned away from the viewer are skipped.
                    if dot(normal(face), dir) >= 0.0 {
                        continue;
                    }
                    let (axis, high) = plane(face);
                    let at = if high { max[axis] } else { min[axis] };
                    let t = (at - origin[axis]) / dir[axis];
                    let mut point = [0.0; 3];
                    let mut inside = true;
                    for k in 0..3 {
                        point[k] = origin[k] + dir[k] * t;
                        if k != axis && (point[k] < min[k] - 1e-4 || point[k] > max[k] + 1e-4) {
                            inside = false;
                        }
                    }
                    if inside {
                        list.push(Hit {
                            t,
                            shade: shade(face),
                            part,
                            model_face,
                            position: face_position(face, *min, *max, point),
                        });
                    }
                }
            }
            Shape::Quad { corners, face } => {
                if let Some((t, s, v)) = quad_hit(corners, origin, dir) {
                    // From the back (the ray runs along the front normal) the image is mirrored.
                    let front = cross3(sub(corners[3], corners[0]), sub(corners[1], corners[0]));
                    let a = if dot(front, dir) > 0.0 { 1.0 - s } else { s };
                    list.push(Hit {
                        t,
                        shade: QUAD_SHADE,
                        part,
                        model_face: face,
                        position: (a, v.clamp(0.0, 1.0)),
                    });
                }
            }
        }
    }
    list.sort_by(|a, b| a.t.total_cmp(&b.t));
    list
}

/// The position on a box face as the viewer outside sees it: `a` to the right, `b` downwards,
/// both 0 to 1 across the face.
fn face_position(face: Face, min: Vec3, max: Vec3, point: Vec3) -> (f32, f32) {
    let frac = |k: usize| {
        let size = max[k] - min[k];
        if size <= 0.0 {
            0.5
        } else {
            ((point[k] - min[k]) / size).clamp(0.0, 1.0)
        }
    };
    let (fx, fy, fz) = (frac(0), frac(1), frac(2));
    match face {
        Face::South => (fx, 1.0 - fy),
        Face::North => (1.0 - fx, 1.0 - fy),
        Face::East => (1.0 - fz, 1.0 - fy),
        Face::West => (fz, 1.0 - fy),
        Face::Up => (fx, fz),
        Face::Down => (1.0 - fx, fz),
    }
}

/// The image position (0 to 1 across the selected region) shown at viewer position (`a`, `b`)
/// when the image is turned clockwise by `rotation` degrees.
fn unrotate(a: f32, b: f32, rotation: u16) -> (f32, f32) {
    match rotation % 360 {
        90 => (b, 1.0 - a),
        180 => (1.0 - a, 1.0 - b),
        270 => (1.0 - b, a),
        _ => (a, b),
    }
}

/// The sheet-only tint colours (placeholders until biome colours exist).
fn tint_colour(tint: Tint) -> [u8; 3] {
    let hex = |s: &str| Rgb::from_hex(s).map_or([255; 3], |c| c.0);
    match tint {
        Tint::None => [255; 3],
        Tint::Grass => hex("#79c05a"),
        Tint::Foliage => hex("#59ae30"),
        Tint::Birch => hex("#80a755"),
        Tint::Evergreen => hex("#619961"),
        Tint::DryFoliage => hex("#a0843f"),
        Tint::Water => hex("#44aff5"),
        Tint::Fixed(c) => c.0,
    }
}

/// The texel (RGBA) of `texture` at image position (`u`, `v`) of the face's `uv` region.
fn sample(texture: &Texture, uv: [f32; 4], u: f32, v: f32) -> [u8; 4] {
    // Only the top square of a strip is used.
    let side_h = texture.height.min(texture.width).max(1);
    let iu = uv[0] + u * (uv[2] - uv[0]);
    let iv = uv[1] + v * (uv[3] - uv[1]);
    let x = ((iu / 16.0 * texture.width as f32).floor().max(0.0) as u32).min(texture.width - 1);
    let y = ((iv / 16.0 * side_h as f32).floor().max(0.0) as u32).min(side_h - 1);
    let i = (y as usize * texture.width as usize + x as usize) * 4;
    [
        texture.pixels[i],
        texture.pixels[i + 1],
        texture.pixels[i + 2],
        texture.pixels[i + 3],
    ]
}

/// What a face shows at one hit: colour and alpha (0 to 255), before shading.
fn face_colour(hit: &Hit, textures: &HashMap<String, Option<Texture>>) -> ([u8; 3], u8) {
    let face = hit.model_face;
    let magenta = ([255, 0, 255], 255);
    if face.image.is_empty() {
        return magenta;
    }
    let Some(Some(texture)) = textures.get(&face.image) else {
        return magenta;
    };
    if texture.width == 0 || texture.height == 0 || texture.pixels.len() < 4 {
        return magenta;
    }
    let (a, b) = hit.position;
    let (u, v) = unrotate(a, b, face.rotation);
    let [r, g, bl, alpha] = sample(texture, face.uv, u, v);
    let tint = tint_colour(face.tint);
    let multiply =
        |c: [u8; 3]| [0, 1, 2].map(|k| ((u16::from(c[k]) * u16::from(tint[k]) + 127) / 255) as u8);
    if face.overlay.is_some() {
        // The alpha is a mask: the tint applies where it is set; the face stays opaque.
        let colour = if alpha > 0 {
            multiply([r, g, bl])
        } else {
            [r, g, bl]
        };
        return (colour, 255);
    }
    let colour = multiply([r, g, bl]);
    match hit.part.material.opacity {
        Opacity::Opaque => (colour, 255),
        Opacity::Cutout => (colour, if alpha < 128 { 0 } else { 255 }),
        Opacity::Blend => (colour, alpha),
    }
}

/// Draws `model` from `view` into a `size` x `size` RGBA8 image with a transparent background.
///
/// The unit block (0 to 16) is scaled to fit with a small margin, the same for every model.
/// `texture` finds an image by its key; a face with an empty or unknown image is drawn magenta.
pub fn draw_model(
    model: &Model,
    view: View,
    size: u32,
    texture: &dyn Fn(&str) -> Option<Texture>,
) -> Vec<u8> {
    let mut out = vec![0u8; size as usize * size as usize * 4];
    if size == 0 {
        return out;
    }
    // Ask for each image once.
    let mut textures: HashMap<String, Option<Texture>> = HashMap::new();
    for part in &model.parts {
        for face in part.model_faces() {
            if !face.image.is_empty() && !textures.contains_key(&face.image) {
                textures.insert(face.image.clone(), texture(&face.image));
            }
        }
    }
    let camera = Camera::new(view, size);
    for py in 0..size {
        for px in 0..size {
            let (origin, dir) = camera.ray(px, py);
            let list = hits(model, origin, dir);
            // Front to back: `acc` is the colour weighted by its alpha, `cover` the alpha so far.
            let mut acc = [0.0f32; 3];
            let mut cover = 0.0f32;
            for hit in &list {
                let (colour, alpha) = face_colour(hit, &textures);
                if alpha == 0 {
                    continue;
                }
                let a = f32::from(alpha) / 255.0;
                let s = hit.shade;
                for k in 0..3 {
                    // Shade and round to a whole level, as the final colour would be.
                    acc[k] += (1.0 - cover) * a * (f32::from(colour[k]) * s).round();
                }
                cover += (1.0 - cover) * a;
                if cover >= 0.999 {
                    break;
                }
            }
            if cover > 0.0 {
                let i = (py as usize * size as usize + px as usize) * 4;
                for k in 0..3 {
                    out[i + k] = (acc[k] / cover).round().clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = (cover * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// The pixel a block-space point lands on (for tests and tools).
#[cfg(test)]
fn project(view: View, size: u32, p: Vec3) -> (u32, u32) {
    let c = Camera::new(view, size);
    let q = [p[0] - CUBE / 2.0, p[1] - CUBE / 2.0, p[2] - CUBE / 2.0];
    let x = c.size / 2.0 + c.scale * dot(q, c.right);
    let y = c.size / 2.0 - c.scale * dot(q, c.up);
    (x.floor() as u32, y.floor() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Material, ModelFace, cross, cube_part};

    const SIZE: u32 = 128;

    fn flat(colour: [u8; 4]) -> Texture {
        Texture {
            width: 1,
            height: 1,
            pixels: colour.to_vec(),
        }
    }

    fn pixel(image: &[u8], (x, y): (u32, u32)) -> [u8; 4] {
        let i = (y as usize * SIZE as usize + x as usize) * 4;
        [image[i], image[i + 1], image[i + 2], image[i + 3]]
    }

    fn shaded(c: [u8; 3], face: Face) -> [u8; 4] {
        let s = shade(face);
        [
            (f32::from(c[0]) * s).round() as u8,
            (f32::from(c[1]) * s).round() as u8,
            (f32::from(c[2]) * s).round() as u8,
            255,
        ]
    }

    /// Distinct colours per face, in `Face::ALL` order.
    const COLOURS: [[u8; 3]; 6] = [
        [200, 20, 20],
        [20, 200, 20],
        [20, 20, 200],
        [200, 200, 20],
        [20, 200, 200],
        [200, 20, 200],
    ];

    fn colour_of(face: Face) -> [u8; 3] {
        COLOURS[face.index()]
    }

    fn colour_box() -> Model {
        let faces = Face::ALL.map(|f| ModelFace::new(format!("c{}", f.index())));
        Model::cube(faces, Material::plain(Opacity::Opaque))
    }

    fn colour_lookup(key: &str) -> Option<Texture> {
        let i: usize = key.strip_prefix('c')?.parse().ok()?;
        let c = COLOURS[i];
        Some(flat([c[0], c[1], c[2], 255]))
    }

    #[test]
    fn six_colours_show_three_per_view() {
        let model = colour_box();
        let cases = [
            (View::SouthEast, [Face::Up, Face::South, Face::East]),
            (View::NorthWest, [Face::Up, Face::North, Face::West]),
        ];
        for (view, faces) in cases {
            let image = draw_model(&model, view, SIZE, &colour_lookup);
            for face in faces {
                let (axis, high) = plane(face);
                let mut p = [8.0; 3];
                p[axis] = if high { 16.0 } else { 0.0 };
                assert_eq!(
                    pixel(&image, project(view, SIZE, p)),
                    shaded(colour_of(face), face),
                    "{view:?} {face:?}"
                );
            }
            // The corners of the image stay transparent.
            assert_eq!(pixel(&image, (0, 0))[3], 0);
            assert_eq!(pixel(&image, (SIZE - 1, SIZE - 1))[3], 0);
        }
    }

    #[test]
    fn missing_texture_and_empty_image_are_magenta() {
        let mut model = colour_box();
        let Shape::Box { faces, .. } = &mut model.parts[0].shape else {
            panic!("a box");
        };
        faces[Face::Up.index()] = Some(ModelFace::new(""));
        faces[Face::South.index()] = Some(ModelFace::new("absent"));
        let image = draw_model(&model, View::SouthEast, SIZE, &|k| {
            if k == "absent" {
                None
            } else {
                colour_lookup(k)
            }
        });
        let top = pixel(&image, project(View::SouthEast, SIZE, [8.0, 16.0, 8.0]));
        let front = pixel(&image, project(View::SouthEast, SIZE, [8.0, 8.0, 16.0]));
        assert_eq!(top, [255, 0, 255, 255]);
        // Shading applies to magenta too.
        assert_eq!(front, [204, 0, 204, 255]);
    }

    #[test]
    fn cutout_hole_shows_the_face_behind() {
        // A clear outer cube (alpha 0) around a solid inner box.
        let outer = cube_part(
            Face::ALL.map(|_| ModelFace::new("clear")),
            Material::plain(Opacity::Cutout),
        );
        let inner = Part::boxed(
            [4.0; 3],
            [12.0; 3],
            Face::ALL.map(|f| Some(ModelFace::new(format!("c{}", f.index())))),
            Material::plain(Opacity::Opaque),
        );
        let model = Model {
            parts: vec![outer.clone(), inner],
            fallback: false,
        };
        let lookup = |k: &str| {
            if k == "clear" {
                Some(flat([9, 9, 9, 0]))
            } else {
                colour_lookup(k)
            }
        };
        let image = draw_model(&model, View::SouthEast, SIZE, &lookup);
        // The middle of the inner box's south face, seen through the outer south face.
        let p = project(View::SouthEast, SIZE, [8.0, 8.0, 12.0]);
        assert_eq!(
            pixel(&image, p),
            shaded(colour_of(Face::South), Face::South)
        );
        // The same model with the outer cube solid hides the inner box.
        let solid = |k: &str| {
            if k == "clear" {
                Some(flat([9, 9, 9, 255]))
            } else {
                colour_lookup(k)
            }
        };
        let image = draw_model(&model, View::SouthEast, SIZE, &solid);
        assert_eq!(pixel(&image, p), shaded([9, 9, 9], Face::South));
        // A cube that is only holes leaves the background transparent.
        let empty = Model {
            parts: vec![outer],
            fallback: false,
        };
        let image = draw_model(&empty, View::SouthEast, SIZE, &lookup);
        assert_eq!(pixel(&image, p)[3], 0);
    }

    #[test]
    fn blend_mixes_with_what_is_behind() {
        let front = cube_part(
            Face::ALL.map(|_| ModelFace::new("glass")),
            Material::plain(Opacity::Blend),
        );
        let inner = Part::boxed(
            [4.0; 3],
            [12.0; 3],
            Face::ALL.map(|_| Some(ModelFace::new("red"))),
            Material::plain(Opacity::Opaque),
        );
        let model = Model {
            parts: vec![front, inner],
            fallback: false,
        };
        let lookup = |k: &str| match k {
            "glass" => Some(flat([0, 0, 200, 128])),
            _ => Some(flat([200, 0, 0, 255])),
        };
        let image = draw_model(&model, View::SouthEast, SIZE, &lookup);
        let p = project(View::SouthEast, SIZE, [8.0, 8.0, 12.0]);
        let [r, _, b, a] = pixel(&image, p);
        assert_eq!(a, 255);
        // Blue glass over red: both show, about half each (after the 0.8 shade).
        assert!((70..=100).contains(&r), "r {r}");
        assert!((70..=100).contains(&b), "b {b}");
        // Over nothing, the glass is half transparent.
        let q = project(View::SouthEast, SIZE, [2.0, 16.0, 2.0]);
        assert_eq!(pixel(&image, q), [0, 0, 200, 128]);
    }

    /// A 2 x 2 texture: top-left red, top-right green, bottom-left blue, bottom-right yellow.
    fn quad_texture() -> Texture {
        Texture {
            width: 2,
            height: 2,
            pixels: vec![
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 0, 255,
            ],
        }
    }

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const YELLOW: [u8; 3] = [255, 255, 0];

    /// A cube whose `face` shows the quad texture turned by `rotation`; the rest is grey.
    fn quad_box(face: Face, rotation: u16) -> Model {
        let mut faces = Face::ALL.map(|_| ModelFace::new("grey"));
        faces[face.index()].image = "quad".to_string();
        faces[face.index()].rotation = rotation;
        Model::cube(faces, Material::plain(Opacity::Opaque))
    }

    fn quad_lookup(key: &str) -> Option<Texture> {
        Some(if key == "quad" {
            quad_texture()
        } else {
            flat([128, 128, 128, 255])
        })
    }

    /// The colour seen at fractions (`fx`, `fy`, `fz`) of the cube.
    fn seen(model: &Model, view: View, face: Face, f: [f32; 3]) -> [u8; 4] {
        let image = draw_model(model, view, SIZE, &quad_lookup);
        let p = f.map(|v| v * 16.0);
        let _ = face;
        pixel(&image, project(view, SIZE, p))
    }

    #[test]
    fn convention_on_south_face() {
        // South: u along +x, v downwards. Seen from the south-east, +x is to the right.
        let m = quad_box(Face::South, 0);
        let at = |fx, fy| seen(&m, View::SouthEast, Face::South, [fx, fy, 1.0]);
        assert_eq!(at(0.25, 0.75), shaded(RED, Face::South));
        assert_eq!(at(0.75, 0.75), shaded(GREEN, Face::South));
        assert_eq!(at(0.25, 0.25), shaded(BLUE, Face::South));
        assert_eq!(at(0.75, 0.25), shaded(YELLOW, Face::South));
    }

    #[test]
    fn convention_on_up_face() {
        // Up: u along +x, v along +z (north at the top). Seen from the south-east, +x is to the
        // right and +z (south) is towards the viewer.
        let m = quad_box(Face::Up, 0);
        let at = |fx, fz| seen(&m, View::SouthEast, Face::Up, [fx, 1.0, fz]);
        assert_eq!(at(0.25, 0.25), shaded(RED, Face::Up));
        assert_eq!(at(0.75, 0.25), shaded(GREEN, Face::Up));
        assert_eq!(at(0.25, 0.75), shaded(BLUE, Face::Up));
        assert_eq!(at(0.75, 0.75), shaded(YELLOW, Face::Up));
    }

    #[test]
    fn convention_on_other_sides() {
        // North: u along -x. Seen from the north-west, -x is to the right.
        let m = quad_box(Face::North, 0);
        let at = |fx, fy| seen(&m, View::NorthWest, Face::North, [fx, fy, 0.0]);
        assert_eq!(at(0.75, 0.75), shaded(RED, Face::North));
        assert_eq!(at(0.25, 0.75), shaded(GREEN, Face::North));
        // East: u along -z. Seen from the south-east, -z is to the right.
        let m = quad_box(Face::East, 0);
        let at = |fz, fy| seen(&m, View::SouthEast, Face::East, [1.0, fy, fz]);
        assert_eq!(at(0.75, 0.75), shaded(RED, Face::East));
        assert_eq!(at(0.25, 0.75), shaded(GREEN, Face::East));
        // West: u along +z. Seen from the north-west, +z is to the right.
        let m = quad_box(Face::West, 0);
        let at = |fz, fy| seen(&m, View::NorthWest, Face::West, [0.0, fy, fz]);
        assert_eq!(at(0.25, 0.75), shaded(RED, Face::West));
        assert_eq!(at(0.75, 0.75), shaded(GREEN, Face::West));
    }

    #[test]
    fn rotation_is_clockwise_for_the_viewer() {
        // Turning the image 90 degrees clockwise moves the top-left (red) to the top-right.
        let m = quad_box(Face::South, 90);
        let at = |fx, fy| seen(&m, View::SouthEast, Face::South, [fx, fy, 1.0]);
        assert_eq!(at(0.75, 0.75), shaded(RED, Face::South));
        assert_eq!(at(0.75, 0.25), shaded(GREEN, Face::South));
        assert_eq!(at(0.25, 0.25), shaded(YELLOW, Face::South));
        assert_eq!(at(0.25, 0.75), shaded(BLUE, Face::South));
        let m = quad_box(Face::South, 180);
        let at = |fx, fy| seen(&m, View::SouthEast, Face::South, [fx, fy, 1.0]);
        assert_eq!(at(0.75, 0.25), shaded(RED, Face::South));
        let m = quad_box(Face::South, 270);
        let at = |fx, fy| seen(&m, View::SouthEast, Face::South, [fx, fy, 1.0]);
        assert_eq!(at(0.25, 0.25), shaded(RED, Face::South));
    }

    #[test]
    fn uv_selects_part_of_the_image_and_strips_use_the_top_square() {
        let mut faces = Face::ALL.map(|_| ModelFace::new("quad"));
        // The right half of the image across the whole face.
        faces[Face::South.index()].uv = [8.0, 0.0, 16.0, 16.0];
        let m = Model::cube(faces, Material::plain(Opacity::Opaque));
        let at = |fx, fy| seen(&m, View::SouthEast, Face::South, [fx, fy, 1.0]);
        assert_eq!(at(0.25, 0.75), shaded(GREEN, Face::South));
        assert_eq!(at(0.25, 0.25), shaded(YELLOW, Face::South));
        // A strip of two frames: only the top square counts.
        let strip = Texture {
            width: 1,
            height: 2,
            pixels: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let m = Model::cube(
            Face::ALL.map(|_| ModelFace::new("strip")),
            Material::plain(Opacity::Opaque),
        );
        let image = draw_model(&m, View::SouthEast, SIZE, &|_| Some(strip.clone()));
        let p = project(View::SouthEast, SIZE, [8.0, 8.0, 16.0]);
        assert_eq!(pixel(&image, p), shaded(RED, Face::South));
    }

    #[test]
    fn overlay_and_tint() {
        let overlay_texture = Texture {
            width: 2,
            height: 1,
            // Left texel masked on (grey), right texel off (alpha 0, dark).
            pixels: vec![200, 200, 200, 255, 10, 20, 30, 0],
        };
        let mut faces = Face::ALL.map(|_| ModelFace::new("o"));
        for f in faces.iter_mut() {
            f.overlay = Some(Rgb([1, 2, 3]));
            f.tint = Tint::Fixed(Rgb([255, 128, 0]));
        }
        let m = Model::cube(faces, Material::plain(Opacity::Cutout));
        let image = draw_model(&m, View::SouthEast, SIZE, &|_| {
            Some(overlay_texture.clone())
        });
        let left = project(View::SouthEast, SIZE, [4.0, 8.0, 16.0]);
        let right = project(View::SouthEast, SIZE, [12.0, 8.0, 16.0]);
        // Tinted and opaque where the mask is set; opaque and untinted elsewhere.
        assert_eq!(pixel(&image, left), [160, 80, 0, 255]);
        assert_eq!(pixel(&image, right), [8, 16, 24, 255]);
    }

    #[test]
    fn tint_multiplies_plain_faces() {
        let mut faces = Face::ALL.map(|_| ModelFace::new("w"));
        for f in faces.iter_mut() {
            f.tint = Tint::Water;
        }
        let m = Model::cube(faces, Material::plain(Opacity::Opaque));
        let image = draw_model(&m, View::SouthEast, SIZE, &|_| {
            Some(flat([255, 255, 255, 255]))
        });
        let top = pixel(&image, project(View::SouthEast, SIZE, [8.0, 16.0, 8.0]));
        assert_eq!(top, [0x44, 0xaf, 0xf5, 255]);
    }

    #[test]
    fn same_scale_and_deterministic() {
        let m = colour_box();
        let a = draw_model(&m, View::NorthWest, 64, &colour_lookup);
        let b = draw_model(&m, View::NorthWest, 64, &colour_lookup);
        assert_eq!(a, b);
        assert_eq!(a.len(), 64 * 64 * 4);
        // The cube fits with a margin: the first and last rows and columns stay clear.
        for i in 0..64usize {
            for (x, y) in [(i, 0), (i, 63), (0, i), (63, i)] {
                assert_eq!(a[(y * 64 + x) * 4 + 3], 0, "edge pixel {x},{y}");
            }
        }
    }

    /// A quad in the plane z = 8 facing South, covering the whole block face.
    fn south_quad(material: Material) -> Model {
        let corners = [
            [0.0, 16.0, 8.0],
            [16.0, 16.0, 8.0],
            [16.0, 0.0, 8.0],
            [0.0, 0.0, 8.0],
        ];
        Model {
            parts: vec![Part::quad(corners, ModelFace::new("quad"), material)],
            fallback: false,
        }
    }

    fn shaded_quad(c: [u8; 3]) -> [u8; 4] {
        [0, 1, 2]
            .map(|k| (f32::from(c[k]) * QUAD_SHADE).round() as u8)
            .into_iter()
            .chain([255])
            .collect::<Vec<u8>>()
            .try_into()
            .unwrap()
    }

    #[test]
    fn quad_shows_its_colours_and_is_mirrored_from_behind() {
        let m = south_quad(Material::plain(Opacity::Opaque));
        // From the south-east the front is seen, +x to the right.
        let image = draw_model(&m, View::SouthEast, SIZE, &quad_lookup);
        let at = |fx: f32, fy: f32| {
            pixel(
                &image,
                project(View::SouthEast, SIZE, [fx * 16.0, fy * 16.0, 8.0]),
            )
        };
        assert_eq!(at(0.25, 0.75), shaded_quad(RED));
        assert_eq!(at(0.75, 0.75), shaded_quad(GREEN));
        assert_eq!(at(0.25, 0.25), shaded_quad(BLUE));
        assert_eq!(at(0.75, 0.25), shaded_quad(YELLOW));
        // From the north-west the back is seen, with +x to the left: mirrored.
        let image = draw_model(&m, View::NorthWest, SIZE, &quad_lookup);
        let at = |fx: f32, fy: f32| {
            pixel(
                &image,
                project(View::NorthWest, SIZE, [fx * 16.0, fy * 16.0, 8.0]),
            )
        };
        assert_eq!(at(0.75, 0.75), shaded_quad(RED));
        assert_eq!(at(0.25, 0.75), shaded_quad(GREEN));
        assert_eq!(at(0.75, 0.25), shaded_quad(BLUE));
        assert_eq!(at(0.25, 0.25), shaded_quad(YELLOW));
        // Outside the quad's outline nothing is drawn.
        assert_eq!(pixel(&image, (0, 0))[3], 0);
    }

    #[test]
    fn quad_cutout_and_tint() {
        let tex = Texture {
            width: 2,
            height: 1,
            pixels: vec![200, 200, 200, 255, 10, 20, 30, 0],
        };
        let mut m = south_quad(Material::plain(Opacity::Cutout));
        let Shape::Quad { face, .. } = &mut m.parts[0].shape else {
            panic!("a quad");
        };
        face.tint = Tint::Fixed(Rgb([255, 128, 0]));
        let image = draw_model(&m, View::SouthEast, SIZE, &|_| Some(tex.clone()));
        let left = pixel(&image, project(View::SouthEast, SIZE, [4.0, 8.0, 8.0]));
        let right = pixel(&image, project(View::SouthEast, SIZE, [12.0, 8.0, 8.0]));
        // Tinted where solid (shade 0.9), clear where alpha is 0.
        assert_eq!(left, [180, 90, 0, 255]);
        assert_eq!(right[3], 0);
    }

    #[test]
    fn quad_edge_on_is_invisible() {
        // A vertical quad whose plane contains the horizontal view direction is not drawn.
        for view in [View::SouthEast, View::NorthWest] {
            let f = Camera::new(view, SIZE).forward;
            let n = f[0].hypot(f[2]);
            let (dx, dz) = (8.0 * f[0] / n, 8.0 * f[2] / n);
            let edge = Part::quad(
                [
                    [8.0 - dx, 16.0, 8.0 - dz],
                    [8.0 + dx, 16.0, 8.0 + dz],
                    [8.0 + dx, 0.0, 8.0 + dz],
                    [8.0 - dx, 0.0, 8.0 - dz],
                ],
                ModelFace::new("quad"),
                Material::plain(Opacity::Opaque),
            );
            let m = Model {
                parts: vec![edge],
                fallback: false,
            };
            let image = draw_model(&m, view, SIZE, &quad_lookup);
            assert!(image.chunks(4).all(|p| p[3] == 0), "{view:?}");
        }
    }

    #[test]
    fn views_are_turned_off_the_diagonals() {
        // The two planes of a cross have their own colours; both show in each view.
        let mut model = Model {
            parts: cross(16.0, &ModelFace::new("c0"))
                .into_iter()
                .map(|shape| Part {
                    shape,
                    material: Material::plain(Opacity::Opaque),
                })
                .collect(),
            fallback: false,
        };
        let Shape::Quad { face, .. } = &mut model.parts[1].shape else {
            panic!("a quad");
        };
        face.image = "c1".to_string();
        for view in [View::SouthEast, View::NorthWest] {
            let image = draw_model(&model, view, SIZE, &colour_lookup);
            let count = |colour: [u8; 3]| {
                image
                    .chunks(4)
                    .filter(|p| p[..3] == shaded_quad(colour)[..3] && p[3] == 255)
                    .count()
            };
            // An edge-on plane would be a line of a few pixels; turned by 20 degrees it is a band.
            assert!(count(COLOURS[0]) > 150, "{view:?} first plane");
            assert!(count(COLOURS[1]) > 150, "{view:?} second plane");
        }
    }
}
