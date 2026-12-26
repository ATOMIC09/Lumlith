//! What one tile of the wall shows: its picture, the shade over it and its texts.

use std::sync::Arc;
use std::time::SystemTime;

use eframe::egui::epaint::RectShape;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    Color32, FontFamily, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, TextFormat, TextureId,
    pos2, vec2,
};
use project::{Edition, JavaVersion, WorldEntry};

use crate::dates::local_date_text;
use crate::fonts::SEMIBOLD;
use crate::pictures::Shown;
use crate::{pixels, theme};

/// Points between a tile's top and the small picture on it.
const SMALL_TOP: f32 = 8.0;
/// The grey the blurred picture behind a small one is multiplied by.
const BACKDROP: u8 = 110;

/// The picture of a world over its tile: a large one fills it; a small one stands sharp in the
/// middle, over a blurred copy of itself. `alpha` is how far it has faded in.
pub(super) fn picture(painter: &Painter, rect: Rect, shown: Shown, alpha: f32) {
    let put = |rect, id: TextureId, grey: u8, uv| {
        let tint = Color32::from_gray(grey).gamma_multiply(alpha);
        painter.add(RectShape::filled(rect, theme::CORNER, tint).with_texture(id, uv));
    };
    let filling = cover(shown.aspect, rect);
    match shown.blurred {
        None => put(rect, shown.id, 255, filling),
        Some(blurred) => {
            put(rect, blurred, BACKDROP, filling);
            let ppp = painter.ctx().pixels_per_point();
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            put(small_rect(rect, shown.size, ppp), shown.id, 255, whole);
        }
    }
}

/// Where a small picture of `size` pixels stands on a tile: every pixel of it covers the same
/// whole number of screen pixels, as many as fit. A tile too small for one shrinks it.
fn small_rect(tile: Rect, size: [u32; 2], ppp: f32) -> Rect {
    let size = vec2(size[0] as f32, size[1] as f32);
    let room = vec2(tile.width(), tile.height() - SMALL_TOP) * ppp;
    let fits = (room.x / size.x).min(room.y / size.y).max(0.0);
    // The bit on top keeps an exact fit from being lost to rounding.
    let times = if fits >= 1.0 {
        (fits + 1e-3).floor()
    } else {
        fits
    };
    let size = size * times / ppp;
    let left = pixels::edge(ppp, tile.center().x - size.x / 2.0);
    let top = pixels::edge(ppp, tile.top() + SMALL_TOP);
    Rect::from_min_size(pos2(left, top), size)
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
pub(super) fn gradient(rect: Rect, strength: f32) -> Shape {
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

/// The error of a world's tile, in place of its name and date.
pub(super) fn error(painter: &Painter, rect: Rect, message: &str) {
    painter.rect_filled(
        rect,
        theme::CORNER,
        Color32::from_black_alpha((theme::ERROR_SHADE * 255.0).round() as u8),
    );
    let width = rect.width() - 2.0 * theme::TEXT_LEFT;
    let height = rect.height() - 2.0 * theme::TEXT_BOTTOM;
    let galley = wrapped(
        painter,
        message,
        theme::TEXT,
        width,
        height,
        eframe::egui::Align::LEFT,
    );
    let at = pos2(
        rect.left() + theme::TEXT_LEFT,
        (rect.bottom() - theme::TEXT_BOTTOM - galley.size().y).round(),
    );
    painter.galley(at, galley, theme::TEXT);
}

/// Text of size 15 wrapped to `width`, cut with `…` where `height` ends.
pub(super) fn wrapped(
    painter: &Painter,
    text: &str,
    colour: Color32,
    width: f32,
    height: f32,
    align: eframe::egui::Align,
) -> Arc<Galley> {
    let font = FontId::proportional(15.0);
    let mut job = LayoutJob::simple(text.to_string(), font.clone(), colour, width.max(0.0));
    let line = painter.ctx().fonts_mut(|f| f.row_height(&font));
    job.wrap.max_rows = ((height / line) as usize).max(1);
    job.halign = align;
    painter.layout_job(job)
}

/// One line of text, cut with `…` at `width`.
fn line(
    painter: &Painter,
    text: &str,
    size: f32,
    family: FontFamily,
    colour: Color32,
    width: f32,
) -> Arc<Galley> {
    let format = TextFormat::simple(FontId::new(size, family), colour);
    let mut job = LayoutJob::single_section(text.to_string(), format);
    job.wrap = TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// The line under a world's name: its edition and, for Java, the version that saved it; then
/// what is wrong with that version, what the game does with the world or when it was last
/// changed. `game` is the installed Java Edition.
pub(super) fn under_line(
    world: &WorldEntry,
    opening: bool,
    in_game: bool,
    game: Option<&JavaVersion>,
    now: SystemTime,
) -> (String, Color32) {
    if opening {
        return ("Opening".to_string(), theme::QUIET);
    }
    let saved = world.saved_by.as_ref();
    let edition = match (world.edition, saved.and_then(|s| s.name.as_ref())) {
        (Edition::Bedrock, _) => "Bedrock".to_string(),
        (Edition::Java, None) => "Java".to_string(),
        (Edition::Java, Some(version)) => format!("Java {version}"),
    };
    if world.too_old() {
        return (format!("{edition} · Too old, needs 1.13"), theme::QUIET);
    }
    if in_game {
        return (format!("{edition} · Open in Minecraft"), theme::ACCENT);
    }
    if let (Some(saved), Some(game)) = (saved, game)
        && i64::from(saved.data_version) > i64::from(game.data_version)
    {
        let says = format!("{edition} · Newer than your game ({})", game.id);
        return (says, theme::ACCENT);
    }
    let text = match world.changed {
        Some(changed) => format!("{edition} · {}", local_date_text(changed, now)),
        None => edition,
    };
    (text, theme::QUIET)
}

/// The name, and the line under it, at the foot of a tile.
pub(super) fn texts(
    painter: &Painter,
    rect: Rect,
    world: &WorldEntry,
    newest: bool,
    (under, colour): (String, Color32),
    drawn: &mut Vec<String>,
) {
    let (name_size, date_size) = if newest { (28.0, 15.0) } else { (17.0, 13.0) };
    let width = rect.width() - 2.0 * theme::TEXT_LEFT;
    let left = rect.left() + theme::TEXT_LEFT;
    let mut bottom = rect.bottom() - theme::TEXT_BOTTOM;
    let mut put = |galley: Arc<Galley>| {
        bottom -= galley.size().y;
        let at: Pos2 = pos2(left, bottom.round());
        painter.galley(at, galley, theme::TEXT);
    };
    let name_colour = if world.too_old() {
        theme::TEXT.gamma_multiply(theme::TOO_OLD)
    } else {
        theme::TEXT
    };
    let family = FontFamily::Proportional;
    put(line(painter, &under, date_size, family, colour, width));
    drawn.push(under);
    let name = world.name.as_deref().unwrap_or(&world.folder);
    put(line(
        painter,
        name,
        name_size,
        FontFamily::Name(SEMIBOLD.into()),
        name_colour,
        width,
    ));
    drawn.push(name.to_string());
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use project::SavedBy;

    use super::*;

    #[test]
    fn pictures_are_cropped_not_squeezed() {
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0));
        let uv = cover(2.0, wide);
        assert_eq!((uv.width(), uv.height()), (1.0, 0.5));
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let uv = cover(2.0, tall);
        assert_eq!((uv.width(), uv.height()), (0.5, 1.0));
    }

    #[test]
    fn a_small_picture_is_a_whole_multiple_of_its_pixels() {
        let tile = |w, h| Rect::from_min_size(pos2(100.0, 50.0), vec2(w, h));
        // 140 pixels of room under the top hold 64 twice.
        let at = small_rect(tile(250.0, 148.0), [64, 64], 1.0);
        assert_eq!((at.width(), at.height()), (128.0, 128.0));
        assert_eq!((at.center().x, at.top()), (225.0, 58.0));
        // At scale 1.5 it is 210 pixels: three times, and the edges on pixels.
        let at = small_rect(tile(250.0, 148.0), [64, 64], 1.5);
        assert!((at.width() * 1.5 - 192.0).abs() < 1e-3, "{at:?}");
        assert!((at.left() * 1.5 - (at.left() * 1.5).round()).abs() < 1e-3);
        // A narrow tile limits it too, and an exact fit counts.
        let at = small_rect(tile(128.0, 400.0), [64, 64], 1.0);
        assert_eq!(at.width(), 128.0);
        // Too little room for once: it shrinks and stays square.
        let at = small_rect(tile(250.0, 72.0), [128, 128], 1.0);
        assert_eq!((at.width(), at.height()), (64.0, 64.0));
    }

    #[test]
    fn the_line_under_a_name_tells_the_edition() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut world = WorldEntry {
            folder: "w".to_string(),
            name: None,
            path: PathBuf::from("w"),
            changed: Some(now),
            picture: None,
            edition: Edition::Java,
            saved_by: None,
        };
        let game = JavaVersion {
            id: "1.20.4".to_string(),
            data_version: 3700,
            stable: true,
            jar: PathBuf::from("1.20.4.jar"),
        };
        let says = |world: &WorldEntry, opening, in_game| {
            let (text, colour) = under_line(world, opening, in_game, Some(&game), now);
            (text, colour == theme::ACCENT)
        };
        let plain = |text: &str| (text.to_string(), false);
        assert_eq!(says(&world, false, false), plain("Java · Today"));
        let open = ("Java · Open in Minecraft".to_string(), true);
        assert_eq!(says(&world, false, true), open);
        assert_eq!(says(&world, true, false), plain("Opening"));

        let saved = |data_version, name: &str| {
            Some(SavedBy {
                data_version,
                name: Some(name.to_string()).filter(|n| !n.is_empty()),
            })
        };
        world.saved_by = saved(1976, "1.14.4");
        assert_eq!(says(&world, false, false), plain("Java 1.14.4 · Today"));
        let open = ("Java 1.14.4 · Open in Minecraft".to_string(), true);
        assert_eq!(says(&world, false, true), open);

        world.saved_by = saved(4790, "26.4.1");
        let newer = "Java 26.4.1 · Newer than your game (1.20.4)".to_string();
        assert_eq!(says(&world, false, false), (newer, true));
        let open = ("Java 26.4.1 · Open in Minecraft".to_string(), true);
        assert_eq!(says(&world, false, true), open);
        // Without a game nothing is newer.
        let (text, _) = under_line(&world, false, false, None, now);
        assert_eq!(text, "Java 26.4.1 · Today");

        // Too old also goes before open in Minecraft.
        world.saved_by = saved(1343, "1.12.2");
        let old = plain("Java 1.12.2 · Too old, needs 1.13");
        assert_eq!(says(&world, false, true), old);
        world.saved_by = saved(0, "");
        assert_eq!(
            says(&world, false, false),
            plain("Java · Too old, needs 1.13")
        );
        world.saved_by = None;
        world.changed = None;
        world.edition = Edition::Bedrock;
        assert_eq!(says(&world, false, false), plain("Bedrock"));
    }
}
