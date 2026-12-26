//! The "Save to" row: a label and a field with the folder's name, which asks for another one.

use std::path::Path;

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::opened::one_line;
use crate::text::shown;
use crate::{pixels, text, theme};

/// What stands left of the field.
const LABEL: &str = "Save to";
/// Room between the field's edge, the icon and the name.
const PADDING: f32 = 10.0;
/// Width and height of the folder icon.
const ICON: egui::Vec2 = vec2(16.0, 12.0);

/// The folder's own name, or all of the path where it has none, as at a drive's root.
fn shown_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Draws the row with the label at `left` and the field `field`; true when a click, Enter or
/// Space asks for another folder.
pub fn ui(
    ui: &mut egui::Ui,
    left: f32,
    field: Rect,
    folder: Option<&Path>,
    drawn: &mut Vec<String>,
) -> bool {
    let response = ui.interact(field, egui::Id::unique("save to"), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, field);
    let hovered = response.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let ppp = painter.ctx().pixels_per_point();
    let middle = field.center().y;
    text::line(
        painter,
        pos2(left, middle),
        Align::Min,
        LABEL,
        regular(14.0),
        theme::QUIET,
    );
    drawn.push(LABEL.to_string());

    let border = if hovered { theme::QUIET } else { theme::BORDER };
    painter.rect(
        pixels::rect(ppp, field),
        3.0,
        theme::BACKGROUND,
        Stroke::new(pixels::width(ppp, 1.0), border),
        StrokeKind::Inside,
    );
    let at = pos2(field.left() + PADDING, middle - ICON.y / 2.0);
    icon(painter, pixels::rect(ppp, Rect::from_min_size(at, ICON)));
    if let Some(folder) = folder {
        let x = field.left() + 2.0 * PADDING + ICON.x;
        let name = shown_name(folder);
        let galley = one_line(painter, &name, 14.0, field.right() - PADDING - x);
        text::galley(painter, pos2(x, middle), Align::Min, galley, theme::TEXT);
        drawn.push(name);
        let full = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        let full = full.display().to_string();
        return response.on_hover_text(shown(&full)).clicked();
    }
    response.clicked()
}

/// A folder drawn with lines in `area`: the tab on the left, then the body.
fn icon(painter: &egui::Painter, area: Rect) {
    let point = |x: f32, y: f32| area.min + vec2(x * area.width(), y * area.height());
    let outline = vec![
        point(0.0, 0.0),
        point(0.36, 0.0),
        point(0.52, 0.2),
        point(1.0, 0.2),
        point(1.0, 1.0),
        point(0.0, 1.0),
    ];
    painter.add(Shape::closed_line(outline, Stroke::new(1.4, theme::TEXT)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_own_name_is_shown() {
        let name = |p: &str| shown_name(Path::new(p));
        assert_eq!(name("a/Lumlith"), "Lumlith");
        assert_eq!(name("a/My renders/"), "My renders");
        let long = "x".repeat(300);
        assert_eq!(name(&format!("a/{long}")), long);
        if cfg!(windows) {
            assert_eq!(name(r"D:\"), r"D:\");
            assert_eq!(name(r"D:\Pictures\"), "Pictures");
        } else {
            assert_eq!(name("/"), "/");
        }
    }

    #[test]
    fn a_long_name_is_cut_to_the_field() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
            let long = one_line(root.painter(), &"long ".repeat(40), 14.0, 154.0);
            assert!(long.elided && long.size().x <= 154.5);
            assert!(!one_line(root.painter(), "Lumlith", 14.0, 154.0).elided);
        });
        output.textures_delta.clear();
    }
}
