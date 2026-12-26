//! The label "7 blocks missing" in the top bar and the panel under it. The panel takes its input
//! before the window sees it, as the one under "?" does.

use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, Context, CursorIcon, Event, Galley, Id, Key, LayerId, Order,
    PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use super::{Game, Group, Tally, groups, listed};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::{pixels, text, theme, view_keys};

/// The pure colour of a block without files.
const MAGENTA: Color32 = Color32::from_rgb(255, 0, 255);
/// Room inside the label at its ends and between its parts.
const PAD: f32 = 10.0;
/// The side of the square, and the width of the small arrow.
const SQUARE: f32 = 12.0;
const ARROW: f32 = 10.0;
/// The size of the label's words.
const WORDS: f32 = 14.0;
/// The panel's width, its room left and right, above and below.
const WIDTH: f32 = 330.0;
const SIDE: f32 = 18.0;
const TOP: f32 = 10.0;
const BOTTOM: f32 = 12.0;
/// The height of a heading, of a name's row and of a line with its room.
const HEADING: f32 = 32.0;
const ROW: f32 = 24.0;
const LINE: f32 = 25.0;
/// The keys that act on a view and do nothing while the panel is open, by their places.
const STOPPED: [Key; 8] = [
    Key::W,
    Key::A,
    Key::S,
    Key::D,
    Key::E,
    Key::Q,
    Key::P,
    Key::Home,
];

/// The label's words.
fn words(count: usize) -> String {
    let blocks = if count == 1 { "block" } else { "blocks" };
    format!("{count} {blocks} missing")
}

/// How wide the label of `words` is.
fn width_of(painter: &egui::Painter, words: &str) -> f32 {
    let galley = painter.layout_no_wrap(words.to_string(), regular(WORDS), theme::TEXT);
    PAD + SQUARE + PAD + galley.size().x.ceil() + PAD + ARROW + PAD
}

/// The label's state and the panel's.
pub struct Missing {
    /// What was found.
    pub tally: Tally,
    open: bool,
    /// Where the label and "?" were drawn last.
    button: Rect,
    help: Rect,
    /// Where the panel was drawn last.
    panel: Rect,
    /// Buttons whose press the panel took, so their release is its own too.
    swallowed: Vec<PointerButton>,
}

impl Default for Missing {
    fn default() -> Missing {
        Missing {
            tally: Tally::default(),
            open: false,
            button: Rect::NOTHING,
            help: Rect::NOTHING,
            panel: Rect::NOTHING,
            swallowed: Vec::new(),
        }
    }
}

impl Missing {
    /// Whether the panel is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Takes the panel off the screen.
    pub fn close(&mut self) {
        self.open = false;
        self.panel = Rect::NOTHING;
    }

    /// Tells where "?" is, or that there is none.
    pub fn set_help(&mut self, help: Option<Rect>) {
        self.help = help.unwrap_or(Rect::NOTHING);
    }

    /// The label's width in its long and in its short form; `None` while nothing is missing.
    pub fn widths(&self, painter: &egui::Painter) -> Option<[f32; 2]> {
        let count = self.tally.count();
        (count > 0).then(|| {
            [
                width_of(painter, &words(count)),
                width_of(painter, &count.to_string()),
            ]
        })
    }

    /// Draws the label with its left middle at `at`; true when it was pressed.
    pub fn label(
        &mut self,
        ui: &mut egui::Ui,
        at: Pos2,
        long: bool,
        drawn: &mut Vec<String>,
    ) -> bool {
        let count = self.tally.count();
        let says = if long {
            words(count)
        } else {
            count.to_string()
        };
        let size = vec2(width_of(ui.painter(), &says), 32.0);
        let rect = Rect::from_min_size(pos2(at.x, at.y - 16.0).round(), size);
        self.button = rect;
        let response = ui.interact(rect, Id::unique("missing blocks"), Sense::click());
        focus::stop(ui.ctx(), Region::Bar, response.id, rect);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, 3.0, theme::BUTTON);
        let square = Rect::from_center_size(
            pos2(rect.left() + PAD + SQUARE / 2.0, at.y),
            vec2(SQUARE, SQUARE),
        );
        painter.rect_filled(square, 0.0, MAGENTA);
        let left = pos2(square.right() + PAD, at.y);
        text::line(
            painter,
            left,
            Align::Min,
            &says,
            regular(WORDS),
            theme::TEXT,
        );
        drawn.push(says);
        arrow(
            painter,
            pos2(rect.right() - PAD - ARROW / 2.0, at.y),
            self.open,
        );
        let clicked = response.clicked();
        if clicked {
            if self.open {
                self.close();
            } else {
                self.open = true;
            }
        }
        clicked
    }

    /// Takes out of a frame's input what belongs to the panel.
    pub fn filter(&mut self, raw: &mut egui::RawInput) {
        raw.events.retain(|event| !self.takes(event));
    }

    /// Acts on one event; true if nothing else may see it.
    fn takes(&mut self, event: &Event) -> bool {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed: true,
                ..
            } => {
                // A release that never came.
                self.swallowed.retain(|b| b != button);
                // The label closes the panel itself.
                if !self.open || self.button.contains(*pos) {
                    return false;
                }
                if !self.panel.contains(*pos) {
                    self.close();
                    // "?" closes this and opens its own.
                    if self.help.contains(*pos) {
                        return false;
                    }
                }
                self.swallowed.push(*button);
                true
            }
            Event::PointerButton { button, .. } => {
                let own = self.swallowed.contains(button);
                self.swallowed.retain(|b| b != button);
                own
            }
            Event::MouseWheel { .. } | Event::Zoom(_) => self.open,
            // Releases pass, so that no key stays held.
            Event::Key {
                key,
                physical_key,
                pressed: true,
                ..
            } if self.open => {
                if *key == Key::Escape {
                    self.close();
                    return true;
                }
                STOPPED.contains(&view_keys::place(*key, *physical_key))
            }
            _ => false,
        }
    }

    /// Draws the panel under the label, over everything; `name` is the game's name for a block.
    pub fn paint(
        &mut self,
        ctx: &Context,
        game: &Game,
        name: impl Fn(&str) -> String,
        drawn: &mut Vec<String>,
    ) {
        if !self.open || self.button == Rect::NOTHING {
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::unique("missing"));
        let painter = ctx.layer_painter(layer);
        let groups = groups(&self.tally.ordered(), game, name);
        let inner = WIDTH - 2.0 * SIDE;
        let lay = |words: &str, font, colour| -> Arc<Galley> {
            let mut job = LayoutJob::simple_singleline(words.to_string(), font, colour);
            job.wrap = TextWrapping::truncate_at_width(inner);
            painter.layout_job(job)
        };
        let says: Vec<Option<Arc<Galley>>> = groups
            .iter()
            .map(|g| {
                g.says.map(|words| {
                    painter.layout(words.to_string(), regular(14.0), theme::TEXT, inner)
                })
            })
            .collect();
        // All but the names' rows: headings, what helps and the lines.
        let fixed = TOP
            + BOTTOM
            + HEADING * groups.len() as f32
            + LINE * groups.len().saturating_sub(1) as f32
            + says
                .iter()
                .flatten()
                .map(|s| LINE + s.size().y)
                .sum::<f32>();
        let screen = ctx.content_rect();
        let top = self.button.bottom() + 4.0;
        let room = screen.bottom() - 8.0 - top - fixed;
        let shown = listed(&groups, (room / ROW).max(0.0) as usize);
        let rows: usize = shown
            .iter()
            .zip(&groups)
            .map(|(&s, g): (&usize, &Group)| s + usize::from(s < g.names.len()))
            .sum();
        let high = fixed + ROW * rows as f32;

        let ppp = ctx.pixels_per_point();
        let left = self
            .button
            .left()
            .min(screen.right() - 8.0 - WIDTH)
            .max(screen.left());
        let panel = pixels::rect(ppp, Rect::from_min_size(pos2(left, top), vec2(WIDTH, high)));
        self.panel = panel;
        let line = Stroke::new(pixels::width(ppp, 1.0), theme::BORDER);
        painter.rect(panel, 3.0, theme::BAR, line, StrokeKind::Inside);

        let left = panel.left() + SIDE;
        let mut y = panel.top() + TOP;
        let rule = |y: &mut f32| {
            painter.hline(left..=panel.right() - SIDE, (*y + LINE / 2.0).round(), line);
            *y += LINE;
        };
        let row = |drawn: &mut Vec<String>,
                   y: &mut f32,
                   high: f32,
                   galley: Arc<Galley>,
                   words: String| {
            let at = pos2(left, *y + high / 2.0);
            text::galley(&painter, at, Align::Min, galley, theme::TEXT);
            drawn.push(words);
            *y += high;
        };
        for (i, ((group, &count), says)) in groups.iter().zip(&shown).zip(says).enumerate() {
            if i > 0 {
                rule(&mut y);
            }
            let heading = lay(&group.heading, semibold(14.0), theme::TEXT);
            row(drawn, &mut y, HEADING, heading, group.heading.clone());
            for (_, name) in &group.names[..count] {
                let galley = lay(name, regular(14.0), theme::QUIET);
                row(drawn, &mut y, ROW, galley, name.clone());
            }
            let left_out = group.names.len() - count;
            if left_out > 0 {
                let words = format!("and {left_out} more");
                let galley = lay(&words, regular(14.0), theme::QUIET);
                row(drawn, &mut y, ROW, galley, words);
            }
            if let Some(says) = says {
                rule(&mut y);
                painter.galley(pos2(left, y.round()), says.clone(), theme::TEXT);
                drawn.push(group.says.unwrap_or_default().to_string());
                y += says.size().y;
            }
        }
        // Keeps the pointer from what is under the panel.
        egui::Area::new(layer.id)
            .order(layer.order)
            .fixed_pos(panel.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.allocate_exact_size(panel.size(), Sense::hover());
            });
    }
}

/// A small arrow around `at`, up while the panel is open.
fn arrow(painter: &egui::Painter, at: Pos2, up: bool) {
    let stroke = Stroke::new(1.5, theme::QUIET);
    let turn = if up { -1.0 } else { 1.0 };
    let points = [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)].map(|(x, y)| at + vec2(x, y * turn));
    for ends in points.windows(2) {
        painter.line_segment([ends[0], ends[1]], stroke);
    }
}
