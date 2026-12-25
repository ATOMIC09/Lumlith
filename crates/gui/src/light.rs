//! The light of the map: what the user set, one setting for the whole program run, and its
//! controls in the side column, a dial for the sun and two switches.

use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, Vec2, vec2};
use map::MapLevel;
use project::MapShade;

use crate::focus::{self, Region};
use crate::{pixels, switch, theme};

/// Height of the block of controls.
pub const HEIGHT: f32 = 2.0 * switch::HEIGHT;
/// Room between the dial and the switches.
pub const GAP: f32 = 20.0;
/// Radius of the sun's dot.
const DOT: f32 = 4.0;
/// The lowest sun of the dial, at its rim.
const LOWEST: u8 = 15;
/// The highest sun, at the dial's centre.
const HIGHEST: u8 = 90;
/// The degrees an arrow turns or lifts the sun, and with Shift turns it.
const STEP: i32 = 5;
const LARGE_STEP: i32 = 45;

/// The light of the map as the user set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Light {
    /// Slopes, shadows and water depth are drawn.
    pub shading: bool,
    /// The sun in compass degrees: 0 north, 90 east.
    pub azimuth: u16,
    /// The sun's degrees above the horizon.
    pub altitude: u8,
    /// Water is darkened by its depth, as far as the zoom lets it.
    pub water: bool,
}

impl Default for Light {
    fn default() -> Light {
        Light {
            shading: true,
            azimuth: 315,
            altitude: 55,
            water: true,
        }
    }
}

impl Light {
    /// What the map is drawn with at `level`.
    pub fn shade(self, level: MapLevel) -> Option<MapShade> {
        self.shading.then(|| MapShade {
            azimuth: f64::from(self.azimuth),
            altitude: f64::from(self.altitude),
            water_depth: if self.water {
                water_strength(level)
            } else {
                0.0
            },
        })
    }

    /// What a script's line says of the light.
    pub fn line(self) -> String {
        if !self.shading {
            return "light off".to_string();
        }
        let water = if self.water { "on" } else { "off" };
        format!("light sun {} {} water {water}", self.azimuth, self.altitude)
    }
}

/// How much water is darkened by its depth at `level`: close up the ground under it is wanted.
fn water_strength(level: MapLevel) -> f32 {
    match level.pixels_per_block() {
        0..=2 => 1.0,
        3..=4 => 0.5,
        _ => 0.0,
    }
}

/// The light with the sun at `offset` from the centre of a dial of `radius`.
fn aimed(light: Light, offset: Vec2, radius: f32) -> Light {
    let far = offset.length();
    let span = f32::from(HIGHEST - LOWEST);
    let altitude = (f32::from(HIGHEST) - span * far.min(radius) / radius).round() as u8;
    // The centre has no direction.
    let azimuth = if far > 0.0 {
        let degrees = offset.x.atan2(-offset.y).to_degrees().round() as i32;
        degrees.rem_euclid(360) as u16
    } else {
        light.azimuth
    };
    Light {
        azimuth,
        altitude,
        ..light
    }
}

/// Where the sun's dot lies from the centre of a dial of `radius`.
fn dot_offset(light: Light, radius: f32) -> Vec2 {
    let span = f32::from(HIGHEST - LOWEST);
    let far = f32::from(HIGHEST - light.altitude) / span * radius;
    let (sin, cos) = f32::from(light.azimuth).to_radians().sin_cos();
    vec2(sin * far, -cos * far)
}

/// The light after arrow presses: `turn` across and `lift` up, each with whether Shift was held.
fn keyed(light: Light, (turn, big): (i32, bool), (lift, _): (i32, bool)) -> Light {
    let step = if big { LARGE_STEP } else { STEP };
    let azimuth = (i32::from(light.azimuth) + turn * step).rem_euclid(360) as u16;
    let range = (i32::from(LOWEST), i32::from(HIGHEST));
    let altitude = (i32::from(light.altitude) + lift * STEP).clamp(range.0, range.1) as u8;
    Light {
        azimuth,
        altitude,
        ..light
    }
}

/// Where the light is kept for this run of the program.
fn id() -> egui::Id {
    egui::Id::unique("map light")
}

/// The light set, in every world and dimension.
pub fn current(ctx: &egui::Context) -> Light {
    ctx.data(|d| d.get_temp(id())).unwrap_or_default()
}

/// Sets the light.
pub fn set(ctx: &egui::Context, light: Light) {
    ctx.data_mut(|d| d.insert_temp(id(), light));
}

/// The place of the switch `i` rows down, right of the dial of `block`.
pub fn row(block: Rect, i: f32) -> Rect {
    let top = block.top() + i * switch::HEIGHT;
    let left = block.left() + HEIGHT + GAP;
    Rect::from_min_max(
        egui::pos2(left, top),
        egui::pos2(block.right(), top + switch::HEIGHT),
    )
}

/// The dial and the switches in `block`; true while the pointer holds the sun.
pub fn ui(ui: &mut egui::Ui, block: Rect, drawn: &mut Vec<String>) -> bool {
    let before = current(ui.ctx());
    let mut light = before;
    switch::ui(
        ui,
        row(block, 0.0),
        "Shading",
        &mut light.shading,
        Region::Side,
        drawn,
    );
    // Without shading the sun and the water are dimmed and do not react.
    let mut rest = switch::dimmed(ui, block, light.shading);
    let square = Rect::from_min_size(block.min, Vec2::splat(HEIGHT));
    let held = dial(&mut rest, square, &mut light);
    switch::ui(
        &mut rest,
        row(block, 1.0),
        "Water depth",
        &mut light.water,
        Region::Side,
        drawn,
    );
    if light != before {
        set(ui.ctx(), light);
        ui.ctx().request_repaint();
    }
    held
}

/// The sky seen from above, north up, with the sun on it.
fn dial(ui: &mut egui::Ui, square: Rect, light: &mut Light) -> bool {
    let id = egui::Id::unique("sun dial");
    let response = ui.interact(square, id, Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point();
    let centre = pixels::rect(ppp, square).center();
    let radius = square.width() / 2.0;
    let held = ui.is_enabled() && response.is_pointer_button_down_on();
    if ui.is_enabled() {
        focus::stop(ui.ctx(), Region::Side, id, square);
        let turn = focus::arrows(ui, id, focus::ACROSS);
        let lift = focus::arrows(ui, id, focus::UPWARD);
        *light = keyed(*light, turn, lift);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    if response.double_clicked() {
        let usual = Light::default();
        (light.azimuth, light.altitude) = (usual.azimuth, usual.altitude);
    } else if held && let Some(at) = response.interact_pointer_pos() {
        *light = aimed(*light, at - centre, radius);
    }

    paint(ui.painter(), centre, radius, dot_offset(*light, radius));
    held
}

/// Draws a dial of `radius` with the sun at `sun` from its centre.
pub fn paint(painter: &egui::Painter, centre: egui::Pos2, radius: f32, sun: Vec2) {
    let line = pixels::width(painter.ctx().pixels_per_point(), 1.0);
    painter.circle(
        centre,
        radius,
        theme::BACKGROUND,
        Stroke::new(line, theme::BORDER),
    );
    let sun = centre + sun;
    painter.line_segment([centre, sun], Stroke::new(line, theme::QUIET));
    painter.circle_filled(sun, DOT, theme::ACCENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sun(azimuth: u16, altitude: u8) -> Light {
        Light {
            azimuth,
            altitude,
            ..Light::default()
        }
    }

    #[test]
    fn a_place_on_the_dial_is_a_direction_and_a_height() {
        let start = Light::default();
        let at = |x, y| aimed(start, vec2(x, y), 32.0);
        assert_eq!(at(0.0, -32.0), sun(0, 15));
        assert_eq!(at(16.0, 0.0), sun(90, 53));
        assert_eq!(at(0.0, 32.0), sun(180, 15));
        // Outside the rim: the lowest.
        assert_eq!(at(-100.0, 0.0), sun(270, 15));
        // The centre keeps the direction.
        assert_eq!(at(0.0, 0.0), sun(315, 90));
    }

    #[test]
    fn the_dot_lies_where_it_was_put() {
        for azimuth in [0, 45, 133, 270, 359] {
            for altitude in [15, 30, 55, 89] {
                let light = sun(azimuth, altitude);
                let back = aimed(Light::default(), dot_offset(light, 32.0), 32.0);
                assert_eq!(back, light);
            }
        }
        assert_eq!(dot_offset(sun(123, 90), 32.0).length(), 0.0);
        assert!((dot_offset(sun(90, 15), 32.0) - vec2(32.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn arrows_turn_round_the_compass_and_stop_at_the_heights() {
        let still = (0, false);
        let start = sun(357, 88);
        assert_eq!(keyed(start, (1, false), still), sun(2, 88));
        assert_eq!(keyed(sun(2, 20), (-1, true), still), sun(317, 20));
        assert_eq!(keyed(start, still, (1, false)), sun(357, 90));
        assert_eq!(keyed(sun(2, 20), still, (-1, false)), sun(2, 15));
        assert_eq!(keyed(sun(2, 17), still, (-1, true)), sun(2, 15));
    }

    #[test]
    fn water_darkens_less_the_closer_one_is() {
        let strength = |n, p| {
            let level = MapLevel::new(n, p).unwrap();
            Light::default().shade(level).unwrap().water_depth
        };
        assert_eq!(strength(16, 1), 1.0);
        assert_eq!(strength(1, 1), 1.0);
        assert_eq!(strength(1, 2), 1.0);
        assert_eq!(strength(1, 4), 0.5);
        assert_eq!(strength(1, 8), 0.0);
        assert_eq!(strength(1, 64), 0.0);
        let dry = Light {
            water: false,
            ..Light::default()
        };
        assert_eq!(dry.shade(MapLevel::ONE).unwrap().water_depth, 0.0);
        let off = Light {
            shading: false,
            ..Light::default()
        };
        assert_eq!(off.shade(MapLevel::ONE), None);
    }

    /// One frame of a window with the block in it.
    fn frame(ctx: &egui::Context, keys: &mut focus::Keys, events: Vec<egui::Event>) {
        let mut raw = egui::RawInput {
            events,
            ..egui::RawInput::default()
        };
        keys.take(ctx, &mut raw, true);
        let mut output = ctx.run_ui(raw, |root| {
            let block = Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(280.0, HEIGHT));
            ui(root, block, &mut Vec::new());
            keys.finish(root.ctx(), false);
        });
        // Nothing is painted, so the font textures are not wanted.
        output.textures_delta.clear();
    }

    fn press(ctx: &egui::Context, keys: &mut focus::Keys, key: egui::Key) {
        for pressed in [true, false] {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            frame(ctx, keys, vec![event]);
        }
    }

    #[test]
    fn tab_reaches_the_dial_only_with_shading_on() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut keys = focus::Keys::default();
        frame(&ctx, &mut keys, Vec::new());
        // Shading, then the dial.
        press(&ctx, &mut keys, egui::Key::Tab);
        press(&ctx, &mut keys, egui::Key::Tab);
        press(&ctx, &mut keys, egui::Key::ArrowRight);
        press(&ctx, &mut keys, egui::Key::ArrowUp);
        assert_eq!((current(&ctx).azimuth, current(&ctx).altitude), (320, 60));

        set(
            &ctx,
            Light {
                shading: false,
                ..current(&ctx)
            },
        );
        press(&ctx, &mut keys, egui::Key::ArrowRight);
        assert_eq!(current(&ctx).azimuth, 320);
    }
}
