//! What a chosen hit puts on the picture: points, tinted chunks and the ring.

use std::collections::HashSet;

use eframe::egui::{
    self, Color32, ColorImage, Painter, Pos2, Rect, Stroke, TextureOptions, pos2, vec2,
};
use world::ChunkPos;

use crate::theme;

/// The diameter of a place's point, with its dark edge.
const POINT: f32 = 7.0;
/// The radius of the chosen place's ring, to the middle of its accent line.
const RING: f32 = 9.5;
/// How far the ring reaches from its middle, its dark edge included.
pub const REACH: f32 = RING + 3.0;
/// The height of a place whose height is not known, and of the tinted chunks.
pub const GROUND: i32 = 63;
/// The share of the accent over a tinted chunk.
const TINT: u8 = 89;
/// The least side of a tinted chunk, in points.
const LEAST: f32 = 2.0;

/// What is to be marked.
#[derive(Default)]
pub struct Marks<'a> {
    /// Places shown as points: x, y, z.
    pub points: &'a [[i32; 3]],
    /// Chunks that are tinted in place of points.
    pub chunks: &'a [(ChunkPos, u32)],
    /// The chosen place.
    pub ring: Option<[i32; 3]>,
}

/// The picture of one point, made once for each display scale.
#[derive(Default)]
pub struct Dot(Option<(f32, egui::TextureHandle)>);

/// A dot `side` pixels across: the accent with a dark edge of one point.
fn dot(side: usize, edge: f32) -> ColorImage {
    let radius = side as f32 / 2.0;
    let pixels = (0..side * side)
        .map(|i| {
            let [x, y] = [i % side, i / side].map(|v| v as f32 + 0.5 - radius);
            let from = x.hypot(y);
            let cover = |r: f32| (r - from + 0.5).clamp(0.0, 1.0);
            let inner = cover(radius - edge);
            let mix = |a: u8, d: u8| (f32::from(d) + (f32::from(a) - f32::from(d)) * inner) as u8;
            let (a, d) = (theme::ACCENT, theme::DARK);
            let alpha = (cover(radius) * 255.0) as u8;
            Color32::from_rgba_unmultiplied(
                mix(a.r(), d.r()),
                mix(a.g(), d.g()),
                mix(a.b(), d.b()),
                alpha,
            )
        })
        .collect();
    ColorImage::new([side, side], pixels)
}

impl Dot {
    fn get(&mut self, ctx: &egui::Context) -> (egui::TextureId, f32) {
        let ppp = ctx.pixels_per_point();
        let side = (POINT * ppp).round().max(3.0);
        let held = self.0.take().filter(|h| h.0 == ppp);
        let held = held.unwrap_or_else(|| {
            let image = dot(side as usize, ppp);
            (
                ppp,
                ctx.load_texture("find point", image, TextureOptions::LINEAR),
            )
        });
        let id = held.1.id();
        self.0 = Some(held);
        (id, side / ppp)
    }
}

impl Marks<'_> {
    /// Draws the tint and the points within `clip`; `place` gives where a point of the world is
    /// on the screen. The ring is apart, as it lies over the pins.
    pub fn paint(
        &self,
        painter: &Painter,
        clip: Rect,
        dot: &mut Dot,
        place: impl Fn([f64; 3]) -> Pos2,
    ) {
        self.tint(painter, clip, &place);
        if !self.points.is_empty() {
            let ppp = painter.ctx().pixels_per_point();
            let (texture, side) = dot.get(painter.ctx());
            let around = clip.expand(side);
            let mut mesh = egui::Mesh::with_texture(texture);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let mut taken = HashSet::new();
            for &[x, y, z] in self.points {
                let at = place(top_of([x, y, z]));
                if !around.contains(at) {
                    continue;
                }
                let min = snap(at - vec2(side, side) / 2.0, ppp);
                // Blocks above one another share a point.
                if taken.insert([min.x.to_bits(), min.y.to_bits()]) {
                    let rect = Rect::from_min_size(min, vec2(side, side));
                    mesh.add_rect_with_uv(rect, uv, Color32::WHITE);
                }
            }
            painter.add(mesh);
        }
    }

    /// Draws the ring of the chosen place.
    pub fn paint_ring(&self, painter: &Painter, place: impl Fn([f64; 3]) -> Pos2) {
        if let Some(at) = self.ring {
            let at = snap(place(top_of(at)), painter.ctx().pixels_per_point());
            let [r, g, b] = [theme::ACCENT.r(), theme::ACCENT.g(), theme::ACCENT.b()];
            let inside = Color32::from_rgba_unmultiplied(r, g, b, 64);
            painter.circle_filled(at, RING, inside);
            painter.circle_stroke(at, RING + 2.25, Stroke::new(1.5, theme::DARK));
            painter.circle_stroke(at, RING, Stroke::new(3.0, theme::ACCENT));
        }
    }

    fn tint(&self, painter: &Painter, clip: Rect, place: &impl Fn([f64; 3]) -> Pos2) {
        let Some(&(first, _)) = self.chunks.first() else {
            return;
        };
        let [r, g, b] = [theme::ACCENT.r(), theme::ACCENT.g(), theme::ACCENT.b()];
        let colour = Color32::from_rgba_unmultiplied(r, g, b, TINT);
        // Both views show the ground without perspective, so three points give all the others
        // and tens of thousands of chunks cost little.
        const FAR: f64 = 1024.0;
        let base = [first.x, first.z].map(|c| f64::from(c) * 16.0);
        let at = |x: f64, z: f64| place([x, f64::from(GROUND), z]);
        let origin = at(base[0], base[1]);
        let east = (at(base[0] + FAR, base[1]) - origin) / FAR as f32;
        let south = (at(base[0], base[1] + FAR) - origin) / FAR as f32;
        let screen = |x: i32, z: i32| {
            let [dx, dz] = [f64::from(x) - base[0], f64::from(z) - base[1]].map(|d| d as f32);
            origin + east * dx + south * dz
        };
        let extent = (east.abs() + south.abs()) * 16.0;
        let small = extent.x < LEAST || extent.y < LEAST;
        let mut mesh = egui::Mesh::default();
        // Chunks smaller than the least side are put on a grid of it, so that none lie over
        // one another and make the tint darker.
        let mut cells = HashSet::new();
        for (x, south_from, south_to) in runs(self.chunks) {
            if small {
                for z in south_from..south_to {
                    let middle = screen(x * 16 + 8, z * 16 + 8);
                    let cell = [middle.x, middle.y].map(|v| (v / LEAST).floor() as i32);
                    if clip.contains(middle) && cells.insert(cell) {
                        let [left, top] = cell.map(|c| c as f32 * LEAST);
                        let rect = Rect::from_min_size(pos2(left, top), vec2(LEAST, LEAST));
                        mesh.add_colored_rect(rect, colour);
                    }
                }
                continue;
            }
            let [x0, x1] = [x * 16, (x + 1) * 16];
            let [z0, z1] = [south_from * 16, south_to * 16];
            let corners = [
                screen(x0, z0),
                screen(x1, z0),
                screen(x1, z1),
                screen(x0, z1),
            ];
            if !clip.intersects(Rect::from_points(&corners)) {
                continue;
            }
            let start = mesh.vertices.len() as u32;
            for corner in corners {
                mesh.colored_vertex(corner, colour);
            }
            mesh.add_triangle(start, start + 1, start + 2);
            mesh.add_triangle(start, start + 2, start + 3);
        }
        painter.add(mesh);
    }
}

/// `p` on a whole physical pixel.
fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

/// The chunks as strips from north to south: x, the first z and the one past the last. They
/// come in order of position, so neighbours follow one another.
fn runs(chunks: &[(ChunkPos, u32)]) -> impl Iterator<Item = (i32, i32, i32)> {
    let joined = chunks.chunk_by(|a, b| a.0.x == b.0.x && b.0.z == a.0.z + 1);
    joined.filter_map(|run| {
        let (first, last) = (run.first()?.0, run.last()?.0);
        Some((first.x, first.z, last.z + 1))
    })
}

/// The middle of a block's top face, where it is seen.
fn top_of([x, y, z]: [i32; 3]) -> [f64; 3] {
    [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_chunks_make_one_strip() {
        let at = |x, z| (ChunkPos { x, z }, 1);
        let chunks = [at(0, 0), at(0, 1), at(0, 3), at(1, 4)];
        let strips: Vec<_> = runs(&chunks).collect();
        assert_eq!(strips, [(0, 0, 2), (0, 3, 4), (1, 4, 5)]);
    }

    #[test]
    fn a_dot_has_the_accent_inside_and_a_dark_edge() {
        let image = dot(7, 1.0);
        assert_eq!(image[(3, 3)], theme::ACCENT);
        assert_eq!(image[(0, 0)].a(), 0);
        assert!(image[(3, 0)].r() < 0x80);
    }
}
