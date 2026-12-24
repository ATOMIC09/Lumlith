//! The time of day strip: the sun's height through the day as colours, a handle at the present
//! time and the clock above.

use eframe::egui::epaint::Mesh;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, lerp, pos2, vec2,
};
use project::{SceneFile, Sun};

use crate::focus::{self, Region};
use crate::fonts::semibold;
use crate::{pixels, theme};

/// Space between the clock and the bar, where the one stands above the other.
pub const BELOW_CLOCK: f32 = 8.0;
/// Height of the bar.
const BAR: f32 = 24.0;
/// Corner radius of the bar.
const CORNER: f32 = 3.0;
/// Width and height of the handle.
const HANDLE: egui::Vec2 = vec2(8.0, 32.0);
/// Width of the parts the bar's colours are blended over.
const PART: f32 = 2.0;
/// Minutes in a day.
const DAY_MINUTES: u32 = 24 * 60;
/// The minutes between two times that can be set.
const STEP: u32 = 5;
/// The sun's height, in degrees, at and below which the strip has the night colour.
const NIGHT_HEIGHT: f64 = -10.0;
/// The sun's height, in degrees, from which the strip has the day colour.
const DAY_HEIGHT: f64 = 20.0;

/// What the pointer did with the strip.
pub struct Strip {
    /// Its lower edge, handle included.
    pub bottom: f32,
    /// The time under the pointer, in game ticks, while it sets one.
    pub picked: Option<f64>,
    /// The button is down on the strip.
    pub held: bool,
}

/// Draws the strip at the top of the side column `side` for the time of `scene`.
pub fn ui(ui: &mut egui::Ui, side: Rect, scene: &SceneFile, drawn: &mut Vec<String>) -> Strip {
    let line = ui
        .painter()
        .layout_no_wrap(clock(0), semibold(17.0), theme::TEXT)
        .size()
        .y;
    let top = side.top() + theme::SIDE_PADDING;
    let at = pos2(side.left() + theme::SIDE_PADDING, top + line / 2.0);
    let bar = (top + line + BELOW_CLOCK).round();
    placed(ui, side, at, bar, scene, drawn)
}

/// Draws the clock of `scene` with its left middle at `at`, and the strip from `top` down,
/// across the side column `side`.
pub fn placed(
    ui: &mut egui::Ui,
    side: Rect,
    at: Pos2,
    top: f32,
    scene: &SceneFile,
    drawn: &mut Vec<String>,
) -> Strip {
    let left = side.left() + theme::SIDE_PADDING;
    let right = side.right() - theme::SIDE_PADDING;
    // The preview's scenes always give the sun as a time.
    let ticks = match scene.render.sun {
        Sun::Time(ticks) => ticks,
        Sun::Angles { .. } => 0.0,
    };

    let bar = Rect::from_min_max(pos2(left, top), pos2(right, top + BAR));

    let around = bar.expand2((HANDLE - vec2(0.0, BAR)) / 2.0);
    let id = egui::Id::unique("time of day");
    let response = ui.interact(around, id, Sense::click_and_drag());
    let held = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    if held || response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let sets = held || response.clicked() || response.drag_stopped_by(PointerButton::Primary);
    let mut picked = response
        .interact_pointer_pos()
        .filter(|_| sets)
        .map(|at| ticks_of(minutes_at((at.x - bar.left()) / bar.width())));
    // A dimmed strip takes no keys and is not in the order of Tab.
    let step = if ui.is_enabled() {
        focus::stop(ui.ctx(), Region::Side, id, around);
        focus::arrows(ui, id, focus::ACROSS)
    } else {
        (0, false)
    };
    if step.0 != 0 {
        let last = DAY_MINUTES - STEP;
        let steps = [STEP as i32, 60];
        let to = focus::stepped(minutes_of(ticks) as i32, step, steps, (0, last as i32));
        picked = Some(ticks_of(to as u32));
        ui.ctx().request_repaint();
    }

    let now = minutes_of(picked.unwrap_or(ticks));
    let text = clock(now);
    let painter = ui.painter();
    painter.text(at, Align2::LEFT_CENTER, &text, semibold(17.0), theme::TEXT);
    drawn.push(text);

    // The height our own sun has at each time, asked of the scene.
    let mut probe = scene.clone();
    painter.add(Shape::mesh(colours(bar, |minutes| {
        probe.render.sun = Sun::Time(ticks_of(minutes));
        colour(probe.path_settings().sun[1])
    })));

    let x = bar.left() + bar.width() * now as f32 / DAY_MINUTES as f32;
    let ppp = painter.ctx().pixels_per_point();
    let handle = pixels::around(ppp, pos2(x, bar.center().y), HANDLE);
    painter.rect_filled(handle, 0.0, theme::DARK);
    painter.rect_filled(handle.shrink(pixels::width(ppp, 1.0)), 0.0, theme::ACCENT);
    let bottom = around.bottom();
    Strip {
        bottom,
        picked,
        held,
    }
}

/// The bar as a mesh with a colour at each step, so that the colours blend without edges.
fn colours(bar: Rect, mut colour_at: impl FnMut(u32) -> Color32) -> Mesh {
    // Fine steps along the round corners, wider ones between them.
    let mut across: Vec<f32> = (0..=6).map(|i| i as f32 * CORNER / 6.0).collect();
    let mut x = CORNER + PART;
    while x < bar.width() - CORNER {
        across.push(x);
        x += PART;
    }
    across.extend((0..=6).rev().map(|i| bar.width() - i as f32 * CORNER / 6.0));

    let mut mesh = Mesh::default();
    for (i, &x) in across.iter().enumerate() {
        let in_corner = (CORNER - x.min(bar.width() - x)).max(0.0);
        let inset = CORNER - (CORNER * CORNER - in_corner * in_corner).sqrt();
        let share = x / bar.width();
        let colour = colour_at((share * DAY_MINUTES as f32).round() as u32);
        mesh.colored_vertex(pos2(bar.left() + x, bar.top() + inset), colour);
        mesh.colored_vertex(pos2(bar.left() + x, bar.bottom() - inset), colour);
        if i > 0 {
            let at = 2 * i as u32;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at + 1, at);
        }
    }
    mesh
}

/// The strip's colour for a sun whose unit vector has the vertical part `y`.
fn colour(y: f64) -> Color32 {
    let height = y.clamp(-1.0, 1.0).asin().to_degrees();
    let (from, to, share) = if height < 0.0 {
        (theme::NIGHT, theme::SUNRISE, 1.0 - height / NIGHT_HEIGHT)
    } else {
        (theme::SUNRISE, theme::DAY, height / DAY_HEIGHT)
    };
    let share = share.clamp(0.0, 1.0) as f32;
    let mix = |k: usize| lerp(f32::from(from[k])..=f32::from(to[k]), share).round() as u8;
    Color32::from_rgb(mix(0), mix(1), mix(2))
}

/// The time that can be set at this share of the bar's width, in minutes after midnight.
fn minutes_at(share: f32) -> u32 {
    let steps = DAY_MINUTES / STEP;
    // The right end is the last time of the day, not the next midnight.
    ((share.clamp(0.0, 1.0) * steps as f32).round() as u32).min(steps - 1) * STEP
}

/// The game's tick 0 is 6:00 and 1000 ticks are an hour.
fn minutes_of(ticks: f64) -> u32 {
    let minutes = ((ticks / 1000.0 + 6.0) * 60.0).round();
    minutes.rem_euclid(f64::from(DAY_MINUTES)) as u32
}

/// The game time at `minutes` after midnight.
fn ticks_of(minutes: u32) -> f64 {
    (f64::from(minutes) / 60.0 - 6.0).rem_euclid(24.0) * 1000.0
}

/// `minutes` after midnight as a clock of 24 hours.
fn clock(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_follows_the_game_time() {
        assert_eq!(clock(minutes_of(9000.0)), "15:00");
        assert_eq!(clock(minutes_of(0.0)), "6:00");
        assert_eq!(clock(minutes_of(18000.0)), "0:00");
        assert_eq!(ticks_of(18 * 60 + 30), 12500.0);
        for minutes in (0..DAY_MINUTES).step_by(STEP as usize) {
            assert_eq!(minutes_of(ticks_of(minutes)), minutes);
        }
    }

    #[test]
    fn the_ends_and_the_steps() {
        assert_eq!(clock(minutes_at(-0.1)), "0:00");
        assert_eq!(clock(minutes_at(1.0)), "23:55");
        assert_eq!(clock(minutes_at(0.5)), "12:00");
        assert_eq!(minutes_at(0.501) % STEP, 0);
    }

    #[test]
    fn colours_follow_the_sun() {
        let at = |degrees: f64| colour(degrees.to_radians().sin());
        assert_eq!(at(-90.0), theme::NIGHT);
        assert_eq!(at(-10.0), theme::NIGHT);
        assert_eq!(at(0.0), theme::SUNRISE);
        assert_eq!(at(20.0), theme::DAY);
        assert_eq!(at(90.0), theme::DAY);
    }
}
