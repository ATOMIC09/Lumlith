//! What egui paints over a view, put into a picture's pixels without the window: the shapes are
//! painted aside, tessellated as for the screen and their triangles filled here.

use eframe::egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use eframe::egui::{self, ColorImage, LayerId, Order, Painter, Rect};

use crate::save_picture::Pixels;

/// The steps of a pixel that corners are rounded to, as a graphics card does.
const STEPS: i64 = 256;

/// Painted shapes, ready for a picture of a view.
pub struct Layer {
    meshes: Vec<ClippedPrimitive>,
    /// The letters and the white pixel plain shapes take.
    atlas: ColorImage,
    ppp: f32,
    /// The screen's pixel where the picture begins.
    corner: [f32; 2],
}

impl Layer {
    /// Takes what `paint` paints, instead of having it shown, for a picture that begins at the
    /// screen's pixel `corner`. Only shapes that need no texture but the letters' are kept.
    pub fn painted(ctx: &egui::Context, corner: [f32; 2], paint: impl FnOnce(&Painter)) -> Layer {
        let id = LayerId::new(Order::Background, egui::Id::unique("picture layer"));
        paint(&ctx.layer_painter(id));
        let list = ctx.graphics_mut(|g| std::mem::take(g.entry(id)));
        let ppp = ctx.pixels_per_point();
        Layer {
            meshes: ctx.tessellate(list.all_entries().cloned().collect(), ppp),
            atlas: ctx.fonts(|f| f.image()),
            ppp,
            corner,
        }
    }

    /// Puts the shapes over the picture.
    pub fn draw(&self, picture: &mut Pixels) {
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in &self.meshes
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            if mesh.texture_id != egui::TextureId::default() {
                continue;
            }
            let clip = self.clip(*clip_rect, picture.size);
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let corners = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
                self.fill(picture, clip, corners);
            }
        }
    }

    /// The pixels of the picture within `rect` of the screen: left, top, right, bottom.
    fn clip(&self, rect: Rect, size: [u32; 2]) -> [i64; 4] {
        let edge = |v: f32, axis: usize| {
            let at = (v * self.ppp).round() - self.corner[axis];
            (at as i64).clamp(0, i64::from(size[axis]))
        };
        [
            edge(rect.left(), 0),
            edge(rect.top(), 1),
            edge(rect.right(), 0),
            edge(rect.bottom(), 1),
        ]
    }

    /// Fills the pixels whose middle lies in a triangle; of two that share an edge through a
    /// middle only one takes it.
    fn fill(&self, picture: &mut Pixels, clip: [i64; 4], mut corners: [Vertex; 3]) {
        let fixed = |v: &Vertex| {
            let at = [v.pos.x, v.pos.y];
            [0, 1].map(|i| {
                (f64::from(at[i] * self.ppp - self.corner[i]) * STEPS as f64).round() as i64
            })
        };
        let cross = |a: [i64; 2], b: [i64; 2], p: [i64; 2]| {
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
        };
        let mut at = corners.each_ref().map(fixed);
        let mut area = cross(at[0], at[1], at[2]);
        if area < 0 {
            at.swap(1, 2);
            corners.swap(1, 2);
            area = -area;
        }
        if area == 0 {
            return;
        }
        // The edge opposite each corner, and whether it is a top or a left one.
        let edges = [[at[1], at[2]], [at[2], at[0]], [at[0], at[1]]];
        let owns = edges.map(|[a, b]| b[1] < a[1] || (b[1] == a[1] && b[0] > a[0]));
        let low = |i: usize| at.iter().map(|c| c[i]).min().unwrap_or(0) / STEPS - 1;
        let high = |i: usize| at.iter().map(|c| c[i]).max().unwrap_or(0) / STEPS + 1;
        let width = picture.size[0] as usize;
        for y in low(1).max(clip[1])..high(1).min(clip[3]) {
            for x in low(0).max(clip[0])..high(0).min(clip[2]) {
                let middle = [x * STEPS + STEPS / 2, y * STEPS + STEPS / 2];
                let sides = edges.map(|[a, b]| cross(a, b, middle));
                if (0..3).any(|i| sides[i] < 0 || (sides[i] == 0 && !owns[i])) {
                    continue;
                }
                let weights = sides.map(|s| s as f32 / area as f32);
                let mix = |of: &dyn Fn(&Vertex) -> f32| -> f32 {
                    (0..3).map(|i| weights[i] * of(&corners[i])).sum()
                };
                let texel = self.sample([mix(&|v| v.uv.x), mix(&|v| v.uv.y)]);
                // Premultiplied colours, so what is under is only dimmed by the alpha.
                let source: [f32; 4] = std::array::from_fn(|c| {
                    mix(&|v| f32::from(v.color.to_array()[c])) * texel[c] / 255.0
                });
                let to = (y as usize * width + x as usize) * 3;
                let under = 1.0 - source[3] / 255.0;
                for (byte, colour) in picture.rgb[to..to + 3].iter_mut().zip(source) {
                    *byte = (colour + f32::from(*byte) * under).round() as u8;
                }
            }
        }
    }

    /// The atlas at `uv`, between its nearest pixels.
    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        let size = self.atlas.resolution();
        let at = [0, 1].map(|i| uv[i] * size[i] as f32 - 0.5);
        let share = at.map(|v| v - v.floor());
        let mut sum = [0.0; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let held = |v: f32, step: i64, i: usize| {
                (v.floor() as i64 + step).clamp(0, size[i] as i64 - 1) as usize
            };
            let pixel = self.atlas.pixels()[held(at[1], dy, 1) * size[0] + held(at[0], dx, 0)];
            let part = |s: f32, step: i64| if step == 0 { 1.0 - s } else { s };
            let weight = part(share[0], dx) * part(share[1], dy);
            for (sum, value) in sum.iter_mut().zip(pixel.to_array()) {
                *sum += weight * f32::from(value);
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests;
