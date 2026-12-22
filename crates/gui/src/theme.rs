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
