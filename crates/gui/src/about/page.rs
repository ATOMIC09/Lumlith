//! "What's new": the row that leads to it, and the page that takes the panel's place.

use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, CursorIcon, Galley, Painter, Rect, Sense, Stroke, StrokeKind, TextFormat, pos2,
    vec2,
};

use super::fetch::Changes;
use super::notes::{Block, Kind};
use super::release::{Button, button};
use super::{
    About, INSET, Outside, PADDING, ROW, VERSION, WIDTH, control, id, outward, strokes, tip,
    tip_wanted, word,
};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::newer::{State, Version, number};
use crate::self_update;
use crate::{pixels, text, theme};

/// The control of the row "What's new".
pub(super) const ROW_ID: &str = "what's new";
/// The control of the back arrow.
pub(super) const BACK_ID: &str = "back";
/// What the row and the page's title say.
const WHATS_NEW: &str = "What's new";
/// What the page says while the text is on its way.
const LOADING: &str = "Loading";
/// What it says after a failure.
const FAILED: &str = "The changes could not be loaded.";
/// The row to the releases, and what it says when the text does not fit.
const EARLIER: &str = "Earlier versions";
const ALL: &str = "All changes and earlier versions";

/// Height of a line of the text.
const LINE: f32 = 20.0;
/// Where the text starts, below the panel's top.
const HEAD: f32 = 57.0;
/// Space the items of a list are moved in, per level.
const STEP: f32 = 15.0;
/// Height of the main button, and the space above and below it.
const BUTTON: f32 = 36.0;
const ABOVE_BUTTON: f32 = 6.0;
const BELOW_BUTTON: f32 = 5.0;

/// The version whose changes are shown.
fn shown_version(state: State) -> Version {
    match state {
        State::Newer(version) => version,
        State::Unknown | State::UpToDate => number(VERSION).unwrap_or_default(),
    }
}

/// A block placed below the one before.
struct Placed<'a> {
    block: &'a Block,
    /// Space above it.
    gap: f32,
    /// Its lines that are shown.
    lines: usize,
}

/// A link's place in a block: the first and the end of its characters, and its address.
type Link = (usize, usize, String);

/// The space between two blocks.
fn gap(before: &Kind, next: &Kind) -> f32 {
    match (before, next) {
        (_, Kind::Heading) => 9.0,
        (Kind::Heading, _) | (Kind::Item { .. }, Kind::Item { .. }) => 4.0,
        _ => 8.0,
    }
}

/// How far the words of a block are moved in, and its mark stands before them.
fn indent(painter: &Painter, kind: &Kind) -> f32 {
    let Kind::Item { depth, number } = kind else {
        return 0.0;
    };
    let mark = number.as_ref().map_or(0.0, |number| {
        let galley = painter.layout_no_wrap(number.clone(), regular(14.0), theme::TEXT);
        galley.size().x.ceil() + 5.0
    });
    STEP * f32::from(*depth) + mark.max(STEP)
}

/// The words of `block` broken to the room, at most `lines` of them and then "…"; with the
/// places of its links.
fn laid(painter: &Painter, block: &Block, lines: Option<usize>) -> (Arc<Galley>, Vec<Link>) {
    let width = WIDTH - 2.0 - 2.0 * PADDING - 2.0 * INSET - indent(painter, &block.kind);
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut links: Vec<Link> = Vec::new();
    let mut at = 0;
    for span in &block.spans {
        let bold = span.bold || block.kind == Kind::Heading;
        let font = if bold { semibold(14.0) } else { regular(14.0) };
        let mut format = TextFormat::simple(font, theme::TEXT);
        format.line_height = Some(LINE);
        let end = at + span.text.chars().count();
        if let Some(address) = &span.link {
            format.underline = Stroke::new(1.0, theme::TEXT);
            // The bold and the plain words of one link are one link.
            match links.last_mut() {
                Some(last) if last.1 == at && last.2 == *address => last.1 = end,
                _ => links.push((at, end, address.clone())),
            }
        }
        at = end;
        job.append(&span.text, 0.0, format);
    }
    if let Some(lines) = lines {
        // A line that cannot fit makes the layout end the last one with "…".
        let format = job.sections.last().map(|s| s.format.clone());
        job.append("\nx", 0.0, format.unwrap_or_default());
        job.wrap.max_rows = lines;
    }
    (painter.layout_job(job), links)
}

/// The blocks that fit into `room`, and whether something is left out.
fn fitted<'a>(painter: &Painter, blocks: &'a [Block], room: f32) -> (Vec<Placed<'a>>, bool) {
    let mut placed: Vec<Placed> = Vec::new();
    let mut used = 0.0;
    for block in blocks {
        let gap = placed
            .last()
            .map_or(0.0, |p| gap(&p.block.kind, &block.kind));
        let lines = laid(painter, block, None).0.rows.len();
        let fit = ((room - used - gap) / LINE).floor().max(0.0) as usize;
        if fit > 0 {
            placed.push(Placed {
                block,
                gap,
                lines: lines.min(fit),
            });
        }
        if lines > fit {
            // A heading with nothing of its own under it says nothing.
            if placed.len() > 1 && placed.last().is_some_and(|p| p.block.kind == Kind::Heading) {
                placed.pop();
            }
            return (placed, true);
        }
        used += gap + lines as f32 * LINE;
    }
    (placed, false)
}

/// The places of the characters `from..to` of `galley` at `min`, one rectangle for each line.
fn places(galley: &Galley, min: egui::Pos2, from: usize, to: usize) -> Vec<Rect> {
    let mut places = Vec::new();
    let mut at = 0;
    for row in &galley.rows {
        let mut place = Rect::NOTHING;
        for glyph in &row.glyphs {
            if (from..to).contains(&at) {
                let left = min + row.pos.to_vec2() + vec2(glyph.pos.x, 0.0);
                place = place.union(Rect::from_min_size(left, vec2(glyph.advance_width, LINE)));
            }
            at += 1;
        }
        at += usize::from(row.ends_with_newline);
        if place.is_positive() {
            places.push(place);
        }
    }
    places
}

impl About {
    /// Shows the page and fetches its text.
    fn turn_to_page(&mut self, ctx: &egui::Context, state: State) {
        self.page = true;
        if focus::by_keys(ctx) {
            self.focus_next = Some(id(BACK_ID));
        }
        self.fetch(ctx, shown_version(state));
        ctx.request_repaint();
    }

    /// Asks for the text of `version`, which a script run never does.
    fn fetch(&mut self, ctx: &egui::Context, version: Version) {
        let asks = !self.scripted || self_update::SCRIPTS_COUNT;
        if let Some(source) = self.source.filter(|_| asks) {
            let url = self_update::notes_url(source, version);
            self.notes.want(version, url, ctx);
        }
    }

    /// The row "What's new", which leads to the page.
    pub(super) fn whats_new_row(
        &mut self,
        ui: &mut egui::Ui,
        row: Rect,
        state: State,
        drawn: &mut Vec<String>,
    ) {
        let response = control(ui, row, ROW_ID, theme::BUTTON);
        let painter = ui.painter();
        let y = row.center().y;
        word(painter, row.left() + INSET, y, Align::Min, WHATS_NEW, drawn);
        let corner = pos2(row.right() - INSET - 7.0, y - 6.0);
        let chevron = [(1.0, 1.0), (6.0, 6.0), (1.0, 11.0)];
        strokes(painter, corner, &chevron, 1.6, theme::QUIET, false);
        if response.clicked() {
            self.turn_to_page(ui.ctx(), state);
        }
    }

    /// Draws "What's new" in the panel's place.
    pub(super) fn page_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        state: State,
        source: &str,
        drawn: &mut Vec<String>,
    ) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let painter = ui.painter().clone();
        let version = shown_version(state);
        let newer = matches!(state, State::Newer(_));
        let min = pos2(bar.left() + 8.0, bar.bottom() + 6.0);
        let button_room = if newer {
            ABOVE_BUTTON + BUTTON + BELOW_BUTTON
        } else {
            0.0
        };
        // Line, row, button, padding and border, under what is shown.
        let under = 17.0 + ROW + button_room + PADDING + 1.0;
        let room = ctx.content_rect().bottom() - min.y - 6.0 - HEAD - under;

        let changes = self.notes.of(version);
        let coming = matches!(changes, Changes::Loading);
        let failed = matches!(changes, Changes::Failed);
        let (placed, cut) = match changes {
            Changes::Read(blocks) => fitted(&painter, blocks, room - 14.0),
            Changes::Loading | Changes::Failed => (Vec::new(), false),
        };
        let text_height: f32 = placed.iter().map(|p| p.gap + p.lines as f32 * LINE).sum();
        let middle = if failed {
            LINE + 16.0 + 32.0 + 10.0
        } else if coming {
            LINE + 14.0
        } else if placed.is_empty() {
            0.0
        } else {
            text_height + 14.0
        };
        // Laid out here, as what follows may not borrow the text. Only the last block ends
        // with "…".
        let last = placed.len().saturating_sub(1);
        let placed: Vec<_> = placed
            .into_iter()
            .enumerate()
            .map(|(at, p)| {
                let lines = (cut && at == last).then_some(p.lines);
                let (galley, links) = laid(&painter, p.block, lines);
                (p.gap, p.block.kind.clone(), galley, links)
            })
            .collect();

        let height = HEAD + middle + under;
        let panel = pixels::rect(ppp, Rect::from_min_size(min, vec2(WIDTH, height)));
        self.panel = panel;
        let line = Stroke::new(pixels::width(ppp, 1.0), theme::BORDER);
        painter.rect(panel, 6.0, theme::SIDE, line, StrokeKind::Inside);
        let left = panel.left() + 1.0 + PADDING;
        let right = panel.right() - 1.0 - PADDING;
        let text_left = left + INSET;

        // The head: the arrow and the title.
        let y = panel.top() + 1.0 + PADDING + 19.0;
        let back = Rect::from_center_size(pos2(text_left + 7.0, y), vec2(28.0, 28.0));
        let response = control(ui, pixels::rect(ppp, back), BACK_ID, theme::BUTTON);
        let corner = pos2(text_left, y - 6.0);
        for points in [
            &[(13.0, 6.0), (1.0, 6.0)][..],
            &[(6.0, 1.0), (1.0, 6.0), (6.0, 11.0)],
        ] {
            strokes(&painter, corner, points, 1.6, theme::TEXT, false);
        }
        if response.clicked() {
            self.page = false;
            if focus::by_keys(&ctx) {
                self.focus_next = Some(id(ROW_ID));
            }
            ctx.request_repaint();
        }
        let [major, minor, patch] = version;
        let title = format!("{WHATS_NEW} in {major}.{minor}.{patch}");
        let at = pos2(text_left + 29.0, y);
        text::line(
            &painter,
            at,
            Align::Min,
            &title,
            semibold(14.0),
            theme::TEXT,
        );
        drawn.push(title);

        let mut top = panel.top() + HEAD;
        let mut hint = None;
        for (number_in_text, (gap, kind, galley, links)) in placed.into_iter().enumerate() {
            top += gap;
            let x = text_left + indent(&painter, &kind);
            let lines = galley.rows.len() as f32;
            let first = top + LINE / 2.0;
            if let Kind::Item { depth, number } = &kind {
                let mark = text_left + STEP * f32::from(*depth);
                match number {
                    Some(number) => {
                        let at = pos2(mark, first);
                        let font = regular(14.0);
                        text::line(&painter, at, Align::Min, number, font, theme::TEXT);
                    }
                    None => {
                        painter.circle_filled(pos2(mark + 2.5, first), 2.5, theme::QUIET);
                    }
                }
            }
            let at = pos2(x, top + lines * LINE / 2.0);
            drawn.push(galley.rows.iter().map(|row| row.text()).collect());
            let origin = text::galley(&painter, at, Align::Min, galley.clone(), theme::TEXT).min;
            for (link_number, (from, to, address)) in links.into_iter().enumerate() {
                let rects = places(&galley, origin, from, to);
                let Some(&start) = rects.first() else {
                    continue;
                };
                let mut clicked = false;
                for (part, &rect) in rects.iter().enumerate() {
                    let what = ("link", number_in_text, link_number, part);
                    let response = ui.interact(rect, egui::Id::unique(what), Sense::click());
                    // Tab stops once at a link, also one over two lines.
                    if part == 0 {
                        match rects.get(1) {
                            Some(&mate) => {
                                focus::stop_with(&ctx, Region::Bar, response.id, rect, mate);
                            }
                            None => focus::stop(&ctx, Region::Bar, response.id, rect),
                        }
                    }
                    if response.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if tip_wanted(&ctx, &response) {
                        hint = Some((start, address.clone()));
                    }
                    clicked |= response.clicked();
                }
                if clicked {
                    self.go(&Outside::Address(address));
                }
            }
            top += lines * LINE;
        }
        if coming {
            let at = pos2(text_left, top + LINE / 2.0);
            let font = regular(14.0);
            text::line(&painter, at, Align::Min, LOADING, font, theme::QUIET);
            drawn.push(LOADING.to_string());
            // Also a window that follows a lost one, which nothing wakes, sees the answer.
            if self.notes.coming() {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        if failed {
            let y = top + LINE / 2.0;
            word(&painter, text_left, y, Align::Min, FAILED, drawn);
            let says = "Try again";
            let galley = painter.layout_no_wrap(says.to_string(), regular(14.0), theme::TEXT);
            let size = vec2(galley.size().x.ceil() + 28.0, 32.0);
            let rect = Rect::from_min_size(pos2(text_left, top + LINE + 16.0), size);
            let rect = pixels::rect(ppp, rect);
            painter.rect_filled(rect, 3.0, theme::BUTTON);
            let response = control(ui, rect, "notes again", theme::CHOSEN);
            text::galley(&painter, rect.center(), Align::Center, galley, theme::TEXT);
            drawn.push(says.to_string());
            if response.clicked() {
                // The button goes away; the keyboard stays on the page.
                if response.has_focus() {
                    ctx.memory_mut(|m| m.request_focus(id(BACK_ID)));
                }
                self.fetch(&ctx, version);
                ctx.request_repaint();
            }
        }

        let mut top = panel.top() + HEAD + middle;
        let part = vec2(right - left - 2.0 * INSET, pixels::width(ppp, 1.0));
        let under = pos2(text_left, pixels::edge(ppp, top + 8.0));
        painter.rect_filled(Rect::from_min_size(under, part), 0.0, theme::LINE);
        top += 17.0;

        let row = Rect::from_min_max(pos2(left, top), pos2(right, top + ROW));
        top += ROW;
        let says = if cut { ALL } else { EARLIER };
        let response = control(ui, row, "releases", theme::BUTTON);
        let y = row.center().y;
        word(&painter, text_left, y, Align::Min, says, drawn);
        let arrow = outward(&painter, row, theme::QUIET);
        let at = pos2(arrow.x - 8.0, y);
        let font = regular(14.0);
        text::line(&painter, at, Align::Max, "GitHub", font, theme::QUIET);
        drawn.push("GitHub".to_string());
        if response.clicked() {
            self.go(&Outside::Address(format!("{source}/releases")));
        }

        if newer {
            let min = pos2(text_left, top + ABOVE_BUTTON);
            let size = vec2(right - left - 2.0 * INSET, BUTTON);
            let rect = pixels::rect(ppp, Rect::from_min_size(min, size));
            self.page_button(ui, rect, source, drawn);
        }
        // Last, so that it lies over all of the page.
        if let Some((anchor, address)) = hint {
            tip(&painter, anchor, &address);
            drawn.push(address);
        }
    }

    /// The main button over the whole width, which does what the panel's does.
    fn page_button(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        source: &str,
        drawn: &mut Vec<String>,
    ) {
        let painter = ui.painter().clone();
        let does = button(self.can_update, self.failed.as_ref());
        let (says, arrow) = match does {
            Button::Download => ("Download", 19.0),
            Button::Update | Button::TryAgain => ("Update", 0.0),
        };
        painter.rect_filled(rect, 3.0, theme::ACCENT);
        let response = control(ui, rect, "page release", theme::ACCENT_UNDER);
        let galley = painter.layout_no_wrap(says.to_string(), semibold(14.0), theme::DARK);
        let width = galley.size().x;
        let at = pos2(rect.center().x - (width + arrow) / 2.0, rect.center().y);
        text::galley(&painter, at, Align::Min, galley, theme::DARK);
        drawn.push(says.to_string());
        if does == Button::Download {
            let end = rect.with_max_x(at.x + width + arrow + INSET);
            outward(&painter, end, theme::DARK);
        }
        if response.clicked() {
            self.press_release(does, source);
        }
    }
}
