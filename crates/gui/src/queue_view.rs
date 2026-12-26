//! The rows of the render queue in the preview's column.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, ColorImage, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Stroke,
    TextFormat, TextureHandle, TextureOptions, pos2, vec2,
};
use project::{Picture, RenderId, RenderRow, RenderState};

use crate::about;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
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
}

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
enum Face {
    Icon(Icon),
    Word(&'static str),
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
    /// The folder button whose hint is to show.
    hint: Option<Rect>,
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

    /// Draws `rows` in `list`, which the wheel moves; returns what was clicked.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        list: Rect,
        rows: &[RenderRow],
        drawn: &mut Vec<String>,
    ) -> Option<Action> {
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
            let used = self.row(ui, row, &waiting, [list.left(), top], list, &mut action);
            drawn.extend(used.1);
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
        if let Some(anchor) = self.hint.take() {
            about::tip(ui.painter(), anchor, FOLDER_HINT);
            drawn.push(FOLDER_HINT.to_string());
        }
        let most = (height - BETWEEN - list.height()).max(0.0);
        let held = self.offset.clamp(0.0, most);
        if held != self.offset {
            self.offset = held;
            ui.ctx().request_repaint();
        }
        action
    }

    /// Draws one row from `at`; returns its height and its words.
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        row: &RenderRow,
        waiting: &[RenderId],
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

        let title = match row.state {
            RenderState::Waiting => "Waiting",
            RenderState::Loading(_) => "Loading",
            RenderState::Rendering { .. } | RenderState::Writing => "Rendering",
            RenderState::Done { .. } => "Done",
            RenderState::Failed(_) => "Failed",
        };
        let name = galley(ui.painter(), title, semibold(14.0), theme::TEXT, room, 1);
        let at = pos2(x, field.top() + BUTTON / 2.0);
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
            RenderState::Writing => {}
            _ => faces.push((Face::Icon(Icon::Cross), Action::Remove(id), "cancel")),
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
            let response = button(ui, id, rect, list, face);
            focus::stop_within(ui.ctx(), Region::Side, id, rect, list.expand(6.0));
            self.reveal |= focus::arrived(ui.ctx(), id);
            let folder = matches!(asks, Action::Reveal(_));
            if folder && about::tip_wanted(ui.ctx(), &response) {
                self.hint = Some(rect);
            }
            if response.clicked() {
                *action = Some(asks);
            }
            if let Face::Word(word) = face {
                words.push(word.to_string());
            }
        }

        let mut y = field.top() + BUTTON + 1.0;
        let quiet = |ui: &egui::Ui, text: &str, y: &mut f32, rows| {
            let text = galley(ui.painter(), text, regular(14.0), theme::QUIET, room, rows);
            let height = text.size().y;
            ui.painter().galley(pos2(x, *y).round(), text, theme::QUIET);
            *y += height;
        };
        let size = format!("{} x {}", row.size[0], row.size[1]);
        let samples = format!("{} samples", row.samples);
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
                quiet(ui, &text, &mut y, 2);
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
            // Where the rendering's line is, or would be.
            let line = y.max(field.top() + BUTTON + 20.0) + 4.0;
            let track = Rect::from_min_size(pos2(x, line).round(), vec2(room, BAR));
            ui.painter().rect_filled(track, 0.0, theme::BACKGROUND);
            let done = vec2(room * share.clamp(0.0, 1.0), BAR);
            let done = Rect::from_min_size(track.min, done);
            ui.painter().rect_filled(done, 0.0, theme::ACCENT);
            y = track.bottom();
        }
        (y.max(field.bottom()) - field.top(), words)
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

/// A small button at `rect`, cut at `list`.
fn button(ui: &mut egui::Ui, id: egui::Id, rect: Rect, list: Rect, face: Face) -> egui::Response {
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

#[cfg(test)]
mod tests {
    use super::to_view;

    #[test]
    fn a_row_comes_into_view() {
        let view = [100.0, 300.0];
        assert_eq!(to_view([120.0, 190.0], view), 0.0);
        assert_eq!(to_view([60.0, 130.0], view), -40.0);
        assert_eq!(to_view([280.0, 350.0], view), 50.0);
        assert_eq!(to_view([150.0, 450.0], view), 50.0);
    }
}
