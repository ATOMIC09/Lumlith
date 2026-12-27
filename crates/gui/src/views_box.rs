//! "Views" in the status bar of 3D and the box it opens: a row for each saved view with its
//! small picture, and the buttons that save one and render them all.

use std::sync::Arc;

use eframe::egui::text::CCursorRange;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Align, Color32, CursorIcon, Event, Frame, Id, Key, Margin, Modifiers, Order,
    PointerButton, Rect, Sense, TextEdit, TextureHandle, TextureOptions, pos2, vec2,
};
use project::{Picture, SceneFile, SceneView};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::opened::one_line;
use crate::status::stroke;
use crate::{number_field, pixels, text, theme, views};

/// The box's width, the room around its rows, a row's height and that of an arrow and of the
/// buttons' part.
const WIDE: f32 = 300.0;
const PAD: f32 = 8.0;
const ROW: f32 = 84.0;
const ARROW: f32 = 24.0;
const FOOT: f32 = 48.0;
/// A small picture's size in points.
const SMALL: egui::Vec2 = vec2(128.0, 72.0);

/// What the box asks for.
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// Saves the camera as a view.
    Save,
    /// Brings the camera to the view.
    Go(usize),
    /// Removes the view.
    Remove(usize),
    /// Gives the view another name.
    Rename(usize, String),
    /// Adds a render of every view to the queue.
    RenderAll,
}

/// A small picture, once drawn; `None` for one that could not be.
type Small = Option<(Arc<Picture>, TextureHandle)>;

/// The box, open or not.
pub struct ViewsBox {
    open: bool,
    /// The first row shown.
    first: usize,
    /// The row whose name is edited, the text, and whether this is its first frame.
    name: Option<(usize, String, bool)>,
    /// To be closed by the next frame; `true` gives the focus back to the button.
    closing: Option<bool>,
    /// Buttons whose press the box took, so their release is its own too.
    swallowed: Vec<PointerButton>,
    /// Where the box and its button were last drawn.
    rect: Rect,
    button: Rect,
    /// The small pictures, each with what it shows.
    pictures: Vec<(SceneFile, Small)>,
    /// What the picture asked for shows.
    pending: Option<SceneFile>,
}

impl Default for ViewsBox {
    fn default() -> ViewsBox {
        ViewsBox {
            open: false,
            first: 0,
            name: None,
            closing: None,
            swallowed: Vec::new(),
            rect: Rect::NOTHING,
            button: Rect::NOTHING,
            pictures: Vec::new(),
            pending: None,
        }
    }
}

fn button_id() -> Id {
    Id::unique("views button")
}

fn row_id(n: usize) -> Id {
    Id::unique(("view row", n))
}

/// How many of `count` rows a box in `height` points shows.
fn rows_shown(height: f32, count: usize) -> usize {
    let room = height - 2.0 * PAD - FOOT;
    let all = (room / ROW).floor().max(0.0) as usize;
    if count <= all {
        return count;
    }
    (((room - 2.0 * ARROW) / ROW).floor() as usize).clamp(1, count)
}

impl ViewsBox {
    /// Whether a name is being edited.
    pub fn editing(&self) -> bool {
        self.name.is_some()
    }

    /// Where the box covers the picture, while it is open.
    pub fn covers(&self) -> Option<Rect> {
        self.open.then_some(self.rect)
    }

    /// Closes the box and gives the name being typed, to be kept.
    pub fn close(&mut self) -> Option<(usize, String)> {
        self.open = false;
        self.closing = None;
        self.name.take().map(|(n, name, _)| (n, name))
    }

    /// Forgets the pictures, those of another box.
    pub fn forget(&mut self) {
        self.pictures.clear();
        self.pending = None;
        self.first = 0;
    }

    /// No answer comes to what was asked for.
    pub fn give_up(&mut self) {
        self.pending = None;
    }

    /// Takes out of a frame's input what closes the box: Escape, unless a name is edited, and
    /// a press beside the box.
    pub fn filter(&mut self, raw: &mut egui::RawInput, by_keys: bool) {
        raw.events.retain(|event| match *event {
            Event::Key {
                key: Key::Escape,
                pressed: true,
                ..
            } if self.open && self.name.is_none() => {
                self.closing = Some(by_keys);
                false
            }
            Event::PointerButton {
                pos,
                button,
                pressed: true,
                ..
            } => {
                self.swallowed.retain(|b| *b != button);
                // The button closes the box itself.
                if !self.open || self.rect.contains(pos) || self.button.contains(pos) {
                    return true;
                }
                self.closing = Some(false);
                self.swallowed.push(button);
                false
            }
            Event::PointerButton { button, .. } => {
                let mine = self.swallowed.contains(&button);
                self.swallowed.retain(|b| *b != button);
                !mine
            }
            _ => true,
        });
    }

    /// Draws the button in `rect` of the status bar, with the number of views.
    pub fn button(&mut self, ui: &mut egui::Ui, rect: Rect, words: &str, drawn: &mut Vec<String>) {
        self.button = rect;
        let response = ui.interact(rect, button_id(), Sense::click());
        focus::stop(ui.ctx(), Region::Status, response.id, rect);
        let painter = ui.painter();
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            painter.rect_filled(rect, 3.0, theme::BUTTON);
        }
        let colour = if self.open {
            theme::ACCENT
        } else {
            theme::TEXT
        };
        text::line(
            painter,
            rect.center(),
            Align::Center,
            words,
            regular(14.0),
            colour,
        );
        drawn.push(words.to_string());
        if response.clicked() {
            if self.open {
                self.closing = Some(false);
            } else {
                self.open = true;
            }
            ui.ctx().request_repaint();
        }
    }

    /// The next picture to be drawn: what it shows and its size in pixels. One at a time, and
    /// only while the box is open.
    pub fn wanted(&mut self, scene: &SceneFile, ppp: f32) -> Option<(SceneFile, [u32; 2])> {
        if !self.open {
            return None;
        }
        let shown: Vec<SceneFile> = (0..scene.views.len())
            .filter_map(|n| views::small_scene(scene, n))
            .collect();
        self.pictures.retain(|(of, _)| shown.contains(of));
        if self.pending.is_some() {
            return None;
        }
        let next = shown
            .into_iter()
            .find(|of| !self.pictures.iter().any(|p| &p.0 == of))?;
        self.pending = Some(next.clone());
        let size = [SMALL.x, SMALL.y].map(|side| (side * ppp).round() as u32);
        Some((next, size))
    }

    /// Whether a picture asked for has not come yet.
    pub fn waiting(&self) -> bool {
        self.open && self.pending.is_some()
    }

    /// Takes a picture that was asked for.
    pub fn take(&mut self, ctx: &egui::Context, of: SceneFile, picture: Option<Arc<Picture>>) {
        if self.pending.as_ref() == Some(&of) {
            self.pending = None;
        }
        let small = picture.map(|picture| {
            let size = [picture.width as usize, picture.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            let texture = ctx.load_texture("view", image, TextureOptions::LINEAR);
            (picture, texture)
        });
        self.pictures.retain(|(had, _)| had != &of);
        self.pictures.push((of, small));
    }

    /// The small picture of view `n` of `scene`, if it is drawn.
    pub fn picture(&self, scene: &SceneFile, n: usize) -> Option<&(Arc<Picture>, TextureHandle)> {
        let of = views::small_scene(scene, n)?;
        self.pictures.iter().find(|p| p.0 == of)?.1.as_ref()
    }

    /// Draws the box over the status bar `bar`, in the picture's `area`. `marked` is the view
    /// the camera stands in.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        (area, bar): (Rect, Rect),
        scene: &SceneFile,
        marked: Option<usize>,
        drawn: &mut Vec<String>,
    ) -> Option<Asked> {
        if let Some(refocus) = self.closing {
            let kept = self.close();
            if refocus {
                ctx.memory_mut(|m| m.request_focus(button_id()));
            }
            ctx.request_repaint();
            return kept.map(|(n, name)| Asked::Rename(n, name));
        }
        if !self.open {
            return None;
        }
        let list = &scene.views;
        let count = list.len();
        let shown = rows_shown(area.height() - 16.0, count);
        let arrows = shown < count;
        self.first = self.first.min(count - shown);
        let mut asked = self.keys(ctx, count, shown, marked);

        let rows = shown as f32 * ROW + if arrows { 2.0 * ARROW } else { 0.0 };
        let height = if count == 0 {
            FOOT + PAD
        } else {
            PAD + rows + FOOT
        };
        let right = (self.button.right() + 72.0).min(bar.right() - 8.0);
        let left = (right - WIDE).max(area.left() + 8.0);
        let min = pos2(left, bar.top() - 4.0 - height).round();
        self.rect = Rect::from_min_size(min, vec2(WIDE, height));
        let rect = self.rect;
        egui::Area::new(Id::unique("views box"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                // Keeps the pointer from the picture under the box.
                ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                let ppp = ctx.pixels_per_point();
                let line = egui::Stroke::new(pixels::width(ppp, 1.0), theme::LINE);
                let painter = ui.painter();
                painter.rect(rect, 3.0, theme::BAR, line, egui::StrokeKind::Inside);
                let mut top = rect.top() + PAD;
                let width = rect.width() - 2.0 * PAD;
                let strip = |top: f32, high: f32| {
                    Rect::from_min_size(pos2(rect.left() + PAD, top), vec2(width, high))
                };
                if arrows {
                    if arrow(ui, strip(top, ARROW), "views up", self.first > 0, true) {
                        self.first -= 1;
                    }
                    top += ARROW;
                }
                for n in self.first..self.first + shown {
                    let row = strip(top, ROW);
                    if let Some(row_asks) = self.row(ui, row, scene, n, marked, drawn) {
                        asked = Some(row_asks);
                    }
                    top += ROW;
                }
                if arrows {
                    let more = self.first + shown < count;
                    if arrow(ui, strip(top, ARROW), "views down", more, false) {
                        self.first += 1;
                    }
                    top += ARROW;
                }
                if count > 0 {
                    let y = pixels::edge(ppp, top + 4.0);
                    let under =
                        Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), line.width));
                    ui.painter().rect_filled(under, 0.0, theme::LINE);
                }
                let foot = strip(rect.bottom() - 40.0, 32.0);
                let half = vec2((width - PAD) / 2.0, foot.height());
                let save = if count >= 2 {
                    Rect::from_min_size(foot.min, half)
                } else {
                    foot
                };
                let enabled = count < views::MOST;
                if foot_button(ui, save, "Save this view", enabled, drawn) {
                    asked = Some(Asked::Save);
                    // The new row is the last.
                    self.first = usize::MAX;
                }
                if count >= 2 {
                    let all = Rect::from_min_size(pos2(save.right() + PAD, foot.top()), half);
                    let words = format!("Render all {count}");
                    if foot_button(ui, all, &words, true, drawn) {
                        asked = Some(Asked::RenderAll);
                    }
                }
            });
        asked
    }

    /// The keys of the list: the arrows go from row to row, Delete removes the row that has the
    /// focus, else the marked one.
    fn keys(
        &mut self,
        ctx: &egui::Context,
        count: usize,
        shown: usize,
        marked: Option<usize>,
    ) -> Option<Asked> {
        if self.name.is_some() || count == 0 {
            return None;
        }
        let focused = ctx.memory(|m| m.focused())?;
        let at = (0..count).find(|&n| row_id(n) == focused);
        if let Some(at) = at {
            let way = ctx.input_mut(|i| {
                i32::from(i.consume_key(Modifiers::NONE, Key::ArrowDown))
                    - i32::from(i.consume_key(Modifiers::NONE, Key::ArrowUp))
            });
            if way != 0 {
                let to = at.saturating_add_signed(way as isize).min(count - 1);
                self.first = self.first.clamp((to + 1).saturating_sub(shown), to);
                ctx.memory_mut(|m| m.request_focus(row_id(to)));
                ctx.request_repaint();
            }
        }
        let gone = at.or(marked)?;
        ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete))
            .then_some(Asked::Remove(gone))
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        row: Rect,
        scene: &SceneFile,
        n: usize,
        marked: Option<usize>,
        drawn: &mut Vec<String>,
    ) -> Option<Asked> {
        let view: &SceneView = &scene.views[n];
        let mut asked = None;
        let whole = ui.interact(row, row_id(n), Sense::click());
        focus::stop(ui.ctx(), Region::Popup, whole.id, row.shrink(2.0));
        if whole.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let marked = marked == Some(n);
        let painter = ui.painter();
        if marked {
            painter.rect_filled(row, 3.0, theme::CHOSEN);
        } else if whole.hovered() {
            painter.rect_filled(row, 3.0, theme::BUTTON);
        }
        let small = Rect::from_min_size(pos2(row.left() + 4.0, row.top() + 6.0), SMALL);
        painter.rect_filled(small, 0.0, theme::BACKGROUND);
        if let Some((_, texture)) = self.picture(scene, n) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), small, uv, Color32::WHITE);
        }
        let middle = row.center().y;
        let cross = Rect::from_center_size(pos2(row.right() - 16.0, middle), vec2(24.0, 24.0));
        let left = small.right() + 12.0;
        let room = cross.left() - 8.0 - left;
        let field = Rect::from_min_size(pos2(left, middle - 14.0), vec2(room, 28.0));
        if self.name.as_ref().is_some_and(|name| name.0 == n) {
            asked = self.edit(ui, field, drawn);
        } else {
            let galley = one_line(ui.painter(), &view.name, 14.0, room);
            let at = Rect::from_min_size(
                pos2(left, middle - 14.0),
                vec2(galley.size().x.max(24.0), 28.0),
            );
            text::galley(
                ui.painter(),
                pos2(left, middle),
                Align::Min,
                galley,
                theme::TEXT,
            );
            drawn.push(view.name.clone());
            // On the marked row the name is a control of its own.
            let named = marked.then(|| {
                let id = Id::unique("view name");
                let name = ui.interact(at, id, Sense::click());
                focus::stop(ui.ctx(), Region::Popup, name.id, at);
                if name.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::Text);
                }
                name.clicked()
            });
            if named == Some(true) {
                self.name = Some((n, view.name.clone(), true));
                ui.ctx().request_repaint();
            } else if whole.clicked() {
                asked = Some(Asked::Go(n));
            }
        }
        let remove = ui.interact(cross, Id::unique(("view remove", n)), Sense::click());
        focus::stop(ui.ctx(), Region::Popup, remove.id, cross);
        let painter = ui.painter();
        if remove.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            painter.rect_filled(cross, 3.0, theme::LINE);
        }
        let c = cross.center();
        for side in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
            stroke(painter, c - side, c + side, theme::QUIET);
        }
        if remove.clicked() {
            asked = Some(Asked::Remove(n));
        }
        asked
    }

    /// The field of the name being typed. Enter and a click elsewhere take it, Escape does not.
    fn edit(&mut self, ui: &mut egui::Ui, field: Rect, drawn: &mut Vec<String>) -> Option<Asked> {
        let ctx = ui.ctx().clone();
        let (n, typed, fresh) = self.name.as_mut()?;
        let id = Id::unique("view name field");
        if *fresh {
            let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
            let all = CCursorRange::select_all_str(typed);
            state.cursor.set_char_range(Some(all));
            state.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
        }
        number_field::frame(ui.painter(), field);
        let down = text::shift(ui.painter(), semibold(14.0));
        let response = ui.put(
            field.shrink2(vec2(6.0, 4.0)).translate(vec2(0.0, down)),
            TextEdit::singleline(typed)
                .id(id)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(semibold(14.0))
                .text_color(theme::TEXT)
                .char_limit(views::MOST_LETTERS),
        );
        drawn.push(typed.clone());
        if std::mem::take(fresh) || (response.has_focus() && !response.lost_focus()) {
            return None;
        }
        let (n, typed) = (*n, typed.clone());
        self.name = None;
        ctx.request_repaint();
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        (!escape).then_some(Asked::Rename(n, typed))
    }
}

/// An arrow that leads to the rows above or below; true when clicked.
fn arrow(ui: &mut egui::Ui, rect: Rect, id: &str, enabled: bool, up: bool) -> bool {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    if enabled || response.has_focus() {
        focus::stop(ui.ctx(), Region::Popup, response.id, rect);
    }
    let painter = ui.painter();
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(rect, 3.0, theme::BUTTON);
    }
    let colour = if enabled { theme::QUIET } else { theme::LINE };
    let tip = if up { -3.0 } else { 3.0 };
    for side in [-6.0, 6.0] {
        let from = rect.center() + vec2(side, -tip);
        stroke(painter, from, rect.center() + vec2(0.0, tip), colour);
    }
    enabled && response.clicked()
}

/// A button under the rows; true when clicked.
fn foot_button(
    ui: &mut egui::Ui,
    rect: Rect,
    words: &str,
    enabled: bool,
    drawn: &mut Vec<String>,
) -> bool {
    let response = ui.interact(rect, Id::unique(words.starts_with("Save")), Sense::click());
    focus::stop(ui.ctx(), Region::Popup, response.id, rect);
    let painter = ui.painter();
    let fill = if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        theme::CHOSEN
    } else {
        theme::BUTTON
    };
    painter.rect_filled(rect, 3.0, fill);
    let colour = if enabled { theme::TEXT } else { theme::QUIET };
    text::line(
        painter,
        rect.center(),
        Align::Center,
        words,
        regular(14.0),
        colour,
    );
    drawn.push(words.to_string());
    enabled && response.clicked()
}

#[cfg(test)]
mod tests;
