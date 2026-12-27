//! The small buttons of the queue's rows and their icons.

use eframe::egui::{self, Align, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, pos2, vec2};

use crate::fonts::regular;
use crate::{pixels, text, theme};

/// The small icons on the buttons.
#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Up,
    Down,
    Cross,
    Folder,
}

/// What a button shows.
#[derive(Clone, Copy)]
pub(crate) enum Face {
    Icon(Icon),
    Word(&'static str),
}

/// A small button at `rect`, cut at `list`.
pub(crate) fn button(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    list: Rect,
    face: Face,
) -> egui::Response {
    let response = ui.interact(rect.intersect(list), id, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
    }
    match face {
        Face::Icon(icon) => {
            let ppp = ui.ctx().pixels_per_point();
            let at = rect.center() - vec2(8.0, 8.0);
            let at = pos2(pixels::edge(ppp, at.x), pixels::edge(ppp, at.y));
            draw_icon(ui.painter(), at, icon);
        }
        Face::Word(word) => {
            text::line(
                ui.painter(),
                rect.center(),
                Align::Center,
                word,
                regular(14.0),
                theme::TEXT,
            );
        }
    }
    response
}

/// An icon in a 16 x 16 field at `at`, with round ends.
pub(crate) fn draw_icon(painter: &Painter, at: Pos2, icon: Icon) {
    let stroke = Stroke::new(1.6, theme::TEXT);
    let line = |from: [f32; 2], to: [f32; 2]| {
        let ends = [from, to].map(|[x, y]| at + vec2(x, y));
        painter.line_segment(ends, stroke);
        for end in ends {
            painter.circle_filled(end, stroke.width / 2.0, stroke.color);
        }
    };
    match icon {
        Icon::Up => {
            line([3.0, 10.0], [8.0, 5.0]);
            line([8.0, 5.0], [13.0, 10.0]);
        }
        Icon::Down => {
            line([3.0, 6.0], [8.0, 11.0]);
            line([8.0, 11.0], [13.0, 6.0]);
        }
        Icon::Cross => {
            line([3.0, 3.0], [13.0, 13.0]);
            line([13.0, 3.0], [3.0, 13.0]);
        }
        Icon::Folder => {
            let outline = [
                [1.0, 3.5],
                [6.0, 3.5],
                [8.0, 5.5],
                [15.0, 5.5],
                [15.0, 13.0],
                [1.0, 13.0],
            ];
            for (i, &from) in outline.iter().enumerate() {
                line(from, outline[(i + 1) % outline.len()]);
            }
        }
    }
}
