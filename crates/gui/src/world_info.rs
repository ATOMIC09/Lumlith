//! The panel under the world's name: what was opened and what draws it.

use std::sync::{Arc, Weak};

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    Align, Context, CursorIcon, FontId, Galley, Id, Painter, Rect, Sense, pos2, vec2,
};
use project::{Facts, OpenWorld, Textures};
use world::Dimension;

use crate::bar_panel::{self, Panel, SIDE};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::map_worker::SharedPacks;
use crate::text::shown;
use crate::{text, theme};

mod job;
mod rows;
#[cfg(test)]
mod tests;

use job::{Count, Later};
pub use rows::commas;
use rows::{Counted, Known, Row, Value, rows};

/// The panel's width and its room above and below.
const WIDTH: f32 = 370.0;
const TOP: f32 = 12.0;
const BOTTOM: f32 = 17.0;
/// The heights of a heading, of a row with room enough and of the line between the parts.
const HEADING: f32 = 32.0;
const ROW: f32 = 27.0;
const LINE: f32 = 20.0;
/// The button's height, the room above it and that inside it at its ends.
const BUTTON: f32 = 30.0;
const ABOVE_BUTTON: f32 = 11.0;
const PAD: f32 = 12.0;
/// The least room between a label and its value.
const BETWEEN: f32 = 16.0;
/// The size of all words.
const WORDS: f32 = 14.0;

/// What was read of one world.
struct Data {
    world: Weak<OpenWorld>,
    facts: Option<Later<Facts>>,
    count: Option<Count>,
}

impl Data {
    fn of(world: &Arc<OpenWorld>) -> Data {
        Data {
            world: Arc::downgrade(world),
            facts: None,
            count: None,
        }
    }
}

/// What is kept of the panel while the world stays open.
pub struct Held {
    data: Data,
    open: bool,
}

/// What the panel needs of the screen it is on.
pub struct Sources<'a> {
    pub world: &'a Arc<OpenWorld>,
    pub packs: &'a SharedPacks,
    /// The dimensions that list chunks.
    pub dims: &'a [Dimension],
    /// The name of the graphics card.
    pub card: String,
    /// The identifiers of the blocks found missing.
    pub missing: Vec<String>,
}

/// The state of the panel under the world's name.
pub struct WorldInfo {
    /// The panel.
    pub panel: Panel,
    data: Data,
    /// Read anew with every screen: the game files may have changed.
    textures: Option<Later<Textures>>,
    /// "Copy" was chosen since the panel opened.
    copied: bool,
}

impl WorldInfo {
    /// For the world on a new screen, with what was kept of the screen before. A world that
    /// was read again is counted anew.
    pub fn new(world: &Arc<OpenWorld>, held: Option<Held>) -> WorldInfo {
        let mut panel = Panel::default();
        let mut data = None;
        if let Some(held) = held {
            if held.open {
                panel.open();
            }
            data = Some(held.data).filter(|d| d.world.ptr_eq(&Arc::downgrade(world)));
        }
        WorldInfo {
            panel,
            data: data.unwrap_or_else(|| Data::of(world)),
            textures: None,
            copied: false,
        }
    }

    /// What goes on to the next screen of the world.
    pub fn keep(self) -> Held {
        Held {
            open: self.panel.is_open(),
            data: self.data,
        }
    }

    /// Opens or closes the panel, as its button does.
    pub fn toggle(&mut self) {
        if self.panel.is_open() {
            self.panel.close();
        } else {
            self.copied = false;
            self.panel.open();
        }
    }

    /// Starts what has not been started; each is read once.
    fn start(&mut self, ctx: &Context, world: &Arc<OpenWorld>, packs: &SharedPacks) {
        if self.data.facts.is_none() {
            let (world, woken) = (Arc::clone(world), ctx.clone());
            self.data.facts = Some(Later::start(
                move || Some(world.facts()),
                move || woken.request_repaint(),
            ));
        }
        if self.textures.is_none() && matches!(packs.get(), Some(Ok(_))) {
            let (packs, woken) = (Arc::clone(packs), ctx.clone());
            self.textures = Some(Later::start(
                move || Some(packs.get()?.as_ref().ok()?.packs.textures()),
                move || woken.request_repaint(),
            ));
        }
        if self.data.count.is_none() {
            self.data.count = Some(Count::start(Arc::clone(world), ctx));
        }
    }

    /// Draws the panel under the name, over everything; returns the text to copy when "Copy"
    /// was chosen.
    pub fn paint(
        &mut self,
        ctx: &Context,
        from: Sources<'_>,
        drawn: &mut Vec<String>,
    ) -> Option<String> {
        let open = self.panel.is_open() && self.panel.button() != Rect::NOTHING;
        if let Some(count) = &self.data.count {
            count.watching.show(ctx, open);
        }
        let copy = Id::unique("copy world info");
        if !open {
            self.copied = false;
            // The focus goes back from a button that is gone.
            if ctx.memory(|m| m.has_focus(copy)) {
                ctx.memory_mut(|m| m.request_focus(Id::unique("world name")));
            }
            return None;
        }
        self.start(ctx, from.world, from.packs);
        let facts = self.data.facts.as_ref().and_then(Later::get).flatten();
        let textures = self.textures.as_ref().and_then(Later::get).flatten();
        let count = self.data.count.as_ref();
        let counted = match count.and_then(|c| c.counts.get()) {
            Some(Some(counts)) => Counted::Done(counts),
            Some(None) => Counted::Failed,
            None => Counted::Running(count.map_or(0, Count::percent)),
        };
        let rows = rows(&Known {
            edition: from.world.edition(),
            facts,
            textures,
            counted,
            dims: from.dims,
            card: &from.card,
        });

        let room = ctx.content_rect().bottom() - 8.0 - bar_panel::top(self.panel.button());
        let row = row_height(&rows, room);
        let layer = bar_panel::layer("world info");
        let painter = ctx.layer_painter(layer);
        let panel = self.panel.ground(ctx, &painter, WIDTH, height(&rows, row));
        let line = bar_panel::border(ctx.pixels_per_point());
        let (left, right) = (panel.left() + SIDE, panel.right() - SIDE);
        let mut y = panel.top() + TOP;
        // Where "Copy" begins.
        let mut copy_at = None;
        for item in &rows {
            match item {
                Row::Heading(words) => {
                    let at = pos2(left, y + HEADING / 2.0);
                    let font = semibold(WORDS);
                    text::line(&painter, at, Align::Min, words, font, theme::TEXT);
                    drawn.push(words.to_string());
                    y += HEADING;
                }
                Row::Fact(label, value) => {
                    let middle = y + row / 2.0;
                    let at = pos2(left, middle);
                    let font = regular(WORDS);
                    let said = text::line(&painter, at, Align::Min, label, font, theme::QUIET);
                    drawn.push(label.to_string());
                    if let Some(value) = value {
                        let room = right - said.right() - BETWEEN;
                        let (galley, words) = value_galley(&painter, value, room);
                        let at = pos2(right, middle);
                        text::galley(&painter, at, Align::Max, galley, theme::TEXT);
                        drawn.push(words);
                    }
                    y += row;
                }
                Row::Line => {
                    painter.hline(left..=right, (y + LINE / 2.0).round(), line);
                    y += LINE;
                }
                Row::Copy => copy_at = Some(pos2(left, y + ABOVE_BUTTON)),
            }
        }
        let words = if self.copied { "Copied" } else { "Copy" };
        let galley = painter.layout_no_wrap(words.to_string(), regular(WORDS), theme::TEXT);
        let size = vec2(galley.size().x.ceil() + 2.0 * PAD, BUTTON);
        let rect = Rect::from_min_size(copy_at.unwrap_or(panel.min).round(), size);
        self.panel.set_control(rect);
        // The pointer's presses are the panel's own; this is for the keyboard and the cursor.
        let response = self
            .panel
            .block(ctx, layer, |ui| ui.interact(rect, copy, Sense::click()));
        focus::stop(ctx, Region::Help, response.id, rect);
        let fill = if response.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            theme::CHOSEN
        } else {
            theme::BUTTON
        };
        painter.rect_filled(rect, 3.0, fill);
        text::galley(&painter, rect.center(), Align::Center, galley, theme::TEXT);
        drawn.push(words.to_string());
        let chosen = self.panel.take_chosen() || response.clicked();
        if !chosen {
            return None;
        }
        self.copied = true;
        ctx.request_repaint();
        let counts = match counted {
            Counted::Done(counts) => Some(counts),
            _ => None,
        };
        let none = Facts::default();
        Some(
            facts
                .unwrap_or(&none)
                .report(counts, textures, &from.missing, Some(&from.card)),
        )
    }
}

/// The height of each fact's row where the panel may be `room` high: closer than usual rather
/// than cut.
fn row_height(rows: &[Row], room: f32) -> f32 {
    let facts = rows.iter().filter(|r| matches!(r, Row::Fact(..))).count();
    ((room - height(rows, 0.0)) / facts.max(1) as f32).min(ROW)
}

/// The panel's height with fact rows of height `row`.
fn height(rows: &[Row], row: f32) -> f32 {
    let parts = rows.iter().map(|item| match item {
        Row::Heading(_) => HEADING,
        Row::Fact(..) => row,
        Row::Line => LINE,
        Row::Copy => ABOVE_BUTTON + BUTTON,
    });
    TOP + parts.sum::<f32>() + BOTTOM
}

/// A value laid out in at most `room`, and what it then says.
fn value_galley(painter: &Painter, value: &Value, room: f32) -> (Arc<Galley>, String) {
    let font: FontId = regular(WORDS);
    let (words, colour) = match value {
        Value::Said(words) => (words.clone(), theme::TEXT),
        Value::Quiet(words) => (words.clone(), theme::QUIET),
        Value::Folder(words) => {
            let fits = |words: &str| {
                let words = shown(words).into_owned();
                let galley = painter.layout_no_wrap(words, font.clone(), theme::TEXT);
                galley.size().x <= room
            };
            (cut_in_front(words, fits), theme::TEXT)
        }
    };
    let mut job = LayoutJob::simple_singleline(shown(&words).into_owned(), font, colour);
    job.wrap = TextWrapping::truncate_at_width(room.max(0.0));
    (painter.layout_job(job), words)
}

/// `words`, or "…" and as much of their end as `fits`.
fn cut_in_front(words: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(words) {
        return words.to_string();
    }
    words
        .char_indices()
        .skip(1)
        .map(|(at, _)| format!("…{}", &words[at..]))
        .find(|cut| fits(cut))
        .unwrap_or_else(|| "…".to_string())
}
