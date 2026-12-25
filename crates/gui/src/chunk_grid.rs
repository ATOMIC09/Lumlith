//! The chunk grid over the map: where its lines lie, how strong they are and their painting.

use eframe::egui::{Color32, Mesh, Painter, Rect, pos2};
use map::MapLevel;

use crate::pixels;
use crate::view::MapView;

/// Blocks along a chunk's side.
const CHUNK: i32 = 16;
/// Points per chunk from which the lines have their usual strength.
const FULL: f64 = 32.0;
/// Points per chunk below which there are no lines.
const LEAST: f64 = 16.0;

/// The light and the dark colour of a line at `level` on a display of `ppp` pixels per point;
/// `None` where chunks are too small for lines.
pub fn strength(level: MapLevel, ppp: f32) -> Option<[Color32; 2]> {
    let block = level.pixels_per_block() as f64 / level.blocks_per_pixel() as f64;
    let chunk = f64::from(CHUNK) * block / f64::from(ppp);
    // Alphas of 30 and 40 per cent, or 15 and 22.
    let [light, dark] = if chunk >= FULL {
        [77, 102]
    } else if chunk >= LEAST {
        [38, 56]
    } else {
        return None;
    };
    Some([
        Color32::from_white_alpha(light),
        Color32::from_black_alpha(dark),
    ])
}

/// The chunk borders along `axis` (0 for x, 1 for z) as whole pixels of the shown view: each is
/// the first pixel of a chunk's first block. A light line `wide` pixels starts there and a dark
/// one as wide ends there; a border is given if either reaches into the view.
pub fn places(view: &MapView, axis: usize, wide: f64, now: f64) -> impl Iterator<Item = f64> {
    let size = f64::from(view.size()[axis]);
    // A pixel more on each side for the rounding; what stays outside is filtered out.
    let margin = (wide + 1.0) as f32;
    let first = view.point_at([-margin; 2], now)[axis];
    let last = view.point_at([size as f32 + margin; 2], now)[axis];
    let side = f64::from(CHUNK);
    let chunks = (first / side).floor() as i32..=(last / side).ceil() as i32;
    chunks
        .map(move |k| view.pixel_of([f64::from(k) * side; 2], now)[axis].round())
        .filter(move |&p| p + wide > 0.0 && p - wide < size)
}

/// Draws the lines over the map, whose first pixel is at `corner` in physical pixels; false if
/// there are none at this zoom.
pub fn paint(painter: &Painter, view: &MapView, corner: [f32; 2], ppp: f32, now: f64) -> bool {
    let Some([light, dark]) = strength(view.level(), ppp) else {
        return false;
    };
    let wide = f64::from((pixels::width(ppp, 1.0) * ppp).round());
    let size = view.size();
    let point = |axis: usize, pixel: f64| (f64::from(corner[axis]) + pixel) as f32 / ppp;
    // One mesh for all lines: its edges are not feathered, so whole pixels stay sharp.
    let mut mesh = Mesh::default();
    for axis in 0..2 {
        let across = 1 - axis;
        let ends = [0.0, f64::from(size[across])].map(|p| point(across, p));
        for border in places(view, axis, wide, now) {
            for (from, colour) in [(border - wide, dark), (border, light)] {
                let [a, b] = [from, from + wide].map(|p| point(axis, p));
                let line = if axis == 0 {
                    Rect::from_min_max(pos2(a, ends[0]), pos2(b, ends[1]))
                } else {
                    Rect::from_min_max(pos2(ends[0], a), pos2(ends[1], b))
                };
                mesh.add_colored_rect(line, colour);
            }
        }
    }
    painter.add(mesh);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [1001, 700];

    fn level(pixels_per_block: usize) -> MapLevel {
        MapLevel::new(1, pixels_per_block).unwrap()
    }

    /// Every chunk border that reaches into the view, found by trying far more than are in it.
    fn expected(view: &MapView, axis: usize, wide: f64) -> Vec<f64> {
        let middle = (view.centre()[axis] / 16.0).floor() as i32;
        let size = f64::from(view.size()[axis]);
        (middle - 200..=middle + 200)
            .map(|k| view.pixel_of([f64::from(k * 16); 2], 0.0)[axis])
            .filter(|&p| p + wide > 0.0 && p - wide < size)
            .collect()
    }

    #[test]
    fn lines_lie_on_every_chunk_border_in_view() {
        for ppb in [1, 2, 16] {
            for centre in [[0, 0], [12_345, 678], [-12_345, -678], [-7, 9]] {
                let mut view = MapView::new(level(ppb), centre, SIZE);
                // Shifts that put borders on and beside the edges of the view.
                for _ in 0..40 {
                    view.drag([1.0, 1.0]);
                    for (axis, wide) in [(0, 1.0), (1, 1.0), (0, 2.0), (1, 2.0)] {
                        let lines: Vec<f64> = places(&view, axis, wide, 0.0).collect();
                        assert_eq!(lines, expected(&view, axis, wide), "{ppb} {centre:?}");
                        assert!(!lines.is_empty());
                        for p in lines {
                            let block = view.point_at([p as f32; 2], 0.0)[axis];
                            assert_eq!(block.rem_euclid(16.0), 0.0, "{ppb} {centre:?} {p}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_border_at_either_edge_is_not_left_out() {
        // The view begins at block 0 and ends at block 64.
        let view = MapView::new(level(1), [32, 32], [64, 64]);
        let lines: Vec<f64> = places(&view, 0, 1.0, 0.0).collect();
        // The dark line of the border at 64 is the view's last pixel.
        assert_eq!(lines, [0.0, 16.0, 32.0, 48.0, 64.0]);
    }

    #[test]
    fn lines_stay_on_whole_pixels_while_the_view_glides() {
        let mut view = MapView::new(level(2), [-100, 50], SIZE);
        view.zoom(1, [300.0, 200.0], 0.0);
        assert!(view.moving(0.05));
        for p in places(&view, 0, 1.0, 0.05) {
            assert_eq!(p.fract(), 0.0);
            // Within the rounding of the border.
            let block = view.point_at([p as f32; 2], 0.05)[0];
            assert!((block - (block / 16.0).round() * 16.0).abs() < 1.0);
        }
    }

    #[test]
    fn strength_goes_by_the_chunk_in_points() {
        let full = Some([
            Color32::from_white_alpha(77),
            Color32::from_black_alpha(102),
        ]);
        let faint = Some([Color32::from_white_alpha(38), Color32::from_black_alpha(56)]);
        // Pixels per block at each display scale: none, faint, usual.
        for (ppp, none, weak, usual) in [(1.0, 0, 1, 2), (1.5, 1, 2, 4), (2.0, 1, 2, 4)] {
            if none > 0 {
                assert_eq!(strength(level(none), ppp), None, "{ppp}");
            }
            assert_eq!(strength(level(weak), ppp), faint, "{ppp}");
            assert_eq!(strength(level(usual), ppp), full, "{ppp}");
        }
        assert_eq!(strength(MapLevel::new(2, 1).unwrap(), 1.0), None);
    }

    #[test]
    fn painted_lines_are_whole_pixels_of_the_width() {
        for (ppp, width) in [(1.0, 1.0), (1.5, 2.0), (2.0, 2.0)] {
            let ctx = eframe::egui::Context::default();
            let view = MapView::new(level(4), [-20, 30], [320, 200]);
            let mut output = ctx.run_ui(Default::default(), |ui| {
                assert!(paint(ui.painter(), &view, [30.0, 60.0], ppp, 0.0));
            });
            output.textures_delta.clear();
            let meshes: Vec<&Mesh> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    eframe::egui::Shape::Mesh(mesh) => Some(mesh.as_ref()),
                    _ => None,
                })
                .collect();
            assert_eq!(meshes.len(), 1);
            for line in meshes[0].vertices.chunks(4) {
                let mut bounds = Rect::NOTHING;
                for v in line {
                    let pixel = [v.pos.x * ppp, v.pos.y * ppp];
                    assert!(pixel.iter().all(|p| (p - p.round()).abs() < 1e-3));
                    bounds.extend_with(v.pos);
                }
                let narrow = bounds.width().min(bounds.height()) * ppp;
                assert!((narrow - width).abs() < 1e-3, "{ppp} {narrow}");
            }
        }
    }
}
