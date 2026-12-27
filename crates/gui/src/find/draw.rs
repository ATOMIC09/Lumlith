//! The field, the list under it and what it says of a chosen hit.

use std::sync::Arc;

use super::aim;
use super::card::{Card, wrapped};
use super::rows::{self, BETWEEN, EDGE, HEADING, MORE, Pick, ROW, Section};
use super::{Ask, Env, Finder, Press, field_id};
use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::pins::icon;
use crate::text;
use crate::theme;
use crate::world_info::commas;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Color32, CursorIcon, Frame, Galley, LayerId, Margin, Order, Painter, Rect, Sense,
    Stroke, StrokeKind, TextEdit, TextFormat, Vec2, pos2, vec2,
};
use project::HIT_LIMIT;

/// The room to the picture's edges, the field's size and the room under it.
const INSET: f32 = 16.0;
const WIDTH: f32 = 300.0;
const NARROWEST: f32 = 200.0;
const HIGH: f32 = 36.0;
const APART: f32 = 4.0;
/// Room left and right in the panel under the field.
pub(super) const SIDE: f32 = 16.0;
/// Where a row's words begin.
const INDENT: f32 = 24.0;
/// The least room between a row's words and what stands at its right.
const GAP: f32 = 12.0;
/// The height of the card's buttons.
pub(super) const BUTTON: f32 = 32.0;

/// What hangs under the field.
pub(super) enum Under {
    Nothing,
    /// One quiet row: how far the reading is, or that nothing was found.
    Words(String),
    List(Vec<Section>),
    Card(Card),
}

/// The text field's place in the picture.
fn field_in(area: Rect) -> Rect {
    let width = (area.width() - 2.0 * INSET).clamp(NARROWEST, WIDTH);
    let min = (area.min + vec2(INSET, INSET)).round();
    Rect::from_min_size(min, vec2(width, HIGH))
}

/// One line of `words` at most `width` wide, cut with "…".
fn cut(painter: &Painter, words: &str, width: f32, colour: Color32) -> Arc<Galley> {
    let shown = text::shown(words);
    let mut job = LayoutJob::single_section(
        shown.into_owned(),
        TextFormat::simple(regular(14.0), colour),
    );
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

/// The panel's background, as a menu's.
fn panel(painter: &Painter, rect: Rect) {
    painter.rect(
        rect,
        3.0,
        theme::SIDE,
        Stroke::new(1.0, theme::BORDER),
        StrokeKind::Inside,
    );
}

impl Finder {
    /// Draws the field over the picture and does what was typed and clicked; true while
    /// something is still being read.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        env: &Env<'_>,
        asks: &mut Vec<Ask>,
        drawn: &mut Vec<String>,
    ) -> bool {
        let mut busy = self.poll(ctx);
        if self.wanted {
            self.wanted = false;
            ctx.memory_mut(|m| m.request_focus(field_id()));
            self.focused = true;
        }
        self.arrive(env.dim, asks);
        for press in std::mem::take(&mut self.presses) {
            self.press(ctx, env, press, asks);
        }
        busy |= self.follow(ctx, env);
        let field = field_in(env.area);
        let (min, width) = (field.min, field.width());
        let room = env.area.bottom() - INSET - field.bottom() - APART;
        egui::Area::new(egui::Id::unique("find"))
            .order(Order::Middle)
            .fixed_pos(min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(env.area);
                let under = self.under(ctx, env, room);
                let high = self.under_height(ui.painter(), &under, width);
                let mut all = field;
                all.max.y += high.map_or(0.0, |h| APART + h);
                self.rect = Some(all);
                // First, so that what is in it lies on top: no click or drag reaches the map.
                ui.allocate_rect(all, Sense::click_and_drag());
                self.field(ui, field, drawn);
                if let Some(high) = high {
                    let top = pos2(field.left(), field.bottom() + APART);
                    let rect = Rect::from_min_size(top, vec2(width, high));
                    panel(ui.painter(), rect);
                    self.draw_under(ui, env, rect, under, asks, drawn);
                }
            });
        self.close_when_left(ctx);
        // It is said once: until the list that says it closes.
        if self.telling && !(self.open && self.text.is_empty() && self.chosen.is_none()) {
            self.told = true;
        }
        busy
    }

    /// Where the block of a chosen hit is to lie, from the middle of the picture: clear of the
    /// field and its card as they are now, which may not be what was drawn last.
    pub fn aside(&mut self, ctx: &egui::Context, env: &Env<'_>) -> Vec2 {
        let mut all = field_in(env.area);
        if self.chosen.is_some() {
            let under = self.card(env);
            let painter = ctx.layer_painter(LayerId::background());
            if let Some(high) = self.under_height(&painter, &under, all.width()) {
                all.max.y += APART + high;
            }
        }
        aim::aside(env.area, all)
    }

    /// The list closes when the focus goes elsewhere or the picture is pressed.
    fn close_when_left(&mut self, ctx: &egui::Context) {
        let held = ctx.memory(|m| m.focused());
        if held == Some(field_id()) {
            return;
        }
        let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()));
        if held.is_some() || pressed.flatten().is_some_and(|p| !self.covers(p)) {
            self.open = false;
        }
    }

    fn field(&mut self, ui: &mut egui::Ui, rect: Rect, drawn: &mut Vec<String>) {
        let id = field_id();
        let focused = ui.memory(|m| m.has_focus(id));
        let border = if focused {
            theme::ACCENT
        } else {
            theme::BORDER
        };
        ui.painter().rect(
            rect,
            3.0,
            theme::BACKGROUND,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        // The magnifier: 16 x 16 with a line of 1.6.
        let corner = pos2(rect.left() + 11.0, rect.center().y - 8.0);
        let line = Stroke::new(1.6, theme::QUIET);
        ui.painter()
            .circle_stroke(corner + vec2(6.5, 6.5), 4.5, line);
        ui.painter()
            .line_segment([corner + vec2(9.8, 9.8), corner + vec2(14.0, 14.0)], line);

        let cross = (!self.text.is_empty()).then(|| {
            let at = pos2(rect.right() - 18.0, rect.center().y);
            Rect::from_center_size(at, vec2(28.0, 28.0))
        });
        let right = cross.map_or(rect.right() - 8.0, |c| c.left() - 2.0);
        let hint = if focused {
            "Block, biome, sign, place or X Z"
        } else {
            "Find"
        };
        let inside = Rect::from_min_max(
            pos2(rect.left() + 36.0, rect.top() + 2.0),
            pos2(right, rect.bottom() - 2.0),
        );
        let down = text::shift(ui.painter(), regular(14.0));
        let response = ui.put(
            inside.translate(vec2(0.0, down)),
            TextEdit::singleline(&mut self.text)
                .id(id)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(regular(14.0))
                .text_color(theme::TEXT)
                .hint_text(egui::RichText::new(hint).color(theme::QUIET))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(inside.width()),
        );
        focus::stop(ui.ctx(), Region::Find, id, rect);
        if response.changed() {
            self.chosen = None;
            self.row = 0;
            self.open = true;
        }
        if response.has_focus() {
            self.open = true;
        }
        self.focused = response.has_focus();
        drawn.push(if self.text.is_empty() {
            hint.to_string()
        } else {
            self.text.clone()
        });
        if let Some(cross) = cross {
            let x = ui.interact(cross, egui::Id::unique("find clear"), Sense::click());
            focus::stop(ui.ctx(), Region::Find, x.id, cross);
            let colour = if x.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                theme::TEXT
            } else {
                theme::QUIET
            };
            let c = cross.center();
            for way in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                ui.painter()
                    .line_segment([c - way, c + way], Stroke::new(1.6, colour));
            }
            if x.clicked() {
                self.clear();
                ui.memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
        }
    }

    /// What hangs under the field in this frame; `room` is the height it has.
    fn under(&mut self, ctx: &egui::Context, env: &Env<'_>, room: f32) -> Under {
        if self.chosen.is_some() {
            return self.card(env);
        }
        if !self.open {
            return Under::Nothing;
        }
        if let Some(place) = rows::typed(&self.text) {
            return Under::List(vec![place]);
        }
        self.read(ctx, env);
        // The places do not wait for the world to be read.
        if self.text.trim().is_empty() {
            return self.places_alone(env, room);
        }
        let Some(job) = self.holdings.get(&env.dim) else {
            return Under::Nothing;
        };
        let holdings = match job.get() {
            Some(Ok(holdings)) => holdings,
            Some(Err(e)) => return Under::Words(e.clone()),
            None if job.slow() => return Under::Words(job.words()),
            None => return Under::Nothing,
        };
        let far = |id: &str| self.biome_distance(env.dim, id, env.near);
        let list = rows::fitted(room, HIT_LIMIT, |most| {
            let places = rows::places(env.places, &self.text, env.near, most);
            let held = rows::sections(holdings, &self.text, env.near, far, most);
            places.into_iter().chain(held).collect()
        });
        if list.is_empty() {
            return Under::Words("Nothing found".to_string());
        }
        let biomes: Vec<_> = list
            .iter()
            .flat_map(|s| &s.rows)
            .filter_map(|r| match &r.pick {
                Pick::Biome(b) => Some(b.clone()),
                _ => None,
            })
            .collect();
        self.measure(ctx, env, &biomes);
        Under::List(list)
    }

    /// The list of an empty field.
    fn places_alone(&mut self, env: &Env<'_>, room: f32) -> Under {
        let tell = !env.readable && !self.told;
        self.telling |= tell;
        let list = rows::fitted(room, rows::MOST_PLACES, |most| {
            let places = rows::places(env.places, "", env.near, most);
            let mut list: Vec<Section> = places.into_iter().collect();
            if tell {
                let heading = "The places could not be read.";
                match list.first_mut() {
                    Some(first) => first.heading = heading,
                    None => list.push(Section {
                        heading,
                        rows: Vec::new(),
                        more: 0,
                    }),
                }
            }
            list
        });
        if list.is_empty() {
            Under::Nothing
        } else {
            Under::List(list)
        }
    }

    fn under_height(&self, painter: &Painter, under: &Under, width: f32) -> Option<f32> {
        match under {
            Under::Nothing => None,
            Under::Words(_) => Some(2.0 * EDGE + ROW),
            Under::List(list) => Some(rows::height(list)),
            Under::Card(card) => {
                let words = card
                    .words
                    .as_ref()
                    .map_or(0.0, |w| wrapped(painter, w, width - 2.0 * SIDE).size().y);
                Some(card.height(words))
            }
        }
    }

    /// The row Enter and the arrows act on, or the groups and blocks of a chosen block.
    fn press(&mut self, ctx: &egui::Context, env: &Env<'_>, press: Press, asks: &mut Vec<Ask>) {
        if self.chosen.is_some() {
            match press {
                Press::Up | Press::Down => self.walk_groups(press == Press::Down, asks),
                Press::BlockUp | Press::BlockDown => {
                    self.walk_blocks(press == Press::BlockDown, asks);
                }
                Press::Enter => {}
            }
            return;
        }
        // As many rows as were drawn.
        let room = env.area.bottom() - env.area.top() - 2.0 * INSET - HIGH - APART;
        let Under::List(list) = self.under(ctx, env, room) else {
            return;
        };
        let mut all: Vec<_> = list.into_iter().flat_map(|s| s.rows).collect();
        match press {
            Press::Enter if !all.is_empty() => {
                let row = all.swap_remove(self.row.min(all.len() - 1));
                self.choose(ctx, env, row.pick, asks);
            }
            Press::Enter => {}
            _ => {
                let down = matches!(press, Press::Down | Press::BlockDown);
                self.row = rows::step(self.row, all.len(), down);
            }
        }
    }

    fn draw_under(
        &mut self,
        ui: &mut egui::Ui,
        env: &Env<'_>,
        rect: Rect,
        under: Under,
        asks: &mut Vec<Ask>,
        drawn: &mut Vec<String>,
    ) {
        match under {
            Under::Nothing => {}
            Under::Words(words) => {
                let at = pos2(rect.left() + SIDE, rect.center().y);
                let galley = cut(
                    ui.painter(),
                    &words,
                    rect.width() - 2.0 * SIDE,
                    theme::QUIET,
                );
                text::galley(ui.painter(), at, Align::Min, galley, theme::QUIET);
                drawn.push(words);
            }
            Under::List(list) => self.draw_list(ui, env, rect, list, asks, drawn),
            Under::Card(card) => self.draw_card(ui, rect, card, asks, drawn),
        }
    }

    fn draw_list(
        &mut self,
        ui: &mut egui::Ui,
        env: &Env<'_>,
        rect: Rect,
        list: Vec<Section>,
        asks: &mut Vec<Ask>,
        drawn: &mut Vec<String>,
    ) {
        let count: usize = list.iter().map(|s| s.rows.len()).sum();
        self.row = self.row.min(count.saturating_sub(1));
        let (left, right) = (rect.left() + SIDE, rect.right() - SIDE);
        let words = rect.left() + SIDE + INDENT;
        let quiet = |ui: &egui::Ui, x: f32, y: f32, high: f32, words: String| {
            let at = pos2(x, y + high / 2.0);
            text::line(
                ui.painter(),
                at,
                Align::Min,
                words,
                regular(13.0),
                theme::QUIET,
            );
        };
        let mut top = rect.top() + EDGE;
        let mut n = 0;
        let mut picked = None;
        for (i, section) in list.into_iter().enumerate() {
            if i > 0 {
                let y = (top + BETWEEN / 2.0).round();
                ui.painter()
                    .hline(rect.x_range(), y, Stroke::new(1.0, theme::BORDER));
                top += BETWEEN;
            }
            if !section.heading.is_empty() {
                quiet(ui, left, top, HEADING, section.heading.to_string());
                drawn.push(section.heading.to_string());
                top += HEADING;
            }
            for row in section.rows {
                let shape = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
                top += ROW;
                let response =
                    ui.interact(shape, egui::Id::unique(("find row", n)), Sense::click());
                // The pointer takes the choice only when it moves.
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    if ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        self.row = n;
                    }
                }
                if self.row == n {
                    let inner = shape.shrink2(vec2(6.0, 0.0));
                    ui.painter().rect_filled(inner, 3.0, theme::BUTTON);
                }
                let mut end = right;
                if let Some(value) = &row.right {
                    let at = pos2(right, shape.center().y);
                    let drawn_at = text::line(
                        ui.painter(),
                        at,
                        Align::Max,
                        value,
                        regular(14.0),
                        theme::QUIET,
                    );
                    end = drawn_at.left() - GAP;
                }
                let pinned = matches!(row.pick, Pick::Pin(_));
                if pinned {
                    let at = pos2(left + 6.0, shape.center().y);
                    icon(ui.painter(), at, theme::TEXT);
                }
                let begin = if section.heading.is_empty() && !pinned {
                    left
                } else {
                    words
                };
                let galley = cut(ui.painter(), &row.label, end - begin, theme::TEXT);
                let at = pos2(begin, shape.center().y);
                text::galley(ui.painter(), at, Align::Min, galley, theme::TEXT);
                drawn.push(match &row.right {
                    Some(value) => format!("{} {value}", row.label),
                    None => row.label.clone(),
                });
                if response.clicked() {
                    picked = Some(row.pick);
                }
                n += 1;
            }
            if section.more > 0 {
                let more = format!("{} more", commas(section.more as u64));
                quiet(ui, words, top, MORE, more.clone());
                drawn.push(more);
                top += MORE;
            }
        }
        if let Some(pick) = picked {
            self.choose(&ui.ctx().clone(), env, pick, asks);
            // The field keeps the keyboard, so that Up and Down go on.
            ui.memory_mut(|m| m.request_focus(field_id()));
            ui.ctx().request_repaint();
        }
    }
}
