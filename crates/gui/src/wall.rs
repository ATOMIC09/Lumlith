//! The wall of worlds: drawing, pointer, keyboard focus and scrolling.

use std::time::SystemTime;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontFamily, FontId, Galley, Id, Key, Mesh, Painter, Pos2, Rect,
    Shape, Stroke, StrokeKind, TextFormat, pos2, vec2,
};
use project::WorldEntry;

use crate::dates::local_date_text;
use crate::fonts::SEMIBOLD;
use crate::layout::{Wall, layout};
use crate::pictures::Pictures;
use crate::theme;

/// What the wall keeps between frames.
#[derive(Default)]
pub struct WallView {
    scroll: f32,
    focus: Option<usize>,
}

impl WallView {
    /// Draws the wall over the whole of `ui`; true while something is still changing.
    pub fn show(&mut self, ui: &mut egui::Ui, worlds: &[WorldEntry], pictures: &Pictures) -> bool {
        let screen = ui.max_rect();
        let wall = layout(worlds.len(), screen.width(), screen.height());
        let ctx = ui.ctx().clone();
        self.input(&ctx, &wall, worlds.len(), screen.height());

        let painter = ui.painter();
        painter.rect_filled(screen, 0.0, theme::BACKGROUND);
        let offset = screen.min.to_vec2() - vec2(0.0, self.scroll);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let now = ctx.input(|i| i.time);
        let mut changing =
            ctx.input(|i| i.is_scrolling() || i.smooth_scroll_delta() != egui::Vec2::ZERO);

        for (index, world) in worlds.iter().enumerate() {
            let rect = wall.tiles[index].translate(offset);
            if !rect.intersects(screen) {
                continue;
            }
            let hovered = pointer.is_some_and(|p| rect.contains(p));
            if hovered {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let lit = hovered || self.focus == Some(index);
            let light =
                ctx.animate_bool_with_time(Id::unique(("tile", index)), lit, theme::HOVER_SECONDS);
            changing |= light != f32::from(u8::from(lit));

            painter.rect_filled(rect, theme::CORNER, theme::TILE);
            if let Some(picture) = pictures.get(index) {
                let alpha = (((now - picture.since) as f32) / theme::FADE_SECONDS).clamp(0.0, 1.0);
                if alpha < 1.0 {
                    changing = true;
                    ctx.request_repaint();
                }
                let shape = egui::epaint::RectShape::filled(
                    rect,
                    theme::CORNER,
                    Color32::WHITE.gamma_multiply(alpha),
                )
                .with_texture(picture.id, cover(picture.aspect, rect));
                painter.add(shape);
            }
            painter.add(gradient(rect, egui::lerp(0.78..=0.62, light)));
            texts(painter, rect, world, index == 0);
            if light > 0.0 {
                painter.rect_stroke(
                    rect,
                    theme::CORNER,
                    Stroke::new(theme::FOCUS_LINE, theme::ACCENT.gamma_multiply(light)),
                    StrokeKind::Inside,
                );
            }
        }

        let drop = wall.tiles[worlds.len()].translate(offset);
        if drop.intersects(screen) {
            let text = if worlds.is_empty() {
                "No worlds found. Drop a world folder here"
            } else {
                "Drop a world folder here"
            };
            drop_tile(painter, drop, text);
        }
        changing
    }

    /// Moves the focus by keys and the page by the wheel.
    fn input(&mut self, ctx: &egui::Context, wall: &Wall, worlds: usize, height: f32) {
        let (presses, wheel) = ctx.input(|i| {
            let presses: Vec<(Key, bool)> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, modifiers.shift)),
                    _ => None,
                })
                .collect();
            (presses, i.smooth_scroll_delta().y)
        });
        self.scroll -= wheel;
        for (key, shift) in presses {
            let Some(next) = next_focus(&wall.tiles[..worlds], self.focus, key, shift) else {
                continue;
            };
            self.focus = Some(next);
            let tile = wall.tiles[next];
            self.scroll = self.scroll.min(tile.min.y).max(tile.max.y - height);
        }
        self.scroll = self
            .scroll
            .clamp(0.0, (wall.height - height).max(0.0))
            .round();
    }
}

/// The tile a key moves the focus to; `None` if the key does not move it.
fn next_focus(tiles: &[Rect], focus: Option<usize>, key: Key, shift: bool) -> Option<usize> {
    let (count, forward) = (tiles.len(), !(key == Key::Tab && shift));
    let towards = match key {
        Key::Tab => None,
        Key::ArrowLeft => Some(vec2(-1.0, 0.0)),
        Key::ArrowRight => Some(vec2(1.0, 0.0)),
        Key::ArrowUp => Some(vec2(0.0, -1.0)),
        Key::ArrowDown => Some(vec2(0.0, 1.0)),
        _ => return None,
    };
    if count == 0 {
        return None;
    }
    let Some(from) = focus.filter(|&f| f < count) else {
        return Some(if forward { 0 } else { count - 1 });
    };
    let Some(way) = towards else {
        return Some((from + if forward { 1 } else { count - 1 }) % count);
    };
    let here = tiles[from];
    let across = vec2(way.y.abs(), way.x.abs());
    // Tiles that lie that way: the nearest first, then the one most in line.
    let rank = |i: usize| {
        let there = tiles[i];
        let step = if way.x + way.y > 0.0 {
            (there.min.to_vec2() - here.max.to_vec2()).dot(way)
        } else {
            (there.max.to_vec2() - here.min.to_vec2()).dot(way)
        };
        let beside = (there.center() - here.center()).dot(across).abs();
        let shared = there.max.to_vec2().dot(across) > here.min.to_vec2().dot(across)
            && there.min.to_vec2().dot(across) < here.max.to_vec2().dot(across);
        (step >= 0.0 && shared).then_some((step, beside))
    };
    (0..count)
        .filter(|&i| i != from)
        .filter_map(|i| rank(i).map(|r| (r, i)))
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))
        .map(|(_, i)| i)
}

/// The part of a picture that fills `rect` without being squeezed.
fn cover(aspect: f32, rect: Rect) -> Rect {
    let shape = rect.width() / rect.height();
    let part = if aspect > shape {
        vec2(shape / aspect, 1.0)
    } else {
        vec2(1.0, aspect / shape)
    };
    Rect::from_center_size(pos2(0.5, 0.5), part)
}

/// Black over the lower part of a tile, from nothing to `strength`.
fn gradient(rect: Rect, strength: f32) -> Shape {
    let tall = (rect.height() * 0.6).max(96.0).min(rect.height());
    let clear = Color32::TRANSPARENT;
    let dark = Color32::from_black_alpha((strength * 255.0).round() as u8);
    // Square corners: corners cut by hand would leave bright specks of picture.
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(rect.left(), rect.bottom() - tall), clear);
    mesh.colored_vertex(pos2(rect.right(), rect.bottom() - tall), clear);
    mesh.colored_vertex(rect.right_bottom(), dark);
    mesh.colored_vertex(rect.left_bottom(), dark);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    Shape::mesh(mesh)
}

/// One line of text, cut with `…` at `width`.
fn line(
    painter: &Painter,
    text: &str,
    size: f32,
    family: FontFamily,
    colour: Color32,
    width: f32,
) -> std::sync::Arc<Galley> {
    let format = TextFormat::simple(FontId::new(size, family), colour);
    let mut job = LayoutJob::single_section(text.to_string(), format);
    job.wrap = TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// The name and the date at the foot of a tile.
fn texts(painter: &Painter, rect: Rect, world: &WorldEntry, newest: bool) {
    let (name_size, date_size) = if newest { (28.0, 15.0) } else { (17.0, 13.0) };
    let width = rect.width() - 2.0 * theme::TEXT_LEFT;
    let left = rect.left() + theme::TEXT_LEFT;
    let mut bottom = rect.bottom() - theme::TEXT_BOTTOM;
    let mut put = |galley: std::sync::Arc<Galley>| {
        bottom -= galley.size().y;
        let at: Pos2 = pos2(left, bottom.round());
        painter.galley(at, galley, theme::TEXT);
    };
    if let Some(changed) = world.changed {
        let date = local_date_text(changed, SystemTime::now());
        put(line(
            painter,
            &date,
            date_size,
            FontFamily::Proportional,
            theme::QUIET,
            width,
        ));
    }
    let name = world.name.as_deref().unwrap_or(&world.folder);
    put(line(
        painter,
        name,
        name_size,
        FontFamily::Name(SEMIBOLD.into()),
        theme::TEXT,
        width,
    ));
}

/// A dashed line inside the edge and the text in the middle.
fn drop_tile(painter: &Painter, rect: Rect, text: &str) {
    // Half a point in, so that the line covers whole pixels.
    let inner = rect.shrink(8.5);
    let path = [
        inner.left_top(),
        inner.right_top(),
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
    ];
    painter.extend(Shape::dashed_line(
        &path,
        Stroke::new(1.0, theme::DASHED),
        6.0,
        4.0,
    ));
    let mut job = LayoutJob::simple(
        text.to_string(),
        FontId::proportional(15.0),
        theme::QUIET,
        (inner.width() - 16.0).max(0.0),
    );
    job.halign = egui::Align::Center;
    let galley = painter.layout_job(job);
    let at = pos2(rect.center().x, rect.center().y - galley.size().y / 2.0);
    painter.galley(at.round(), galley, theme::QUIET);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_the_focus() {
        let tiles = &layout(5, 1600.0, 1000.0).tiles[..5];
        assert_eq!(next_focus(tiles, None, Key::Tab, false), Some(0));
        assert_eq!(next_focus(tiles, None, Key::Tab, true), Some(4));
        assert_eq!(next_focus(tiles, Some(4), Key::Tab, false), Some(0));
        assert_eq!(next_focus(tiles, Some(0), Key::Tab, true), Some(4));
        assert_eq!(next_focus(tiles, Some(0), Key::Enter, false), None);
        let right = next_focus(tiles, Some(0), Key::ArrowRight, false).unwrap();
        assert!(tiles[right].left() > tiles[0].right());
        assert_eq!(
            next_focus(tiles, Some(right), Key::ArrowLeft, false),
            Some(0)
        );
        assert_eq!(next_focus(tiles, Some(0), Key::ArrowLeft, false), None);
        let down = next_focus(tiles, Some(0), Key::ArrowDown, false).unwrap();
        assert!(tiles[down].top() > tiles[0].bottom());
    }

    #[test]
    fn pictures_are_cropped_not_squeezed() {
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0));
        let uv = cover(2.0, wide);
        assert_eq!((uv.width(), uv.height()), (1.0, 0.5));
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let uv = cover(2.0, tall);
        assert_eq!((uv.width(), uv.height()), (0.5, 1.0));
    }
}
