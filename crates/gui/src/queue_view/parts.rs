//! What both shapes of a row of the queue share: its picture, its word, its buttons and hints.

use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, pos2, vec2};
use project::{RenderId, RenderRow, RenderState};

use super::{Action, Face, Icon, LARGE_HINT, QueueView};
use crate::focus::{self, Region};
use crate::{about, pixels, theme};

/// A hint to draw over the rows.
pub(super) struct Hint {
    pub(super) anchor: Rect,
    pub(super) says: String,
    /// Beside the anchor, on its left, and not under it.
    pub(super) left: bool,
}

impl Hint {
    pub(super) fn under(anchor: Rect, says: &str) -> Hint {
        Hint {
            anchor,
            says: says.to_string(),
            left: false,
        }
    }
}

/// The word for a row's state.
pub(super) fn title(state: &RenderState) -> &'static str {
    match state {
        RenderState::Waiting => "Waiting",
        RenderState::Loading(_) => "Loading",
        RenderState::Rendering { .. } | RenderState::Writing => "Rendering",
        RenderState::Done { .. } => "Done",
        RenderState::Failed(_) => "Failed",
    }
}

/// The buttons of a row that is not running, from the right: face, what it asks, its id.
pub(super) fn faces(row: &RenderRow, waiting: &[RenderId]) -> Vec<(Face, Action, &'static str)> {
    let id = row.id;
    let mut faces = Vec::new();
    match row.state {
        RenderState::Waiting => {
            faces.push((Face::Icon(Icon::Cross), Action::Remove(id), "cancel"));
            let place = waiting.iter().position(|&w| w == id).unwrap_or(0);
            if place + 1 < waiting.len() {
                faces.push((Face::Icon(Icon::Down), Action::Down(id), "down"));
            }
            if place > 0 {
                faces.push((Face::Icon(Icon::Up), Action::Up(id), "up"));
            }
        }
        RenderState::Done { .. } => {
            faces.push((Face::Icon(Icon::Cross), Action::Remove(id), "remove"));
            faces.push((Face::Icon(Icon::Folder), Action::Reveal(id), "folder"));
            faces.push((Face::Word("Open"), Action::Open(id), "open"));
        }
        _ => {}
    }
    faces
}

impl QueueView {
    /// Draws a row's picture in `field` and takes a click on it.
    pub(super) fn picture(
        &mut self,
        ui: &mut egui::Ui,
        row: &RenderRow,
        field: Rect,
        large: Option<RenderId>,
        list: Rect,
        action: &mut Option<Action>,
    ) {
        let id = row.id;
        ui.painter().rect_filled(field, 2.0, theme::BACKGROUND);
        if let Some(texture) = self.texture(ui.ctx(), row) {
            let [w, h] = texture.resolution().map(|n| n as f32);
            let scale = (field.width() / w).min(field.height() / h);
            let shown = Rect::from_center_size(field.center(), vec2(w, h) * scale);
            // A mesh is not put on pixels by itself.
            let shown = pixels::rect(ui.ctx().pixels_per_point(), shown);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), shown, uv, Color32::WHITE);
        }
        let key = egui::Id::unique(("queue picture", id));
        match row.state {
            // Does what "Open" does, so Tab passes it by.
            RenderState::Done { .. } => {
                let response = ui.interact(field.intersect(list), key, Sense::CLICK);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    *action = Some(Action::Open(id));
                }
            }
            // The picture of a render under way opens the large view.
            RenderState::Rendering { .. } | RenderState::Writing => {
                let response = ui.interact(field.intersect(list), key, Sense::click());
                focus::stop_within(ui.ctx(), Region::Side, key, field, list.expand(6.0));
                self.reveal |= focus::arrived(ui.ctx(), key);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                // Nothing to say once it is shown.
                if large != Some(id) && about::tip_wanted(ui.ctx(), &response) {
                    self.hint = Some(Hint {
                        anchor: field,
                        says: LARGE_HINT.to_string(),
                        left: true,
                    });
                }
                if response.clicked() {
                    *action = Some(Action::Show(id));
                }
            }
            _ => {}
        }
    }
}
