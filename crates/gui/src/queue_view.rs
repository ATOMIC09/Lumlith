//! The rows of the render queue in the preview's column.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, ColorImage, CursorIcon, FontId, Painter, Rect, Sense, Stroke, TextFormat,
    TextureHandle, TextureOptions, pos2, vec2,
};
use project::{Picture, RenderId, RenderRow, RenderState};

use crate::about;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::row_button::{Face, button};
pub(crate) use crate::row_button::{Icon, draw_icon};
use crate::text::shown;
use crate::{pixels, text, theme};

/// The field of a row's picture.
const PICTURE: egui::Vec2 = vec2(112.0, 63.0);
/// Space between the picture and the words.
const BESIDE: f32 = 8.0;
/// The side of a small button, and its height with a word.
const BUTTON: f32 = 32.0;
/// Space between two rows.
const BETWEEN: f32 = 10.0;
/// Height of a row's progress bar.
pub const BAR: f32 = 4.0;
/// What the folder button of a finished row does.
const FOLDER_HINT: &str = "Show in folder";
/// What a click on the running row's picture does.
const LARGE_HINT: &str = "Show large";

/// What a click on a row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// One place to the front.
    Up(RenderId),
    /// One place to the back.
    Down(RenderId),
    /// Cancel or take away.
    Remove(RenderId),
    /// Show the finished picture.
    Open(RenderId),
    /// Show its file in its folder.
    Reveal(RenderId),
    /// Show the running render large.
    Show(RenderId),
    /// End the running render as it is.
    Finish(RenderId),
}

/// The state of the list between frames.
#[derive(Default)]
pub struct QueueView {
    /// How far the list is moved up, in points.
    offset: f32,
    /// The textures of the rows' pictures, each with the picture it was made of.
    textures: HashMap<RenderId, (Arc<Picture>, TextureHandle)>,
    /// What went wrong when a row was opened.
    errors: HashMap<RenderId, String>,
    /// A button of the row in hand just got the focus.
    reveal: bool,
    /// The control whose hint is to show, and the hint.
    hint: Option<(Rect, &'static str)>,
    /// Something of the running row was on screen in the last call.
    running_seen: bool,
}

/// Whether the queue works on a render in this state.
pub fn running(state: &RenderState) -> bool {
    matches!(
        state,
        RenderState::Loading(_) | RenderState::Rendering { .. } | RenderState::Writing
    )
}

/// "1024 samples", or "612 of 1024 samples" for a render that has fewer than were asked for.
pub fn samples_text(has: u32, asked: u32) -> String {
    if has < asked {
        format!("{has} of {asked} samples")
    } else {
        format!("{asked} samples")
    }
}

/// The lines of a text no wider than `width`, at most `rows` of them, the rest cut with `…`.
fn galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
    rows: usize,
) -> Arc<egui::Galley> {
    let format = TextFormat::simple(font, colour);
    let mut job = LayoutJob::single_section(shown(text).into_owned(), format);
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: rows,
        ..TextWrapping::default()
    };
    painter.layout_job(job)
}

impl QueueView {
    /// Says in the row of `id` that something went wrong.
    pub fn failed(&mut self, id: RenderId, error: String) {
        self.errors.insert(id, error);
    }

    /// Drops the pictures' textures, which belong to one window.
    pub fn forget_textures(&mut self) {
        self.textures.clear();
    }

    /// Drops what belongs to a row that was taken away.
    pub fn forget(&mut self, id: RenderId) {
        self.errors.remove(&id);
        self.textures.remove(&id);
    }

    /// Whether the last call of [`QueueView::ui`] had the running row on screen.
    pub fn running_seen(&self) -> bool {
        self.running_seen
    }

    /// Draws `rows` in `list`, which the wheel moves; `large` is the render shown large.
    /// Returns what was clicked.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        list: Rect,
        rows: &[RenderRow],
        large: Option<RenderId>,
        drawn: &mut Vec<String>,
    ) -> Option<Action> {
        self.running_seen = false;
        if list.height() <= 0.0 {
            return None;
        }
        self.textures
            .retain(|id, _| rows.iter().any(|r| r.id == *id));
        let waiting: Vec<RenderId> = rows
            .iter()
            .filter(|r| r.state == RenderState::Waiting)
            .map(|r| r.id)
            .collect();
        // Down the list is what the wheel calls down.
        self.offset += ui.input(|i| {
            let over = i.pointer.latest_pos().is_some_and(|p| list.contains(p));
            if over {
                -i.smooth_scroll_delta().y
            } else {
                0.0
            }
        });
        let outer = ui.clip_rect();
        ui.set_clip_rect(list.intersect(outer));
        let mut action = None;
        let mut top = list.top() - self.offset;
        let mut height = 0.0;
        for row in rows {
            let at = [list.left(), top];
            let used = self.row(ui, row, &waiting, large, at, list, &mut action);
            drawn.extend(used.1);
            self.running_seen |=
                running(&row.state) && top < list.bottom() && top + used.0 > list.top();
            if large == Some(row.id) {
                let field = Rect::from_min_size(pos2(list.left(), top).round(), PICTURE);
                let line = Stroke::new(2.0, theme::ACCENT);
                ui.painter()
                    .rect_stroke(field, 2.0, line, egui::StrokeKind::Outside);
            }
            // A row out of view is brought into view when its button gets the focus.
            if std::mem::take(&mut self.reveal) {
                let shift = to_view([top, top + used.0], [list.top(), list.bottom()]);
                if shift != 0.0 {
                    self.offset += shift;
                    ui.ctx().request_repaint();
                }
            }
            top += used.0 + BETWEEN;
            height += used.0 + BETWEEN;
        }
        ui.set_clip_rect(outer);
        // After all rows, so that it lies over them.
        if let Some((anchor, says)) = self.hint.take() {
            about::tip(ui.painter(), anchor, says);
            drawn.push(says.to_string());
        }
        let most = (height - BETWEEN - list.height()).max(0.0);
        let held = self.offset.clamp(0.0, most);
        if held != self.offset {
            self.offset = held;
            ui.ctx().request_repaint();
        }
        action
    }

    /// Draws one row from `at`, `large` being the render shown large; returns its height and its words.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        row: &RenderRow,
        waiting: &[RenderId],
        large: Option<RenderId>,
        [left, top]: [f32; 2],
        list: Rect,
        action: &mut Option<Action>,
    ) -> (f32, Vec<String>) {
        let id = row.id;
        let mut words = Vec::new();
        let field = Rect::from_min_size(pos2(left, top).round(), PICTURE);
        let x = field.right() + BESIDE;
        let room = list.right() - x;

        ui.painter().rect_filled(field, 2.0, theme::BACKGROUND);
        if let Some(texture) = self.texture(ui.ctx(), row) {
            let [w, h] = texture.resolution().map(|n| n as f32);
            let scale = (PICTURE.x / w).min(PICTURE.y / h);
            let shown = Rect::from_center_size(field.center(), vec2(w, h) * scale);
            // A mesh is not put on pixels by itself.
            let shown = pixels::rect(ui.ctx().pixels_per_point(), shown);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), shown, uv, Color32::WHITE);
        }

        // The running row has its words closer and its buttons under the bar.
        let busy = running(&row.state);
        let title = match row.state {
            RenderState::Waiting => "Waiting",
            RenderState::Loading(_) => "Loading",
            RenderState::Rendering { .. } | RenderState::Writing => "Rendering",
            RenderState::Done { .. } => "Done",
            RenderState::Failed(_) => "Failed",
        };
        let name = galley(ui.painter(), title, semibold(14.0), theme::TEXT, room, 1);
        let at = pos2(x, field.top() + if busy { 9.0 } else { BUTTON / 2.0 });
        text::galley(ui.painter(), at, Align::Min, name, theme::TEXT);
        words.push(title.to_string());

        // The buttons, from the right end of the first line.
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
                // Does what "Open" does, so Tab passes it by.
                let response = ui.interact(
                    field.intersect(list),
                    egui::Id::unique(("queue picture", id)),
                    Sense::CLICK,
                );
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    *action = Some(Action::Open(id));
                }
            }
            _ => {}
        }
        // The picture of a render under way opens the large view.
        if matches!(
            row.state,
            RenderState::Rendering { .. } | RenderState::Writing
        ) {
            let key = egui::Id::unique(("queue picture", id));
            let response = ui.interact(field.intersect(list), key, Sense::click());
            focus::stop_within(ui.ctx(), Region::Side, key, field, list.expand(6.0));
            self.reveal |= focus::arrived(ui.ctx(), key);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            // Nothing to say once it is shown.
            if large != Some(id) && about::tip_wanted(ui.ctx(), &response) {
                self.hint = Some((field, LARGE_HINT));
            }
            if response.clicked() {
                *action = Some(Action::Show(id));
            }
        }
        let mut right = list.right();
        for (face, asks, part) in faces {
            let width = match face {
                Face::Icon(_) => BUTTON,
                Face::Word(_) => 48.0,
            };
            let rect = Rect::from_min_size(pos2(right - width, field.top()), vec2(width, BUTTON));
            right = rect.left();
            let id = egui::Id::unique(("queue button", id, part));
            let response = self.control(ui, id, rect, list, face);
            let folder = matches!(asks, Action::Reveal(_));
            if folder && about::tip_wanted(ui.ctx(), &response) {
                self.hint = Some((rect, FOLDER_HINT));
            }
            if response.clicked() {
                *action = Some(asks);
            }
            if let Face::Word(word) = face {
                words.push(word.to_string());
            }
        }

        let mut y = field.top() + if busy { 19.0 } else { BUTTON + 1.0 };
        let quiet = |ui: &egui::Ui, text: &str, y: &mut f32, rows| {
            let text = galley(ui.painter(), text, regular(14.0), theme::QUIET, room, rows);
            let height = text.size().y;
            ui.painter().galley(pos2(x, *y).round(), text, theme::QUIET);
            *y += height;
        };
        let size = format!("{} x {}", row.size[0], row.size[1]);
        let samples = match row.state {
            RenderState::Done { samples, .. } => samples_text(samples, row.samples),
            _ => format!("{} samples", row.samples),
        };
        if busy {
            quiet(ui, &size, &mut y, 1);
            words.push(size.clone());
        }
        let share = match &row.state {
            RenderState::Waiting | RenderState::Done { .. } => {
                let one = format!("{size}, {samples}");
                let wide = galley(ui.painter(), &one, regular(14.0), theme::QUIET, 1e6, 1)
                    .size()
                    .x;
                // A long one takes two lines, cut at the comma.
                if wide <= room {
                    quiet(ui, &one, &mut y, 1);
                } else {
                    quiet(ui, &format!("{size},"), &mut y, 1);
                    quiet(ui, &samples, &mut y, 1);
                }
                words.push(one);
                None
            }
            RenderState::Loading(share) => Some(*share),
            RenderState::Rendering { done, .. } => {
                let text = format!("{done} of {samples}");
                // One line: the picture's height holds no more.
                quiet(ui, &text, &mut y, 1);
                words.push(text);
                Some(*done as f32 / row.samples.max(1) as f32)
            }
            RenderState::Writing => Some(1.0),
            RenderState::Failed(sentence) => {
                quiet(ui, sentence, &mut y, 3);
                words.push(sentence.clone());
                None
            }
        };
        if let Some(error) = self.errors.get(&id) {
            quiet(ui, error, &mut y, 3);
            words.push(error.clone());
        }
        if let Some(share) = share {
            // Over the whole row, under the picture and the words.
            let line = y.max(field.bottom()) + 8.0;
            let wide = list.right() - field.left();
            let track = Rect::from_min_size(pos2(field.left(), line).round(), vec2(wide, BAR));
            ui.painter().rect_filled(track, 0.0, theme::BACKGROUND);
            let done = vec2(wide * share.clamp(0.0, 1.0), BAR);
            let done = Rect::from_min_size(track.min, done);
            ui.painter().rect_filled(done, 0.0, theme::ACCENT);
            y = track.bottom();
        }
        if matches!(
            row.state,
            RenderState::Loading(_) | RenderState::Rendering { .. }
        ) {
            let top = y + 6.0;
            // From the first picture on, which comes with the first sample.
            if matches!(row.state, RenderState::Rendering { done, .. } if done > 0) {
                let rect = Rect::from_min_size(pos2(field.left(), top), vec2(90.0, BUTTON));
                ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
                let key = egui::Id::unique(("queue button", id, "finish"));
                let face = Face::Word("Finish now");
                if self.control(ui, key, rect, list, face).clicked() {
                    *action = Some(Action::Finish(id));
                }
                words.push("Finish now".to_string());
            }
            let rect = Rect::from_min_size(pos2(list.right() - BUTTON, top), vec2(BUTTON, BUTTON));
            ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
            let key = egui::Id::unique(("queue button", id, "cancel"));
            let face = Face::Icon(Icon::Cross);
            if self.control(ui, key, rect, list, face).clicked() {
                *action = Some(Action::Remove(id));
            }
            y = rect.bottom();
        }
        (y.max(field.bottom()) - field.top(), words)
    }

    /// A button of a row, which Tab reaches.
    fn control(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        rect: Rect,
        list: Rect,
        face: Face,
    ) -> egui::Response {
        let response = button(ui, id, rect, list, face);
        focus::stop_within(ui.ctx(), Region::Side, id, rect, list.expand(6.0));
        self.reveal |= focus::arrived(ui.ctx(), id);
        response
    }

    /// The texture of a row's picture, made when the picture is new.
    fn texture(&mut self, ctx: &egui::Context, row: &RenderRow) -> Option<TextureHandle> {
        let picture = row.picture.as_ref()?;
        let held = self.textures.get(&row.id);
        if let Some((of, texture)) = held
            && Arc::ptr_eq(of, picture)
        {
            return Some(texture.clone());
        }
        let size = [picture.width as usize, picture.height as usize];
        let image = ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
        let texture = ctx.load_texture("render", image, TextureOptions::LINEAR);
        let held = (Arc::clone(picture), texture.clone());
        self.textures.insert(row.id, held);
        Some(texture)
    }
}

/// How far a list has to move up for a row from `top` to `bottom` to be in view from `from` to
/// `to`; a row taller than the view shows its top.
fn to_view([top, bottom]: [f32; 2], [from, to]: [f32; 2]) -> f32 {
    if top < from {
        top - from
    } else if bottom > to {
        (bottom - to).min(top - from)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use project::RenderState;

    use super::{running, samples_text, to_view};

    #[test]
    fn fewer_samples_than_asked_are_said_so() {
        assert_eq!(samples_text(612, 1024), "612 of 1024 samples");
        assert_eq!(samples_text(1024, 1024), "1024 samples");
    }

    #[test]
    fn a_render_under_way_is_running() {
        assert!(running(&RenderState::Writing));
        assert!(running(&RenderState::Loading(0.5)));
        assert!(!running(&RenderState::Waiting));
        assert!(!running(&RenderState::Failed(String::new())));
    }

    #[test]
    fn a_row_comes_into_view() {
        let view = [100.0, 300.0];
        assert_eq!(to_view([120.0, 190.0], view), 0.0);
        assert_eq!(to_view([60.0, 130.0], view), -40.0);
        assert_eq!(to_view([280.0, 350.0], view), 50.0);
        assert_eq!(to_view([150.0, 450.0], view), 50.0);
    }
}
