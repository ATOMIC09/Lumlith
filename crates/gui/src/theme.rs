//! Colours and sizes of the window.

use eframe::egui::Color32;

/// Window background.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x1F);
/// A world's tile without a picture.
pub const TILE: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x32);
/// The dashed line of the drop tile.
pub const DASHED: Color32 = Color32::from_rgb(0x5A, 0x61, 0x6B);
/// Text.
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEE, 0xF0);
/// Quiet text.
pub const QUIET: Color32 = Color32::from_rgb(0xAA, 0xB1, 0xBA);
/// Accent.
pub const ACCENT: Color32 = Color32::from_rgb(0xF5, 0xC5, 0x42);
/// A button of the accent's colour under the pointer.
pub const ACCENT_UNDER: Color32 = Color32::from_rgb(0xFF, 0xD3, 0x5C);
/// Something Lumlith cannot work without is missing.
pub const MISSING: Color32 = Color32::from_rgb(0xD1, 0x34, 0x38);
/// A row of that colour under the pointer.
pub const MISSING_UNDER: Color32 = Color32::from_rgb(0xD8, 0x3B, 0x3F);
/// Text on either of the two.
pub const ON_MISSING: Color32 = Color32::WHITE;

/// The top bar.
pub const BAR: Color32 = Color32::from_rgb(0x23, 0x26, 0x29);
/// The line between areas.
pub const LINE: Color32 = Color32::from_rgb(0x45, 0x4A, 0x52);
/// A button under the pointer.
pub const BUTTON: Color32 = Color32::from_rgb(0x3A, 0x3E, 0x45);

/// The side column.
pub const SIDE: Color32 = TILE;
/// The chosen segment.
pub const CHOSEN: Color32 = Color32::from_rgb(0x4A, 0x50, 0x5A);
/// The border of a field.
pub const BORDER: Color32 = Color32::from_rgb(0x54, 0x5A, 0x64);
/// The dark edge around a handle's line.
pub const DARK: Color32 = Color32::from_rgb(0x1F, 0x1A, 0x08);
/// The plate of the render box's grip: the dark colour at 80%.
pub const GRIP_PLATE: Color32 = Color32::from_rgba_unmultiplied_const(0x1F, 0x1A, 0x08, 204);

/// The time strip where the sun is at the horizon.
pub const SUNRISE: Color32 = Color32::from_rgb(0xF2, 0xA6, 0x5A);
/// The time strip where the sun is high.
pub const DAY: Color32 = Color32::from_rgb(0x8E, 0xC5, 0xF2);
/// The time strip where the sun is well below the horizon.
pub const NIGHT: Color32 = Color32::from_rgb(0x1B, 0x24, 0x40);

/// Width of the side column.
pub const SIDE_WIDTH: f32 = 320.0;
/// Space inside the side column's edges.
pub const SIDE_PADDING: f32 = 20.0;
/// Height of the status bar.
pub const STATUS_HEIGHT: f32 = 36.0;
/// Height of the top bar.
pub const BAR_HEIGHT: f32 = 48.0;
/// Gap between tiles.
pub const GAP: f32 = 4.0;
/// Corner radius of a tile.
pub const CORNER: u8 = 2;
/// Space from a tile's left edge to its text.
pub const TEXT_LEFT: f32 = 14.0;
/// Space from a tile's bottom edge to its text.
pub const TEXT_BOTTOM: f32 = 12.0;
/// Width of the line around the tile under the pointer.
pub const FOCUS_LINE: f32 = 3.0;
/// Seconds the hover and focus change takes.
pub const HOVER_SECONDS: f32 = 0.1;
/// Seconds a picture takes to fade in.
pub const FADE_SECONDS: f32 = 0.15;
/// How far the other tiles stay visible while a world opens.
pub const FADED: f32 = 0.35;
/// How far the picture and name of a world too old to be read stay visible.
pub const TOO_OLD: f32 = 0.4;
/// Height of the bar on the tile of an opening world.
pub const PROGRESS_HEIGHT: f32 = 3.0;
/// Darkness over a tile that holds an error.
pub const ERROR_SHADE: f32 = 0.78;
/// Darkness over the window while a folder is held over it.
pub const DROP_SHADE: f32 = 0.6;
/// Darkness over the map outside the render box while it is changed.
pub const BOX_SHADE: f32 = 0.4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_on_red_is_readable() {
        let light = |colour: Color32| {
            let linear = |c: u8| {
                let c = f64::from(c) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(colour.r()) + 0.7152 * linear(colour.g()) + 0.0722 * linear(colour.b())
        };
        for red in [MISSING, MISSING_UNDER] {
            let contrast = (light(ON_MISSING) + 0.05) / (light(red) + 0.05);
            assert!(contrast >= 4.5, "{contrast}");
        }
    }
}
