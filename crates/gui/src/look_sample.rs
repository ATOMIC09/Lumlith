//! The sample picture of a look: the same pond at dusk for every look, above the row of looks
//! or, where the column has no room for it, in a box beside the row.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, Id, LayerId, Order, Painter, Rect, StrokeKind, TextureHandle,
    TextureOptions, Vec2, pos2, vec2,
};
use image::RgbaImage;
use image::imageops::FilterType;

use crate::look_row::{Look, Told};
use crate::{bar_panel, pixels, theme};

/// The size the picture is drawn at, in points.
pub const SIZE: Vec2 = vec2(280.0, 140.0);
/// The picture's corner radius.
const CORNER: u8 = 3;
/// Between the box's edge and the picture.
const PADDING: f32 = 6.0;
/// From the box to the column.
const GAP: f32 = 6.0;
/// How far the box begins above the row.
const ABOVE_ROW: f32 = 9.0;

/// The view a picture is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The 3D view.
    Box,
    /// The isometric view.
    Isometric,
}

/// The picture's file, built into the program.
fn file(view: View, look: Look) -> &'static [u8] {
    match (view, look) {
        (View::Box, Look::Preview) => include_bytes!("../assets/looks/3d-preview.jpg"),
        (View::Box, Look::Fancy) => include_bytes!("../assets/looks/3d-fancy.jpg"),
        (View::Box, Look::PathTracing) => include_bytes!("../assets/looks/3d-path.jpg"),
        (View::Isometric, Look::Preview) => include_bytes!("../assets/looks/iso-preview.jpg"),
        (View::Isometric, Look::Fancy) => include_bytes!("../assets/looks/iso-fancy.jpg"),
        (View::Box, Look::Vibrant) => include_bytes!("../assets/looks/3d-vibrant.jpg"),
        (View::Isometric, Look::PathTracing) => include_bytes!("../assets/looks/iso-path.jpg"),
        (View::Isometric, Look::Vibrant) => include_bytes!("../assets/looks/iso-vibrant.jpg"),
    }
}

/// The look to picture: that of the word under the pointer, else of the one in focus, else the
/// chosen one. A dimmed row has only its chosen one.
pub fn pictured(chosen: Look, told: Told, enabled: bool) -> Look {
    let chosen = told.clicked.unwrap_or(chosen);
    if !enabled {
        return chosen;
    }
    told.hovered.or(told.focused).unwrap_or(chosen)
}

/// Where the box lies beside `row`, left of the column that begins at `column`, within `window`.
pub fn box_rect(window: Rect, column: f32, row: Rect) -> Rect {
    let size = SIZE + Vec2::splat(2.0 * PADDING);
    let most = (window.max - size).max(window.min);
    let min = pos2(column - GAP - size.x, row.top() - ABOVE_ROW);
    Rect::from_min_size(min.clamp(window.min, most), size)
}

/// A picture as decoded, and its texture at the size last drawn.
#[derive(Clone)]
struct Held {
    decoded: Arc<RgbaImage>,
    texture: Option<TextureHandle>,
}

/// The texture of a picture at `size` physical pixels, so that it is sharp at any scale.
fn texture(ctx: &Context, view: View, look: Look, size: [u32; 2]) -> Option<TextureHandle> {
    let id = Id::unique(("look sample", view == View::Isometric, look.mode() as u8));
    let mut held = match ctx.data(|d| d.get_temp::<Held>(id)) {
        Some(held) => held,
        None => Held {
            decoded: Arc::new(image::load_from_memory(file(view, look)).ok()?.into_rgba8()),
            texture: None,
        },
    };
    let wanted = size.map(|s| s as usize);
    if held
        .texture
        .as_ref()
        .is_none_or(|t| t.resolution() != wanted)
    {
        let [width, height] = size;
        let sized = image::imageops::resize(&*held.decoded, width, height, FilterType::CatmullRom);
        let image = egui::ColorImage::from_rgba_unmultiplied(wanted, &sized);
        held.texture = Some(ctx.load_texture("look sample", image, TextureOptions::LINEAR));
        ctx.data_mut(|d| d.insert_temp(id, held.clone()));
    }
    held.texture
}

/// Paints the picture with its left top at `min`.
pub fn paint(painter: &Painter, min: egui::Pos2, view: View, look: Look) {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let size = [SIZE.x, SIZE.y].map(|s| (s * ppp).round() as u32);
    let Some(texture) = texture(ctx, view, look, size) else {
        return;
    };
    let min = pos2(pixels::edge(ppp, min.x), pixels::edge(ppp, min.y));
    let rect = Rect::from_min_size(min, vec2(size[0] as f32, size[1] as f32) / ppp);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let shape = egui::epaint::RectShape::filled(rect, CORNER, Color32::WHITE);
    painter.add(shape.with_texture(texture.id(), uv));
}

/// Paints the box with the picture over everything; it takes no clicks. Returns where it lies.
pub fn beside(ctx: &Context, column: f32, row: Rect, view: View, look: Look) -> Rect {
    let rect = box_rect(ctx.content_rect(), column, row);
    let layer = LayerId::new(Order::Tooltip, Id::unique("look sample box"));
    let painter = ctx.layer_painter(layer);
    let rect = pixels::rect(ctx.pixels_per_point(), rect);
    let border = bar_panel::border(ctx.pixels_per_point());
    painter.rect(rect, CORNER, theme::BAR, border, StrokeKind::Inside);
    paint(&painter, rect.min + Vec2::splat(PADDING), view, look);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look_row::{BOX_LOOKS, ISO_LOOKS};

    #[test]
    fn the_pointer_comes_before_the_focus_and_the_focus_before_the_choice() {
        let (quick, traced) = (Look::Preview, Look::PathTracing);
        let mut told = Told::default();
        assert_eq!(pictured(traced, told, true), traced);
        told.focused = Some(quick);
        assert_eq!(pictured(traced, told, true), quick);
        told.hovered = Some(traced);
        assert_eq!(pictured(quick, told, true), traced);
        // A dimmed row shows its own look, whatever is under the pointer.
        assert_eq!(pictured(quick, told, false), quick);
        let asked = Told {
            clicked: Some(quick),
            ..Told::default()
        };
        assert_eq!(pictured(traced, asked, true), quick);
    }

    #[test]
    fn the_box_lies_beside_the_column_within_the_window() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
        let row = Rect::from_min_size(pos2(500.0, 92.0), vec2(280.0, 32.0));
        let rect = box_rect(window, 480.0, row);
        assert_eq!(
            rect,
            Rect::from_min_max(pos2(182.0, 83.0), pos2(474.0, 235.0))
        );
        let low = row.translate(vec2(0.0, 390.0));
        assert_eq!(box_rect(window, 480.0, low).bottom(), 500.0);
        assert_eq!(box_rect(window, 200.0, row).left(), 0.0);
    }

    #[test]
    fn every_picture_is_read_at_each_display_scale() {
        let ctx = Context::default();
        for (view, looks) in [
            (View::Box, &BOX_LOOKS[..]),
            (View::Isometric, &ISO_LOOKS[..]),
        ] {
            for &(look, _) in looks {
                for size in [[280, 140], [420, 210]] {
                    let texture = texture(&ctx, view, look, size).unwrap();
                    assert_eq!(texture.resolution(), size.map(|s| s as usize));
                }
                let decoded = image::load_from_memory(file(view, look)).unwrap();
                assert_eq!((decoded.width(), decoded.height()), (560, 280));
            }
        }
    }
}
