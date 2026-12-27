//! The sliders of the preview's side column: clouds, brightness, field of view, fog, blur and sunbeams.

use eframe::egui::{self, Align, CursorIcon, LayerId, Order, Rect, Sense, pos2, vec2};
use project::{BRIGHTNESS_STOPS, CLOUD_BASE};
use world::Dimension;

use crate::about::{tip, tip_wanted};
use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::world_info::commas;
use crate::{pixels, text, theme};

/// Width of the slider.
const WIDTH: f32 = 120.0;
/// Radius of the knob.
const KNOB: f32 = 6.0;
/// Half the height of the tick at the resting value.
const TICK: f32 = 5.0;
/// How near the pointer takes the marked value: one place may be too narrow to hit.
const SNAP: f32 = 4.0;
/// The same for a value without a mark; less, so that it takes less from the places around.
const CATCH: f32 = 3.0;

/// A slider with its label and value.
pub struct Slider {
    id: &'static str,
    label: &'static str,
    least: f32,
    most: f32,
    /// The value a double click brings back, marked by a tick.
    rest: f32,
    /// A value of note: marked by a second tick, easy to hit with the pointer, told by a hint.
    mark: Option<(f32, fn() -> String)>,
    /// A second value the pointer is taken to when near, where places are very narrow.
    catch: Option<f32>,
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
    least: -BRIGHTNESS_STOPS,
    most: BRIGHTNESS_STOPS,
    rest: 0.0,
    mark: None,
    catch: None,
    per_unit: 4.0,
    steps: [1, 4],
    // Nothing to say at 0.
    written: |value| (value != 0.0).then(|| format!("{value:+}")),
};

/// [`BRIGHTNESS`] with the value the game gives its own brightness setting, for its own light.
pub const GAME_BRIGHTNESS: Slider = Slider {
    written: |stops| Some(game_text(stops)),
    ..BRIGHTNESS
};

/// What is written beside the slider of the game's brightness.
fn game_text(stops: f32) -> String {
    format!("{}%", (project::game_brightness(stops) * 100.0).round())
}

/// The field of view in whole degrees.
pub const FIELD_OF_VIEW: Slider = Slider {
    id: "field of view",
    label: "Field of view",
    least: 30.0,
    most: 110.0,
    rest: 50.0,
    mark: None,
    catch: None,
    per_unit: 1.0,
    steps: [1, 10],
    written: |value| Some(format!("{}\u{b0}", value.round())),
};

/// The blur of the lens in percent; 0 is off.
pub const BLUR: Slider = Slider {
    id: "blur",
    label: "Blur",
    least: 0.0,
    most: 100.0,
    rest: 0.0,
    mark: None,
    catch: None,
    per_unit: 1.0,
    steps: [1, 10],
    written: |value| Some(percent_text(value)),
};

/// How strongly the light shows in the air, in percent; 0 is off.
pub const SUNBEAMS: Slider = Slider {
    id: "sunbeams",
    label: "Sunbeams",
    ..BLUR
};

/// What is written beside the sliders of the blur and the sunbeams.
fn percent_text(value: f32) -> String {
    match value.round() as u32 {
        0 => "Off".to_string(),
        percent => format!("{percent}%"),
    }
}

/// The height of the clouds: 0 is off, then from [`CLOUDS_LOWEST`] in even steps of
/// [`CLOUDS_STEP`] blocks, see [`cloud_height`].
pub const CLOUDS: Slider = Slider {
    id: "clouds",
    label: "Clouds",
    least: 0.0,
    most: CLOUDS_PLACES,
    rest: CLOUDS_USUAL,
    mark: Some((CLOUDS_USUAL, clouds_hint)),
    catch: Some(CLOUDS_128),
    per_unit: 1.0,
    // Eight places are 64 blocks.
    steps: [1, 8],
    written: |place| Some(clouds_text(place)),
};

/// The least height on the slider of the clouds, and the blocks between two places.
const CLOUDS_LOWEST: f64 = 64.0;
const CLOUDS_STEP: f64 = 8.0;
/// Its last place, at height 1,024.
const CLOUDS_PLACES: f32 = 121.0;
/// The place of height 128, a round height that is often wanted.
const CLOUDS_128: f32 = 9.0;
/// The place of the game's own height, 192.
const CLOUDS_USUAL: f32 = 17.0;

/// The height of the clouds at `place` of [`CLOUDS`]; none for "Off".
pub fn cloud_height(place: f32) -> Option<f64> {
    (place >= 1.0).then(|| CLOUDS_LOWEST + f64::from(place.min(CLOUDS_PLACES) - 1.0) * CLOUDS_STEP)
}

/// The place of [`CLOUDS`] whose height is nearest to `height`.
pub fn cloud_place(height: f64) -> f32 {
    let steps = ((height - CLOUDS_LOWEST) / CLOUDS_STEP).round() as f32;
    (1.0 + steps).clamp(1.0, CLOUDS_PLACES)
}

/// What is written beside the slider of the clouds.
fn clouds_text(place: f32) -> String {
    cloud_height(place).map_or_else(|| "Off".to_string(), |y| format!("Y {}", commas(y as u64)))
}

/// The hint of the mark of the clouds.
fn clouds_hint() -> String {
    format!("In the game: Y {CLOUD_BASE}")
}

/// The fog: 0 is off, then places from a full fog at [`FOG_FARTHEST`] blocks to one at
/// [`FOG_NEAREST`], see [`fog_blocks`].
pub const FOG: Slider = Slider {
    id: "fog",
    label: "Fog",
    least: 0.0,
    most: FOG_PLACES,
    rest: 0.0,
    mark: None,
    catch: None,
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

/// The slider [`FOG`] of a box in `dim`: in the Nether the game's own distance is marked.
pub fn fog_in(dim: Dimension) -> Slider {
    let mark =
        (dim == Dimension::Nether).then(|| (fog_place(NETHER_FOG), nether_hint as fn() -> String));
    Slider { mark, ..FOG }
}

/// The hint of the Nether's mark.
fn nether_hint() -> String {
    format!("In the game: {NETHER_FOG} blocks")
}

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

    /// The value the pointer at `x` picks: the marked or caught one when near it.
    fn pointed(&self, x: f32, left: f32, right: f32) -> f32 {
        let near = |value: f32, by: f32| (x - self.place(value, left, right)).abs() <= by;
        let marked = self.mark.map(|(mark, _)| mark);
        marked
            .filter(|&mark| near(mark, SNAP))
            .or(self.catch.filter(|&value| near(value, CATCH)))
            .unwrap_or_else(|| self.value_at(x, left, right))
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
        // A dimmed one is not in the order of Tab, has no pointing hand and keeps its value.
        if ui.is_enabled() {
            focus::stop(ui.ctx(), Region::Side, id, slider);
        }
        let before = value;
        value = self.keyed(value, focus::arrows(ui, id, focus::ACROSS));
        // The knob stays inside the slider at both ends.
        let (left, right) = (slider.left() + KNOB, slider.right() - KNOB);
        if response.hovered() && ui.is_enabled() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.double_clicked() {
            value = self.rest;
        } else if response.is_pointer_button_down_on()
            && let Some(at) = response.interact_pointer_pos()
        {
            value = self.pointed(at.x, left, right);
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
        let marked = self.mark.map(|(mark, _)| mark);
        for at in [Some(self.rest), marked].into_iter().flatten() {
            let centre = pos2(self.place(at, left, right), middle);
            let tick = pixels::around(ppp, centre, vec2(2.0, 2.0 * TICK));
            painter.rect_filled(tick, 0.0, theme::BORDER);
        }
        painter.circle_filled(
            pos2(self.place(value, left, right), middle),
            KNOB,
            theme::TEXT,
        );
        if let Some((_, hint)) = self.mark
            && tip_wanted(ui.ctx(), &response)
        {
            let says = hint();
            let layer = LayerId::new(Order::Tooltip, id.with("hint"));
            tip(&ui.ctx().layer_painter(layer), slider, &says);
            drawn.push(says);
        }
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
    fn the_clouds_go_from_off_over_64_to_1024_in_steps_of_8() {
        assert_eq!(cloud_height(0.0), None);
        assert_eq!(
            [1.0, 2.0, CLOUDS_USUAL, CLOUDS_PLACES].map(cloud_height),
            [Some(64.0), Some(72.0), Some(CLOUD_BASE), Some(1024.0)]
        );
        for place in 1..=121u8 {
            let place = f32::from(place);
            assert_eq!(cloud_place(cloud_height(place).unwrap()), place);
        }
        assert_eq!([-64.0, 195.0, 2048.0].map(cloud_place), [1.0, 17.0, 121.0]);
        assert_eq!(cloud_place(1024.0), CLOUDS_PLACES);
        assert_eq!(cloud_height(CLOUDS_128), Some(128.0));
        assert_eq!(clouds_text(CLOUDS_PLACES), "Y 1,024");
        assert_eq!(clouds_text(0.0), "Off");
        assert_eq!(clouds_text(CLOUDS_USUAL), "Y 192");
        assert_eq!(clouds_hint(), "In the game: Y 192");
        assert_eq!(CLOUDS.keyed(0.0, (1, false)), 1.0);
        assert_eq!(CLOUDS.keyed(1.0, (-1, false)), 0.0);
        assert_eq!(CLOUDS.keyed(CLOUDS_USUAL, (1, true)), 25.0);
        let tick = CLOUDS.place(CLOUDS_USUAL, 100.0, 208.0);
        assert_eq!(CLOUDS.pointed(tick + SNAP, 100.0, 208.0), CLOUDS_USUAL);
        assert_eq!(CLOUDS.pointed(100.0, 100.0, 208.0), 0.0);
        let at = CLOUDS.place(CLOUDS_128, 100.0, 208.0);
        for x in [at - 2.0, at, at + 2.0] {
            assert_eq!(CLOUDS.pointed(x.round(), 100.0, 208.0), CLOUDS_128);
        }
    }

    #[test]
    fn blur_goes_from_off_to_100_percent() {
        assert_eq!(BLUR.value_at(0.0, 0.0, 100.0), 0.0);
        assert_eq!(BLUR.value_at(40.0, 0.0, 100.0), 40.0);
        assert_eq!(BLUR.value_at(900.0, 0.0, 100.0), 100.0);
        assert_eq!(
            (percent_text(0.0), percent_text(1.0)),
            ("Off".into(), "1%".into())
        );
        assert_eq!(BLUR.keyed(0.0, (1, true)), 10.0);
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

    #[test]
    fn the_nether_marks_96_blocks_and_the_pointer_takes_it_nearby() {
        let fog = fog_in(Dimension::Nether);
        let (left, right) = (100.0, 208.0);
        let (mark, _) = fog.mark.unwrap();
        let tick = fog.place(mark, left, right);
        let at = |x| fog_blocks(fog.pointed(x, left, right));
        assert_eq!(fog_blocks(fog.value_at(tick, left, right)), 96.0);
        assert_eq!([tick - SNAP, tick, tick + SNAP].map(at), [96.0, 96.0, 96.0]);
        assert_ne!(at(tick - SNAP - 1.0), 96.0);
        assert_ne!(at(tick + SNAP + 1.0), 96.0);
        // The arrows still reach the places beside it.
        for way in [-1, 1] {
            let beside = fog.keyed(mark, (way, false));
            assert_eq!(beside, mark + way as f32);
            assert_ne!(fog_blocks(beside), 96.0);
        }
        for dim in [Dimension::Overworld, Dimension::End] {
            let fog = fog_in(dim);
            assert!(fog.mark.is_none());
            assert_eq!(
                fog.pointed(tick + 3.0, left, right),
                fog.value_at(tick + 3.0, left, right)
            );
        }
    }

    #[test]
    fn a_hint_in_the_nether_tells_the_number_inside_a_small_window() {
        assert_eq!(nether_hint(), "In the game: 96 blocks");
        for dim in [Dimension::Nether, Dimension::Overworld, Dimension::End] {
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::fonts::system_fonts().unwrap());
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
            // The last row that fits, at the right end of the window.
            let row = Rect::from_min_size(pos2(520.0, 468.0), vec2(268.0, 32.0));
            let mut drawn = Vec::new();
            // The first frame places the slider, later ones see the pointer on it.
            for _ in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(pos2(728.0, 484.0))],
                    ..egui::RawInput::default()
                };
                let mut output = ctx.run_ui(raw, |root| {
                    drawn.clear();
                    fog_in(dim).ui(root, row, 0.0, &mut drawn);
                    let anchor = row.with_min_x(row.right() - WIDTH);
                    let painter = root.ctx().layer_painter(LayerId::background());
                    let (plate, _) = crate::about::tip_plate(&painter, anchor, &nether_hint());
                    assert!(screen.contains_rect(plate), "{plate:?}");
                });
                output.textures_delta.clear();
            }
            let told = drawn.contains(&nether_hint());
            assert_eq!(told, dim == Dimension::Nether, "{dim:?}");
        }
    }
}
