//! The sliders of the preview's side column: brightness, field of view and fog.

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::{pixels, text, theme};

/// Width of the slider.
const WIDTH: f32 = 120.0;
/// Radius of the knob.
const KNOB: f32 = 6.0;
/// Half the height of the tick at the resting value.
const TICK: f32 = 5.0;

/// A slider with its label and value.
pub struct Slider {
    id: &'static str,
    label: &'static str,
    least: f32,
    most: f32,
    /// The value a double click brings back, marked by a tick.
    rest: f32,
    /// Least steps in one unit.
    per_unit: f32,
    /// The least steps an arrow moves, and with Shift.
    steps: [i32; 2],
    /// What is written beside the slider.
    written: fn(f32) -> Option<String>,
}

/// The brightness of the picture: the exposure in stops, by quarters.
pub const BRIGHTNESS: Slider = Slider {
    id: "brightness",
    label: "Brightness",
    least: -3.0,
    most: 3.0,
    rest: 0.0,
    per_unit: 4.0,
    steps: [1, 4],
    // Nothing to say at 0.
    written: |value| (value != 0.0).then(|| format!("{value:+}")),
};

/// The field of view in whole degrees.
pub const FIELD_OF_VIEW: Slider = Slider {
    id: "field of view",
    label: "Field of view",
    least: 30.0,
    most: 110.0,
    rest: 50.0,
    per_unit: 1.0,
    steps: [1, 10],
    written: |value| Some(format!("{}\u{b0}", value.round())),
};

/// The fog: 0 is off, then places from a full fog at [`FOG_FARTHEST`] blocks to one at
/// [`FOG_NEAREST`], see [`fog_blocks`].
pub const FOG: Slider = Slider {
    id: "fog",
    label: "Fog",
    least: 0.0,
    most: FOG_PLACES,
    rest: 0.0,
    per_unit: 1.0,
    // Ten places halve or double the distance.
    steps: [1, 10],
    written: |place| Some(fog_text(place)),
};

/// The distances at the two ends of the fog slider, without "Off".
const FOG_FARTHEST: f32 = 2048.0;
const FOG_NEAREST: f32 = 64.0;
/// The last place of the fog slider: five halvings of ten places each after place 1.
const FOG_PLACES: f32 = 51.0;
/// The distance of the Nether's fog in the game.
const NETHER_FOG: f32 = 96.0;

/// The distance of the full fog in blocks at `place` of [`FOG`]; 0 for no fog. Even steps are
/// even factors.
pub fn fog_blocks(place: f32) -> f32 {
    if place < 1.0 {
        return 0.0;
    }
    let share = (place.min(FOG_PLACES) - 1.0) / (FOG_PLACES - 1.0);
    let blocks = (FOG_FARTHEST * (FOG_NEAREST / FOG_FARTHEST).powf(share)).round();
    // The Nether's distance lies between two even steps; the place beside it stands for it.
    if (blocks - NETHER_FOG).abs() <= 1.0 {
        NETHER_FOG
    } else {
        blocks
    }
}

/// The place of [`FOG`] whose distance is nearest to `blocks`.
pub fn fog_place(blocks: f32) -> f32 {
    if blocks <= 0.0 {
        return 0.0;
    }
    let share = (blocks / FOG_FARTHEST).ln() / (FOG_NEAREST / FOG_FARTHEST).ln();
    (1.0 + share * (FOG_PLACES - 1.0))
        .round()
        .clamp(1.0, FOG_PLACES)
}

/// What is written beside the fog slider.
fn fog_text(place: f32) -> String {
    let blocks = fog_blocks(place) as u32;
    match blocks {
        0 => "Off".to_string(),
        _ => format!("{blocks} blocks"),
    }
}

impl Slider {
    /// `value` in least steps.
    fn count(&self, value: f32) -> i32 {
        (value * self.per_unit).round() as i32
    }

    /// The value at `x` on a slider whose ends are at `left` and `right`.
    fn value_at(&self, x: f32, left: f32, right: f32) -> f32 {
        let value = self.least + (x - left) / (right - left) * (self.most - self.least);
        // Through whole steps: never a negative zero.
        self.count(value.clamp(self.least, self.most)) as f32 / self.per_unit
    }

    /// Where the knob of `value` lies between `left` and `right`.
    fn place(&self, value: f32, left: f32, right: f32) -> f32 {
        let share = (value.clamp(self.least, self.most) - self.least) / (self.most - self.least);
        left + share * (right - left)
    }

    /// The value after arrow presses.
    fn keyed(&self, value: f32, step: (i32, bool)) -> f32 {
        if step.0 == 0 {
            return value;
        }
        let range = (self.count(self.least), self.count(self.most));
        focus::stepped(self.count(value), step, self.steps, range) as f32 / self.per_unit
    }

    /// The row with its label and slider in `row`; returns the value now.
    pub fn ui(&self, ui: &mut egui::Ui, row: Rect, mut value: f32, drawn: &mut Vec<String>) -> f32 {
        let slider = Rect::from_min_max(pos2(row.right() - WIDTH, row.top()), row.max);
        let id = egui::Id::unique(self.id);
        let response = ui.interact(slider, id, Sense::click_and_drag());
        focus::stop(ui.ctx(), Region::Side, id, slider);
        let before = value;
        value = self.keyed(value, focus::arrows(ui, id, focus::ACROSS));
        // The knob stays inside the slider at both ends.
        let (left, right) = (slider.left() + KNOB, slider.right() - KNOB);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.double_clicked() {
            value = self.rest;
        } else if response.is_pointer_button_down_on()
            && let Some(at) = response.interact_pointer_pos()
        {
            value = self.value_at(at.x, left, right);
        }
        if value != before {
            ui.ctx().request_repaint();
        }

        let painter = ui.painter();
        let middle = row.center().y;
        text::line(
            painter,
            pos2(row.left(), middle),
            Align::Min,
            self.label,
            regular(14.0),
            theme::TEXT,
        );
        drawn.push(self.label.to_string());
        if let Some(number) = (self.written)(value) {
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
        let centre = pos2(self.place(self.rest, left, right), middle);
        let tick = pixels::around(ppp, centre, vec2(2.0, 2.0 * TICK));
        painter.rect_filled(tick, 0.0, theme::BORDER);
        painter.circle_filled(
            pos2(self.place(value, left, right), middle),
            KNOB,
            theme::TEXT,
        );
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_values_go_both_ways() {
        let at = |x| BRIGHTNESS.value_at(x, 100.0, 220.0);
        let place = |v, l, r| BRIGHTNESS.place(v, l, r);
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
        assert_eq!(BRIGHTNESS.keyed(0.0, (1, false)), 0.25);
        assert_eq!(BRIGHTNESS.keyed(0.0, (-1, true)), -1.0);
        assert_eq!(BRIGHTNESS.keyed(2.5, (1, true)), 3.0);
        assert_eq!(BRIGHTNESS.keyed(-3.0, (-1, false)), -3.0);
        assert_eq!(BRIGHTNESS.keyed(0.25, (-1, false)), 0.0);
        assert_eq!(BRIGHTNESS.keyed(0.1, (0, false)), 0.1);
    }

    #[test]
    fn says_nothing_at_zero() {
        assert_eq!((BRIGHTNESS.written)(0.0), None);
        assert_eq!((BRIGHTNESS.written)(0.5), Some("+0.5".to_string()));
        assert_eq!((BRIGHTNESS.written)(-1.25), Some("-1.25".to_string()));
        assert_eq!((BRIGHTNESS.written)(2.0), Some("+2".to_string()));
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
                    value = BRIGHTNESS.ui(root, row, value, &mut Vec::new());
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

    #[test]
    fn the_fog_goes_from_off_over_2048_to_64_blocks_by_even_factors() {
        assert_eq!(
            [0.0, 1.0, 11.0, 51.0].map(fog_blocks),
            [0.0, 2048.0, 1024.0, 64.0]
        );
        for place in 0..=51u8 {
            let place = f32::from(place);
            assert_eq!(fog_place(fog_blocks(place)), place);
        }
        // The Nether's distance in the game is one of the places, exactly.
        assert_eq!(fog_blocks(fog_place(96.0)), 96.0);
        assert_eq!(fog_text(fog_place(96.0)), "96 blocks");
        assert_eq!(fog_place(5000.0), 1.0);
        assert_eq!(fog_place(10.0), 51.0);
        assert_eq!(FOG.keyed(0.0, (1, false)), 1.0);
        assert_eq!(FOG.keyed(1.0, (1, true)), 11.0);
        assert_eq!(fog_text(0.0), "Off");
        assert_eq!(fog_text(1.0), "2048 blocks");
        assert_eq!(fog_text(11.0), "1024 blocks");
        assert_eq!(fog_text(51.0), "64 blocks");
    }

    #[test]
    fn the_field_of_view_goes_from_30_to_110_in_whole_degrees() {
        let fov = FIELD_OF_VIEW;
        let at = |x| fov.value_at(x, 0.0, 160.0);
        assert_eq!(
            (at(-9.0), at(0.0), at(160.0), at(900.0)),
            (30.0, 30.0, 110.0, 110.0)
        );
        assert_eq!((at(40.0), at(41.0)), (50.0, 51.0));
        assert_eq!(fov.place(fov.rest, 0.0, 160.0), 40.0);
        assert_eq!(fov.keyed(50.0, (1, false)), 51.0);
        assert_eq!(fov.keyed(50.0, (-1, true)), 40.0);
        assert_eq!(fov.keyed(110.0, (1, false)), 110.0);
        assert_eq!((fov.written)(50.0), Some("50\u{b0}".to_string()));
    }
}
