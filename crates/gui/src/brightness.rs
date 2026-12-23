//! The brightness of the 3D picture: a slider over the exposure, in stops.

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::{pixels, text, theme};

/// The most stops up or down.
const MOST: f32 = 3.0;
/// Quarters of a stop, the least step, in one stop.
const PER_STOP: f32 = 4.0;
/// The stops an arrow moves, and with Shift, in quarters.
const STEPS: [i32; 2] = [1, 4];
/// Width of the slider.
const WIDTH: f32 = 120.0;
/// Radius of the knob.
const KNOB: f32 = 6.0;
/// Half the height of the tick at 0.
const TICK: f32 = 5.0;

/// `value` on its nearest quarter within the limits; never a negative zero.
fn snapped(value: f32) -> f32 {
    let quarters = (value.clamp(-MOST, MOST) * PER_STOP).round() as i32;
    quarters as f32 / PER_STOP
}

/// The value at `x` on a slider whose ends are at `left` and `right`.
fn value_at(x: f32, left: f32, right: f32) -> f32 {
    snapped(((x - left) / (right - left) * 2.0 - 1.0) * MOST)
}

/// Where the knob of `value` lies between `left` and `right`.
fn place(value: f32, left: f32, right: f32) -> f32 {
    left + (value.clamp(-MOST, MOST) / MOST + 1.0) / 2.0 * (right - left)
}

/// The value after arrow presses.
fn keyed(value: f32, step: (i32, bool)) -> f32 {
    if step.0 == 0 {
        return value;
    }
    let quarters = (value * PER_STOP).round() as i32;
    let most = (MOST * PER_STOP) as i32;
    focus::stepped(quarters, step, STEPS, (-most, most)) as f32 / PER_STOP
}

/// What is written beside the slider; nothing at 0.
fn written(value: f32) -> Option<String> {
    (value != 0.0).then(|| format!("{value:+}"))
}

/// The row with its label and slider in `row`; returns the brightness now.
pub fn ui(ui: &mut egui::Ui, row: Rect, mut value: f32, drawn: &mut Vec<String>) -> f32 {
    let slider = Rect::from_min_max(pos2(row.right() - WIDTH, row.top()), row.max);
    let id = egui::Id::unique("brightness");
    let response = ui.interact(slider, id, Sense::click_and_drag());
    focus::stop(ui.ctx(), Region::Side, id, slider);
    let before = value;
    value = keyed(value, focus::arrows(ui, id, focus::ACROSS));
    // The knob stays inside the slider at both ends.
    let (left, right) = (slider.left() + KNOB, slider.right() - KNOB);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.double_clicked() {
        value = 0.0;
    } else if response.is_pointer_button_down_on()
        && let Some(at) = response.interact_pointer_pos()
    {
        value = value_at(at.x, left, right);
    }
    if value != before {
        ui.ctx().request_repaint();
    }

    let painter = ui.painter();
    let middle = row.center().y;
    let label = "Brightness";
    text::line(
        painter,
        pos2(row.left(), middle),
        Align::Min,
        label,
        regular(14.0),
        theme::TEXT,
    );
    drawn.push(label.to_string());
    if let Some(number) = written(value) {
        text::line(
            painter,
            pos2(slider.left() - 8.0, middle),
            Align::Max,
            &number,
            regular(14.0),
            theme::QUIET,
        );
        drawn.push(number);
    }
    let ppp = painter.ctx().pixels_per_point();
    let high = pixels::width(ppp, 2.0);
    let line = Rect::from_min_size(
        pos2(left, pixels::edge(ppp, middle - high / 2.0)),
        vec2(right - left, high),
    );
    painter.rect_filled(line, 0.0, theme::LINE);
    let centre = pos2((left + right) / 2.0, middle);
    let tick = pixels::around(ppp, centre, vec2(2.0, 2.0 * TICK));
    painter.rect_filled(tick, 0.0, theme::BORDER);
    painter.circle_filled(pos2(place(value, left, right), middle), KNOB, theme::TEXT);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_values_go_both_ways() {
        let at = |x| value_at(x, 100.0, 220.0);
        assert_eq!(at(100.0), -3.0);
        assert_eq!(at(160.0), 0.0);
        assert_eq!(at(220.0), 3.0);
        assert_eq!(at(0.0), -3.0);
        assert_eq!(at(500.0), 3.0);
        // Ten points are half a stop; the nearest quarter is taken.
        assert_eq!(at(170.0), 0.5);
        assert_eq!(at(172.0), 0.5);
        assert_eq!(at(158.0), 0.0);
        assert!(at(158.0).is_sign_positive());
        assert_eq!(place(0.0, 100.0, 220.0), 160.0);
        assert_eq!(place(-3.0, 100.0, 220.0), 100.0);
        assert_eq!(place(1.5, 100.0, 220.0), 190.0);
    }

    #[test]
    fn arrows_step_by_a_quarter_and_shift_by_one() {
        assert_eq!(keyed(0.0, (1, false)), 0.25);
        assert_eq!(keyed(0.0, (-1, true)), -1.0);
        assert_eq!(keyed(2.5, (1, true)), 3.0);
        assert_eq!(keyed(-3.0, (-1, false)), -3.0);
        assert_eq!(keyed(0.25, (-1, false)), 0.0);
        assert_eq!(keyed(0.1, (0, false)), 0.1);
    }

    #[test]
    fn says_nothing_at_zero() {
        assert_eq!(written(0.0), None);
        assert_eq!(written(0.5), Some("+0.5".to_string()));
        assert_eq!(written(-1.25), Some("-1.25".to_string()));
        assert_eq!(written(2.0), Some("+2".to_string()));
    }

    #[test]
    fn tab_reaches_it_and_left_and_right_change_it() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut keys = focus::Keys::default();
        let mut value = 0.0;
        let mut press = |key, shift: bool| {
            for pressed in [true, false] {
                let modifiers = if shift {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                };
                let mut raw = egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    }],
                    ..egui::RawInput::default()
                };
                keys.take(&ctx, &mut raw, true);
                let row = Rect::from_min_size(pos2(20.0, 20.0), vec2(280.0, 32.0));
                let mut output = ctx.run_ui(raw, |root| {
                    value = ui(root, row, value, &mut Vec::new());
                    keys.finish(root.ctx(), false);
                });
                // Nothing is painted, so the font textures are not wanted.
                output.textures_delta.clear();
            }
            value
        };
        assert_eq!(
            press(egui::Key::ArrowRight, false),
            0.0,
            "without the focus"
        );
        press(egui::Key::Tab, false);
        assert_eq!(press(egui::Key::ArrowRight, false), 0.25);
        assert_eq!(press(egui::Key::ArrowRight, true), 1.25);
        assert_eq!(press(egui::Key::ArrowLeft, false), 1.0);
    }
}
