//! The parts of an opened world's screen below the top bar.

use eframe::egui::{self, Align, Pos2, Rect, pos2};

use crate::{pixels, theme};

/// The parts of the screen below the top bar.
pub struct Areas {
    /// The map or the picture.
    pub main: Rect,
    /// The status bar.
    pub status: Rect,
    /// The side column.
    pub side: Rect,
}

impl Areas {
    /// Divides the room below the top bar, on whole pixels.
    pub fn of(below: Rect, ppp: f32) -> Areas {
        let side_left = pixels::edge(ppp, below.right() - theme::SIDE_WIDTH);
        let status_top = pixels::edge(ppp, below.bottom() - theme::STATUS_HEIGHT);
        // A line of 1 lies between areas.
        let line = pixels::width(ppp, 1.0);
        let left_right = side_left - line;
        Areas {
            main: Rect::from_min_max(below.min, pos2(left_right, status_top - line)),
            status: Rect::from_min_max(
                pos2(below.left(), status_top),
                pos2(left_right, below.bottom()),
            ),
            side: Rect::from_min_max(pos2(side_left, below.top()), below.max),
        }
    }

    /// The backgrounds and the lines between them.
    pub fn paint(&self, painter: &egui::Painter) {
        painter.rect_filled(self.side, 0.0, theme::SIDE);
        painter.rect_filled(self.status, 0.0, theme::BAR);
        let across = Rect::from_min_max(self.main.left_bottom(), self.status.right_top());
        painter.rect_filled(across, 0.0, theme::LINE);
        let down = Rect::from_min_max(
            pos2(self.main.right(), self.side.top()),
            self.side.left_bottom(),
        );
        painter.rect_filled(down, 0.0, theme::LINE);
    }
}

/// A plain text in the middle of `area`.
pub fn message(ui: &egui::Ui, area: Rect, text: &str, colour: egui::Color32) -> f32 {
    let painter = ui.painter();
    let galley = painter.layout(
        crate::text::shown(text).into_owned(),
        egui::FontId::proportional(14.0),
        colour,
        (area.width() - 64.0).max(0.0),
    );
    let at: Pos2 = pos2(area.center().x - galley.size().x / 2.0, area.center().y);
    let height = galley.size().y;
    crate::text::galley(painter, at, Align::Min, galley, colour);
    height
}
