//! How the render box and its button look.

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, LayerId, Order, Painter, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2, pos2, vec2,
};

use crate::about::{tip, tip_wanted};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::help;
use crate::iso_screen::time_words;
use crate::queue_view::{Icon, draw_icon};
use crate::render_box::{GRIP, grip_centre, handles, label_places, size_text};
use crate::scene_bar;
use crate::status::stroke;
use crate::{pixels, text, theme};

/// The side of a handle.
pub const HANDLE: f32 = 12.0;
/// Room in a size plate around its text.
const PADDING: Vec2 = vec2(8.0, 4.0);
/// The width of the arrow beside "Screenshot", and of the line between them.
const ARROW: f32 = 28.0;
const BETWEEN: f32 = 1.0;
/// The side of "?" and the room before it.
const HELP: f32 = 32.0;
const BEFORE_HELP: f32 = 8.0;
/// The side of the button that stops the saving of the map.
const STOP: f32 = 24.0;
/// From the buttons to the progress and between its words and the number, and from the number
/// to the "x".
const APART: f32 = 12.0;
const BEFORE_STOP: f32 = 8.0;
/// What is said while the map is saved, what the arrow and the "x" do.
const SAVING: &str = "Saving the map";
const SAVE_MAP: &str = "Save the whole map";
const STOP_HINT: &str = "Stop";
/// The name and hint of "?".
const HELP_NAME: &str = "Keys and help";

/// The button that begins and ends the draw mode; true when clicked.
pub fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    drawing: bool,
    has_box: bool,
    drawn: &mut Vec<String>,
) -> bool {
    let response = ui.interact(rect, egui::Id::unique("draw box"), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let clicked = response.clicked();
    // Shows the mode the click leads to.
    let drawing = drawing != clicked;
    let (words, fill, font, colour) = if drawing {
        let font = regular(14.0);
        ("Drag on the map", theme::CHOSEN, font, theme::TEXT)
    } else if has_box {
        (
            "Draw new box for 3D",
            theme::BUTTON,
            regular(14.0),
            theme::TEXT,
        )
    } else {
        // The first box is the way into 3D, which the words say.
        let font = semibold(14.0);
        ("Draw box for 3D", theme::ACCENT, font, theme::DARK)
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    text::line(
        ui.painter(),
        rect.center(),
        Align::Center,
        words,
        font,
        colour,
    );
    drawn.push(words.to_string());
    clicked
}

/// A button with `words`, `high` high, whose right end and middle are at `at`; returns its
/// rectangle and whether it was clicked.
pub fn text_button(
    ui: &mut egui::Ui,
    at: Pos2,
    high: f32,
    words: &str,
    id: &str,
    region: Region,
    drawn: &mut Vec<String>,
) -> (Rect, bool) {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
    let size = vec2(galley.size().x.ceil() + 2.0 * 12.0, high);
    let min = Pos2::new(at.x - size.x, at.y - size.y / 2.0);
    let rect = Rect::from_min_size(min.round(), size);
    painter.rect_filled(rect, 3.0, theme::BUTTON);
    text::galley(painter, rect.center(), Align::Center, galley, theme::TEXT);
    drawn.push(words.to_string());
    let response = ui.interact(rect, egui::Id::unique(id), Sense::click());
    focus::stop(ui.ctx(), region, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (rect, response.clicked())
}

/// The arrow beside "Screenshot".
#[derive(Clone, Copy)]
pub struct Arrow {
    /// Its menu can be opened.
    pub usable: bool,
    /// Its menu is open.
    pub open: bool,
}

/// What stands at the right end of the top bar.
pub struct Ends<'a> {
    /// "Open scene" is asked for.
    pub open_scene: bool,
    /// The panel under "?" is open.
    pub help: bool,
    /// Only on the map.
    pub arrow: Option<Arrow>,
    /// How much of the map is saved, while it is being saved.
    pub share: Option<f32>,
    /// The seconds the saving still takes, where that can be told.
    pub left: Option<f64>,
    /// What became of the last save, and in which colour.
    pub note: Option<(&'a str, Color32)>,
}

/// What was clicked there.
#[derive(Default)]
pub struct EndsPressed {
    /// "?".
    pub help: bool,
    /// Where "?" is.
    pub help_at: Option<Rect>,
    /// "Screenshot".
    pub shot: bool,
    /// "Open scene".
    pub open_scene: bool,
    /// The arrow: where the right end of its menu goes.
    pub arrow: Option<Pos2>,
    /// The "x" of the progress.
    pub stop: bool,
    /// The left edge of what is never left out.
    pub left: f32,
}

/// The width of the percent, that of the widest, so that nothing moves as it counts.
fn percent_width(painter: &Painter) -> f32 {
    let galley = painter.layout_no_wrap("100%".to_string(), regular(14.0), theme::TEXT);
    galley.size().x.ceil()
}

/// Where what is never left out at the right end of `bar` begins: the buttons, and the number
/// and "x" while the map is saved. The words and notes left of it take what room is left.
pub fn ends_left(painter: &Painter, bar: Rect, open: bool, arrow: bool, saving: bool) -> f32 {
    let mut left = bar.right() - 16.0 - HELP - BEFORE_HELP;
    left -= scene_bar::button_width(painter, "Screenshot");
    if arrow {
        left -= ARROW + BETWEEN;
    }
    if open {
        left -= 8.0 + scene_bar::button_width(painter, "Open scene");
    }
    if saving {
        left -= APART + STOP + BEFORE_STOP + percent_width(painter);
    }
    left
}

/// "?" at the right end of the top bar `bar`, "Screenshot" and its arrow left of it, then
/// "Open scene", and left of those the progress and the note, not beginning before `least`.
pub fn screenshot_button(
    ui: &mut egui::Ui,
    bar: Rect,
    ends: Ends<'_>,
    least: f32,
    drawn: &mut Vec<String>,
) -> EndsPressed {
    let mut pressed = EndsPressed::default();
    let middle = bar.center().y;
    let mut right = bar.right() - 16.0;
    let mut hint = None;
    let shot_rect;
    let rect = Rect::from_min_size(
        pos2(right - HELP, middle - HELP / 2.0).round(),
        Vec2::splat(HELP),
    );
    let (clicked, hovered) = help_button(ui, rect, ends.help, drawn);
    (pressed.help, pressed.help_at) = (clicked, Some(rect));
    if hovered && !ends.help {
        hint = Some((rect, HELP_NAME));
    }
    right = rect.left() - BEFORE_HELP;
    if let Some(arrow) = ends.arrow {
        let rect = Rect::from_min_size(
            pos2(right - ARROW, middle - 16.0).round(),
            vec2(ARROW, 32.0),
        );
        let at = pos2(rect.left() - BETWEEN, middle);
        let (button, shot) =
            text_button(ui, at, 32.0, "Screenshot", "screenshot", Region::Bar, drawn);
        (shot_rect, pressed.shot) = (button, shot);
        let (clicked, hovered) = arrow_button(ui, rect, arrow);
        if clicked {
            pressed.arrow = Some(pos2(rect.right(), rect.bottom() + 4.0));
        }
        if hovered && !arrow.open {
            hint = Some((rect, SAVE_MAP));
        }
    } else {
        let at = pos2(right, middle);
        let (button, shot) =
            text_button(ui, at, 32.0, "Screenshot", "screenshot", Region::Bar, drawn);
        (shot_rect, pressed.shot) = (button, shot);
    }
    right = shot_rect.left();
    if ends.open_scene {
        let at = pos2(right - 8.0, middle);
        let id = "open scene here";
        let (button, clicked) = text_button(ui, at, 32.0, "Open scene", id, Region::Bar, drawn);
        (right, pressed.open_scene) = (button.left(), clicked);
    }
    // Where the next thing to the left ends.
    let mut end = right - APART;
    if let Some(share) = ends.share {
        let rect = Rect::from_min_size(
            pos2(end - STOP, middle - STOP / 2.0).round(),
            Vec2::splat(STOP),
        );
        let (clicked, hovered) = stop_button(ui, rect);
        pressed.stop = clicked;
        if hovered {
            hint = Some((rect, STOP_HINT));
        }
        // The last percent is told by the note.
        let done = format!("{}%", ((share * 100.0) as u32).min(99));
        let number = rect.left() - BEFORE_STOP;
        let at = pos2(number, middle);
        let font = regular(14.0);
        text::line(ui.painter(), at, Align::Max, &done, font, theme::TEXT);
        right = number - percent_width(ui.painter());
        end = right - APART;
        let words = match ends.left {
            Some(left) => format!("{SAVING}, {} left", time_words(left).to_lowercase()),
            None => SAVING.to_string(),
        };
        let galley = ui
            .painter()
            .layout_no_wrap(words.clone(), regular(14.0), theme::QUIET);
        let width = galley.size().x.ceil();
        if end - width >= least {
            let at = pos2(end, middle);
            text::galley(ui.painter(), at, Align::Max, galley, theme::QUIET);
            drawn.push(words);
            end -= width + APART;
        }
        drawn.push(done);
    }
    pressed.left = right;
    if let Some((note, colour)) = ends.note {
        // A long reason stops short of what is left of it, and is whole as its hint.
        let room = (end - least).max(0.0);
        let says = text::shown(note).into_owned();
        let mut job = LayoutJob::simple_singleline(says, regular(14.0), colour);
        job.wrap = TextWrapping::truncate_at_width(room);
        let painter = ui.painter();
        let galley = painter.layout_job(job);
        let elided = galley.elided;
        let shown = text::galley(painter, pos2(end, middle), Align::Max, galley, colour);
        drawn.push(note.to_string());
        if elided {
            ui.interact(shown, egui::Id::unique("bar note"), Sense::hover())
                .on_hover_text(text::shown(note));
        }
    }
    if let Some((anchor, says)) = hint {
        let layer = LayerId::new(Order::Tooltip, egui::Id::unique("bar end hint"));
        tip(&ui.ctx().layer_painter(layer), anchor, says);
        drawn.push(says.to_string());
    }
    pressed
}

/// "?"; lit while its panel is open. Returns whether it was clicked and whether its hint is
/// wanted.
fn help_button(ui: &mut egui::Ui, rect: Rect, open: bool, drawn: &mut Vec<String>) -> (bool, bool) {
    let response = ui.interact(rect, help::button_id(), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, HELP_NAME));
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let lit = open || response.hovered();
    let fill = if lit { theme::CHOSEN } else { theme::BUTTON };
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, fill);
    let at = rect.center();
    text::line(painter, at, Align::Center, "?", regular(14.0), theme::TEXT);
    drawn.push("?".to_string());
    (response.clicked(), tip_wanted(ui.ctx(), &response))
}

/// The small arrow down; grey and dead while it cannot be used. Returns whether it was clicked
/// and whether its hint is wanted.
fn arrow_button(ui: &mut egui::Ui, rect: Rect, arrow: Arrow) -> (bool, bool) {
    let sense = if arrow.usable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, egui::Id::unique("map sizes"), sense);
    if arrow.usable {
        focus::stop(ui.ctx(), Region::Bar, response.id, rect);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    let shown = if arrow.usable { 1.0 } else { theme::FADED };
    let lit = arrow.usable && (arrow.open || response.hovered());
    let fill = if lit { theme::CHOSEN } else { theme::BUTTON };
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, fill.gamma_multiply(shown));
    let stroke = Stroke::new(1.5, theme::TEXT.gamma_multiply(shown));
    let points = [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)].map(|p| rect.center() + p);
    for ends in points.windows(2) {
        painter.line_segment([ends[0], ends[1]], stroke);
    }
    (
        arrow.usable && response.clicked(),
        tip_wanted(ui.ctx(), &response),
    )
}

/// The "x" that stops the saving of the map; whether it was clicked and whether its hint is
/// wanted.
fn stop_button(ui: &mut egui::Ui, rect: Rect) -> (bool, bool) {
    let response = ui.interact(rect, egui::Id::unique("stop map"), Sense::click());
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if response.hovered() {
        theme::CHOSEN
    } else {
        theme::BUTTON
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    let ppp = ui.ctx().pixels_per_point();
    let at = rect.center() - vec2(8.0, 8.0);
    let at = pos2(pixels::edge(ppp, at.x), pixels::edge(ppp, at.y));
    draw_icon(ui.painter(), at, Icon::Cross);
    (response.clicked(), tip_wanted(ui.ctx(), &response))
}

/// The box at `shape`, `size` blocks large, on the map at `area`; `shade` darkens what is
/// outside it. The painter is clipped to the map.
pub fn paint(
    painter: &Painter,
    area: Rect,
    shape: Rect,
    size: [i32; 2],
    shade: bool,
    drawn: &mut Vec<String>,
) {
    if shade {
        darken(painter, area, shape);
    }
    let ppp = painter.ctx().pixels_per_point();
    if shape.intersects(area) {
        // The dark stroke shows 1 point wide on both sides of the accent one.
        let line = pixels::width(ppp, 2.0);
        let edge = pixels::width(ppp, 1.0);
        let inner = pixels::rect(ppp, shape.expand(line / 2.0));
        let outer = inner.expand(edge);
        painter.rect_stroke(
            outer,
            0.0,
            Stroke::new(line + 2.0 * edge, theme::DARK),
            StrokeKind::Inside,
        );
        painter.rect_stroke(
            inner,
            0.0,
            Stroke::new(line, theme::ACCENT),
            StrokeKind::Inside,
        );
        for at in handles(shape) {
            handle(painter, at, theme::ACCENT);
        }
    }
    if let Some(at) = grip_centre(shape, area) {
        grip(painter, at);
    }
    let galleys = size.map(|n| painter.layout_no_wrap(size_text(n), semibold(14.0), theme::ACCENT));
    let sizes = [0, 1].map(|i| galleys[i].size() + PADDING * 2.0);
    let places = label_places(shape, area, sizes);
    for (galley, place) in galleys.into_iter().zip(places) {
        if let Some(place) = place {
            painter.rect_filled(place, 3.0, theme::DARK);
            drawn.push(galley.text().to_string());
            text::galley(
                painter,
                place.center(),
                Align::Center,
                galley,
                theme::ACCENT,
            );
        }
    }
}

/// A square handle of `colour` around `at`, with a dark edge.
pub fn handle(painter: &Painter, at: Pos2, colour: Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let square = pixels::around(ppp, at, Vec2::splat(HANDLE));
    painter.rect_filled(square, 0.0, theme::DARK);
    painter.rect_filled(square.shrink(pixels::width(ppp, 1.0)), 0.0, colour);
}

/// Black over the parts of `area` outside `shape`.
fn darken(painter: &Painter, area: Rect, shape: Rect) {
    let colour = Color32::from_black_alpha((theme::BOX_SHADE * 255.0).round() as u8);
    let hole = Rect::from_min_max(
        shape.min.clamp(area.min, area.max),
        shape.max.clamp(area.min, area.max),
    );
    let part = |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    let around = [
        part(area.left(), area.top(), area.right(), hole.top()),
        part(area.left(), hole.bottom(), area.right(), area.bottom()),
        part(area.left(), hole.top(), hole.left(), hole.bottom()),
        part(hole.right(), hole.top(), area.right(), hole.bottom()),
    ];
    for rect in around {
        painter.rect_filled(rect, 0.0, colour);
    }
}

/// The plate with the four-way arrow.
fn grip(painter: &Painter, at: Pos2) {
    let ppp = painter.ctx().pixels_per_point();
    let plate = pixels::around(ppp, at, Vec2::splat(GRIP));
    let at = plate.center();
    painter.rect_filled(plate, 3.0, theme::GRIP_PLATE);
    for out in [
        vec2(1.0, 0.0),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, -1.0),
    ] {
        let tip = at + out * 9.0;
        let across = vec2(out.y, out.x);
        // A gap in the middle and short heads, so that four arrows show and not one shape.
        stroke(painter, at + out * 2.0, tip, theme::ACCENT);
        for side in [across, -across] {
            stroke(painter, tip, tip + (side - out) * 2.5, theme::ACCENT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the bar `width` wide with a long world name and scene while the map is saved.
    fn saving_bar(width: f32, open_scene: bool) -> (scene_bar::Places, EndsPressed, Vec<String>) {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut result = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
            let bar = Rect::from_min_size(Pos2::ZERO, vec2(width, 48.0));
            let tabs = crate::opened::tabs_width(root.painter());
            let right = ends_left(root.painter(), bar, open_scene, true, true);
            let scene = (!open_scene).then_some("A scene with a long name");
            let world = "A rather long name of a world";
            let wants = scene_bar::widths(root.painter(), world, scene, tabs);
            let places = scene_bar::places(bar, right, &wants);
            let mut drawn = Vec::new();
            let ends = Ends {
                open_scene,
                help: false,
                arrow: Some(Arrow {
                    usable: false,
                    open: false,
                }),
                share: Some(0.425),
                left: None,
                note: None,
            };
            let least = places.tabs + tabs + 16.0;
            let pressed = screenshot_button(root, bar, ends, least, &mut drawn);
            // The bar's two halves agree, and neither reaches the other.
            assert!(
                (pressed.left - right).abs() <= 1.0,
                "{} {right}",
                pressed.left
            );
            assert!(
                places.tabs + tabs + 16.0 <= pressed.left,
                "{width} {open_scene}"
            );
            // "?" ends the bar, and the rest stands left of it.
            let help = pressed.help_at.unwrap();
            assert_eq!(help.right(), width - 16.0);
            assert_eq!(help.size(), Vec2::splat(32.0));
            assert!(drawn.contains(&"?".to_string()));
            assert!(places.world >= 0.0 && pressed.left < help.left());
            result = Some((places, pressed, drawn));
        });
        output.textures_delta.clear();
        result.unwrap()
    }

    #[test]
    fn the_percent_and_the_x_stay_where_the_words_go() {
        for open_scene in [false, true] {
            let (.., wide) = saving_bar(1280.0, open_scene);
            assert!(wide.contains(&"Saving the map".to_string()), "{wide:?}");
            assert!(wide.contains(&"42%".to_string()));
            // The names are shortened for the number, and the words are left out.
            let (.., narrow) = saving_bar(800.0, open_scene);
            assert!(
                !narrow.contains(&"Saving the map".to_string()),
                "{narrow:?}"
            );
            assert!(narrow.contains(&"42%".to_string()));
        }
    }

    #[test]
    fn the_button_says_what_the_box_is_for() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        for (drawing, has_box, words) in [
            (false, false, "Draw box for 3D"),
            (false, true, "Draw new box for 3D"),
            (true, false, "Drag on the map"),
            (true, true, "Drag on the map"),
        ] {
            let mut drawn = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 36.0));
                button(root, rect, drawing, has_box, &mut drawn);
            });
            output.textures_delta.clear();
            assert_eq!(drawn, [words]);
        }
    }
}
