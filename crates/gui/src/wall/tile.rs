//! What one tile of the wall shows: its picture, the shade over it and its texts.

use std::sync::Arc;
use std::time::SystemTime;

use eframe::egui::epaint::RectShape;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    Color32, FontFamily, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, TextFormat, TextureId,
    pos2, vec2,
};
use project::{Edition, WorldEntry};

use crate::dates::{local_date_text, local_time_text};
use crate::fonts::SEMIBOLD;
use crate::pictures::Shown;
use crate::text::shown;
use crate::{pixels, theme};

/// Points between a tile's top and the small picture on it.
const SMALL_TOP: f32 = 8.0;
/// The grey the blurred picture behind a small one is multiplied by.
const BACKDROP: u8 = 110;
/// The fewest letters left of a folder's name shortened at its front.
const LEAST_OF_FOLDER: usize = 6;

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
    let text = shown(text).into_owned();
    let mut job = LayoutJob::simple(text, font.clone(), colour, width.max(0.0));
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
    let mut job = LayoutJob::single_section(shown(text).into_owned(), format);
    job.wrap = TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// The name a tile shows, as compared with the names of the other tiles.
pub(super) fn shown_name(world: &WorldEntry) -> &str {
    world.name.as_deref().unwrap_or(&world.folder).trim()
}

/// The folder's name, if it tells worlds apart: Bedrock's own folders have random codes.
fn telling_folder(world: &WorldEntry) -> Option<&str> {
    let mcworld = || {
        let end = world.path.extension();
        end.is_some_and(|e| e.eq_ignore_ascii_case("mcworld"))
    };
    (world.edition == Edition::Java || mcworld()).then_some(world.folder.as_str())
}

/// The line under a world's name: its edition and, for Java, the version that saved it; then
/// that the version is too old, what the game does with the world or when it was last
/// changed. A `twin`, one of several worlds of the same name, tells the time of the change too
/// and its folder.
pub(super) fn under_line(
    world: &WorldEntry,
    opening: bool,
    in_game: bool,
    twin: bool,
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
    let mut text = edition;
    if let Some(changed) = world.changed {
        let when = if twin {
            local_time_text(changed, now)
        } else {
            local_date_text(changed, now)
        };
        text = format!("{text} · {when}");
    }
    if twin && let Some(folder) = telling_folder(world) {
        text = format!("{text} · {folder}");
    }
    (text, theme::QUIET)
}

/// The line under a name with the folder's name at its end shortened at its front until it
/// `fits`: folders of one name mostly differ at their ends. `None` when the line does not end in
/// `folder` or less than [`LEAST_OF_FOLDER`] letters of it would be left.
fn shortened(line: &str, folder: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    let head = line.strip_suffix(folder)?.strip_suffix(" · ")?;
    let letters = folder.chars().count();
    folder
        .char_indices()
        .skip(1)
        .take(letters.saturating_sub(LEAST_OF_FOLDER))
        .map(|(at, _)| format!("{head} · …{}", &folder[at..]))
        .find(|text| fits(text))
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
    let fits = |text: &str| {
        let font = FontId::new(date_size, FontFamily::Proportional);
        let galley = painter.layout_no_wrap(shown(text).into_owned(), font, colour);
        galley.size().x <= width
    };
    let under = match telling_folder(world) {
        Some(folder) if !fits(&under) => shortened(&under, folder, fits).unwrap_or(under),
        _ => under,
    };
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
        let says = |world: &WorldEntry, opening, in_game| {
            let (text, colour) = under_line(world, opening, in_game, false, now);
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
        // A newer version than the game's is not said here.
        assert_eq!(says(&world, false, false), plain("Java 26.4.1 · Today"));
        let open = ("Java 26.4.1 · Open in Minecraft".to_string(), true);
        assert_eq!(says(&world, false, true), open);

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

    #[test]
    fn a_long_folder_name_is_cut_at_its_front() {
        let line = "Java 1.16.5 · 12 Nov · New World (1)";
        let cut =
            |most: usize| shortened(line, "New World (1)", |text| text.chars().count() <= most);
        assert_eq!(cut(32).as_deref(), Some("Java 1.16.5 · 12 Nov · …orld (1)"));
        assert_eq!(cut(31).as_deref(), Some("Java 1.16.5 · 12 Nov · …rld (1)"));
        // Too little of the folder would be left.
        assert_eq!(cut(29), None);
        assert_eq!(shortened("Java · Open in Minecraft", "w", |_| true), None);
    }

    #[test]
    fn a_world_of_a_name_shown_twice_tells_the_time_and_its_folder() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut world = WorldEntry {
            folder: "New World (1)".to_string(),
            name: Some(" New World ".to_string()),
            path: PathBuf::from("saves/New World (1)"),
            changed: Some(now),
            picture: None,
            edition: Edition::Java,
            saved_by: None,
        };
        assert_eq!(shown_name(&world), "New World");
        let says = |world: &WorldEntry, in_game| under_line(world, false, in_game, true, now).0;
        let when = local_time_text(now, now);
        assert!(when.starts_with("Today, "), "{when}");
        assert_eq!(
            says(&world, false),
            format!("Java · {when} · New World (1)")
        );
        assert_eq!(says(&world, true), "Java · Open in Minecraft");

        world.edition = Edition::Bedrock;
        assert_eq!(says(&world, false), format!("Bedrock · {when}"));
        world.path = PathBuf::from("backups/New World (1).McWorld");
        assert_eq!(
            says(&world, false),
            format!("Bedrock · {when} · New World (1)")
        );
        world.changed = None;
        assert_eq!(says(&world, false), "Bedrock · New World (1)");
    }
}
