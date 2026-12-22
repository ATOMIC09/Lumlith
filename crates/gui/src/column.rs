//! The side column of an opened world: the dimension and the height scale.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::text::CCursorRange;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Align2, CursorIcon, Frame, Key, Margin, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextEdit, pos2, vec2,
};
use project::NO_TOP;
use world::{Dimension, RegionPos};

use crate::fonts::{regular, semibold};
use crate::render_box::{Height, RenderBox};
use crate::theme;

/// Seconds a height has to rest before the map changes.
const REST: f64 = 0.25;
/// Width of the scale.
const SCALE_WIDTH: f32 = 120.0;
/// Room beside the scale that also takes hold of a line.
const GRAB: f32 = 8.0;
/// Points from a line that still take hold of it.
const REACH: f32 = 10.0;
/// The least points between the middles of two fields.
const APART: f32 = 38.0;
/// Room above and below the scale for the numbers at its ends.
const END_ROOM: f32 = 22.0;
/// Size of the number field.
const FIELD: egui::Vec2 = vec2(66.0, 34.0);
/// The most sample points along a side of the view.
const SAMPLES: i64 = 128;
/// Blocks along a side of a region.
const REGION: i32 = 512;

/// The lowest and highest height of a dimension's scale.
pub fn range(dim: Dimension) -> (i32, i32) {
    match dim {
        Dimension::Overworld => (-64, 319),
        Dimension::Nether => (0, 127),
        Dimension::End => (0, 255),
    }
}

/// How far below the top of a scale `height` high the middle of `y`'s room is.
fn place(y: i32, (min, max): (i32, i32), height: f32) -> f32 {
    let n = (max - min + 1) as f32;
    ((max - y) as f32 + 0.5) * height / n
}

/// The height `offset` below the top of a scale.
fn height_at(offset: f32, (min, max): (i32, i32), height: f32) -> i32 {
    let n = (max - min + 1) as f32;
    let down = (offset * n / height).floor().clamp(0.0, n - 1.0);
    max - down as i32
}

/// A bar of the scale; `top` and `bottom` are physical pixels below the scale's top.
#[derive(Debug, PartialEq)]
struct Bar {
    top: f32,
    bottom: f32,
    /// The lowest height it stands for.
    y: i32,
    /// The part of the scale's width.
    length: f32,
}

/// The bars of a scale `pixels` high, from the columns counted at each height from `min` on.
fn bars(counts: &[u32], min: i32, pixels: u32) -> Vec<Bar> {
    let most = counts.iter().copied().max().unwrap_or(0);
    let n = counts.len() as u64;
    if most == 0 || pixels == 0 {
        return Vec::new();
    }
    let length = |c: u32| (f64::from(c) / f64::from(most)).sqrt() as f32;
    let top_index = counts.len() - 1;
    let pixels64 = u64::from(pixels);
    if pixels64 >= n {
        let edge = |k: u64| (k as f64 * f64::from(pixels) / n as f64).round() as f32;
        return (0..n)
            .map(|k| {
                let index = top_index - k as usize;
                Bar {
                    top: edge(k),
                    bottom: edge(k + 1),
                    y: min + index as i32,
                    length: length(counts[index]),
                }
            })
            .filter(|b| b.length > 0.0)
            .collect();
    }
    (0..pixels64)
        .map(|p| {
            // The heights, counted from the highest, that touch this pixel row.
            let first = (p * n / pixels64) as usize;
            let end = ((p + 1) * n).div_ceil(pixels64) as usize;
            let largest = (first..end).map(|k| counts[top_index - k]).max();
            Bar {
                top: p as f32,
                bottom: p as f32 + 1.0,
                y: min + (top_index - (end - 1)) as i32,
                length: length(largest.unwrap_or(0)),
            }
        })
        .filter(|b| b.length > 0.0)
        .collect()
}

/// The columns at each height of the range among up to 128 x 128 points spread over the block
/// area `[x0, z0, x1, z1]`. `tops` is asked once for each region.
pub fn heights(
    area: [i32; 4],
    (min, max): (i32, i32),
    mut tops: impl FnMut(RegionPos) -> Option<Arc<[i16]>>,
) -> Vec<u32> {
    let mut counts = vec![0; (max - min + 1) as usize];
    let points = |from: i32, to: i32| {
        let width = i64::from(to) - i64::from(from);
        let n = width.clamp(0, SAMPLES);
        (0..n).map(move |i| (i64::from(from) + (2 * i + 1) * width / (2 * n)) as i32)
    };
    let mut held = HashMap::new();
    for z in points(area[1], area[3]) {
        for x in points(area[0], area[2]) {
            let region = RegionPos {
                x: x.div_euclid(REGION),
                z: z.div_euclid(REGION),
            };
            let Some(columns) = held.entry(region).or_insert_with(|| tops(region)) else {
                continue;
            };
            if let Some(y) = top_at(columns, [x, z])
                && (min..=max).contains(&y)
            {
                counts[(y - min) as usize] += 1;
            }
        }
    }
    counts
}

/// The top block of a column in its region's heights.
pub fn top_at(columns: &[i16], [x, z]: [i32; 2]) -> Option<i32> {
    let index = z.rem_euclid(REGION) * REGION + x.rem_euclid(REGION);
    let y = *columns.get(index as usize)?;
    (y != NO_TOP).then_some(i32::from(y))
}

/// The height a text typed into the field stands for; `None` if it is not a whole number.
fn entry(text: &str, (min, max): (i32, i32)) -> Option<i32> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Only a number too long for the type fails here.
    let value = text
        .parse::<i64>()
        .unwrap_or(if negative { i64::MIN } else { i64::MAX });
    Some(value.clamp(i64::from(min), i64::from(max)) as i32)
}

/// A height chosen but not yet shown by the map.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending {
    y: i32,
    since: f64,
}

/// Chooses `y` while the map shows `applied`; the rest begins anew when the value changes.
fn choose(pending: &mut Option<Pending>, y: i32, applied: i32, now: f64) {
    if y == applied {
        *pending = None;
    } else if pending.is_none_or(|p| p.y != y) {
        *pending = Some(Pending { y, since: now });
    }
}

/// Takes the height the map is to show: after a release, or when it has rested.
fn due(pending: &mut Option<Pending>, released: bool, now: f64) -> Option<i32> {
    let rested = pending.is_some_and(|p| released || now - p.since >= REST);
    if rested {
        pending.take().map(|p| p.y)
    } else {
        None
    }
}

/// A line of the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    /// The height cut.
    Cut,
    /// The top of the render box.
    Top,
    /// The bottom of the render box.
    Bottom,
}

impl Line {
    fn label(self) -> &'static str {
        match self {
            Line::Cut => "Hide above",
            Line::Top => "Box top",
            Line::Bottom => "Box bottom",
        }
    }
}

/// The line a press at `at` takes hold of, the lines being at `cut` and, with a box, at `boxed`
/// (top and bottom); all are places down the scale.
fn held_line(at: f32, cut: f32, boxed: Option<[f32; 2]>) -> Option<Line> {
    let distance = |y: f32| (at - y).abs();
    let nearest = boxed
        .into_iter()
        .flatten()
        .fold(distance(cut), |least, y| least.min(distance(y)));
    if nearest > REACH {
        return None;
    }
    let near = |y: f32| distance(y) <= nearest;
    if near(cut) && at <= cut {
        return Some(Line::Cut);
    }
    Some(
        match boxed.map(|[t, b]| (near(t), near(b), (t + b) / 2.0)) {
            Some((true, true, middle)) if at <= middle => Line::Top,
            Some((_, true, _)) => Line::Bottom,
            Some((true, false, _)) => Line::Top,
            _ => Line::Cut,
        },
    )
}

/// The heights a box line may have: top and bottom do not cross.
fn allowed(line: Line, held: &RenderBox, (min, max): (i32, i32)) -> (i32, i32) {
    match line {
        Line::Cut => (min, max),
        Line::Top => (held.bottom.y.max(min), max),
        Line::Bottom => (min, held.top.y.min(max)),
    }
}

/// The height of a box line.
fn slot(line: Line, held: &mut RenderBox) -> Option<&mut Height> {
    match line {
        Line::Cut => None,
        Line::Top => Some(&mut held.top),
        Line::Bottom => Some(&mut held.bottom),
    }
}

/// Sets a box line to `y` or as near as is allowed, as the user's choice.
fn set_line(line: Line, held: &mut RenderBox, y: i32, range: (i32, i32)) {
    let (min, max) = allowed(line, held, range);
    if let Some(slot) = slot(line, held) {
        *slot = Height {
            y: y.clamp(min, max),
            set: true,
        };
    }
}

/// The middles for fields that want to be at `wanted`: as near as they can be, at least
/// [`APART`] from each other and within `lo` to `hi`. Equal wishes keep their order.
fn apart(wanted: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by(|&a, &b| wanted[a].total_cmp(&wanted[b]));
    // With the gaps taken off, the places only may not decrease: neighbours that would are
    // merged into a run at their mean, which moves them the least.
    let mut runs: Vec<(f32, usize)> = Vec::new();
    for (i, &at) in order.iter().enumerate() {
        let mut run = (wanted[at] - i as f32 * APART, 1);
        while let Some(&(sum, n)) = runs.last()
            && sum / n as f32 >= run.0 / run.1 as f32
        {
            runs.pop();
            run = (run.0 + sum, run.1 + n);
        }
        runs.push(run);
    }
    let most = hi - APART * wanted.len().saturating_sub(1) as f32;
    let means = runs
        .into_iter()
        .flat_map(|(sum, n)| std::iter::repeat_n(sum / n as f32, n));
    let mut places = vec![0.0; wanted.len()];
    for (i, (&at, mean)) in order.iter().zip(means).enumerate() {
        places[at] = mean.min(most).max(lo) + i as f32 * APART;
    }
    places
}

/// The number field while it is edited.
struct Edit {
    line: Line,
    text: String,
    /// The height when editing began, and whether the user had set it.
    old: Height,
    /// Not yet shown.
    fresh: bool,
}

/// The pointer's button held on the scale.
struct Press {
    /// The line taken hold of; `None` for a press away from all.
    line: Option<Line>,
    at: Pos2,
    /// The pointer has left the place of the press.
    stirred: bool,
}

/// The state of the height scale and its fields.
#[derive(Default)]
pub struct Cut {
    pending: Option<Pending>,
    press: Option<Press>,
    edit: Option<Edit>,
}

impl Cut {
    /// Whether a field is being edited.
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Whether a height is waiting to be shown.
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Ends editing and waiting. A box height goes into `held`; returns the cut's height that
    /// was still to be shown.
    pub fn finish(&mut self, range: (i32, i32), held: Option<&mut RenderBox>) -> Option<i32> {
        self.press = None;
        let pending = self.pending.take().map(|p| p.y);
        self.commit(range, held, false).or(pending)
    }

    /// Ends editing, `escaped` or not; returns a height for the cut.
    fn commit(
        &mut self,
        range: (i32, i32),
        held: Option<&mut RenderBox>,
        escaped: bool,
    ) -> Option<i32> {
        let edit = self.edit.take()?;
        let typed = |range| entry(&edit.text, range).filter(|_| !escaped);
        if edit.line == Line::Cut {
            return Some(typed(range).unwrap_or(edit.old.y));
        }
        let held = held?;
        let limits = allowed(edit.line, held, range);
        match typed(limits).filter(|&y| y != edit.old.y) {
            Some(y) => set_line(edit.line, held, y, range),
            // Unchanged, so it goes on following the map if it did.
            None => {
                if let Some(slot) = slot(edit.line, held) {
                    *slot = edit.old;
                }
            }
        }
        None
    }

    /// The scale in `region`, for a map that shows the height `applied` and with the box `held`,
    /// whose heights it changes; returns the height the map is to show from now on.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        region: Rect,
        range: (i32, i32),
        mut applied: i32,
        counts: &[u32],
        mut held: Option<&mut RenderBox>,
        drawn: &mut Vec<String>,
    ) -> Option<i32> {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        let snap = |v: f32| (v * ppp).round() / ppp;
        let scale = Rect::from_min_max(
            pos2(snap(region.left()), snap(region.top() + END_ROOM)),
            pos2(
                snap(region.left() + SCALE_WIDTH),
                snap(region.bottom() - END_ROOM),
            ),
        );
        if scale.height() <= 0.0 {
            return None;
        }
        // Without a box its field has no place.
        if held.is_none() && self.edit.as_ref().is_some_and(|e| e.line != Line::Cut) {
            self.edit = None;
        }
        let mut apply = None;
        let line_at = |y: i32| scale.top() + place(y, range, scale.height());

        let grab = ui.interact(
            scale.expand2(vec2(GRAB, REACH)),
            egui::Id::unique("cut scale"),
            Sense::click_and_drag(),
        );
        let down = grab.is_pointer_button_down_on();
        let shown = self.pending.map_or(applied, |p| p.y);
        let boxed = held
            .as_deref()
            .map(|b| [line_at(b.top.y), line_at(b.bottom.y)]);
        let line_under = |at: Pos2| held_line(at.y, line_at(shown), boxed);
        if down
            && self.press.is_none()
            && let Some(at) = ctx.input(|i| i.pointer.press_origin())
        {
            let line = line_under(at);
            if line.is_some() && self.edit.is_some() {
                apply = self.commit(range, held.as_deref_mut(), false);
                applied = apply.unwrap_or(applied);
                self.pending = None;
            }
            self.press = Some(Press {
                line,
                at,
                stirred: false,
            });
        }
        let holding = self.press.as_ref().map(|p| p.line);
        let can_hold = match holding {
            Some(line) => line.is_some(),
            None => grab.hover_pos().and_then(line_under).is_some(),
        };
        if can_hold {
            ctx.set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let pointer = grab
            .interact_pointer_pos()
            .filter(|_| down || grab.drag_stopped());
        if let (Some(press), Some(at)) = (&mut self.press, pointer)
            && let Some(line) = press.line
        {
            press.stirred |= at != press.at;
            if press.stirred {
                let y = height_at(at.y - scale.top(), range, scale.height());
                match held.as_deref_mut() {
                    _ if line == Line::Cut => choose(&mut self.pending, y, applied, now),
                    Some(held) => {
                        set_line(line, held, y, range);
                        ctx.request_repaint();
                    }
                    None => {}
                }
            }
        }
        let released = !down && self.press.take().is_some_and(|p| p.line == Some(Line::Cut));

        let shown = self.pending.map_or(applied, |p| p.y);
        let painter = ui.painter();
        painter.rect_filled(scale, 0.0, theme::BACKGROUND);
        for bar in bars(counts, range.0, (scale.height() * ppp).round() as u32) {
            let colour = if bar.y <= shown {
                theme::QUIET
            } else {
                theme::LINE
            };
            let rect = Rect::from_min_max(
                pos2(scale.left(), scale.top() + bar.top / ppp),
                pos2(
                    scale.left() + bar.length * SCALE_WIDTH,
                    scale.top() + bar.bottom / ppp,
                ),
            );
            painter.rect_filled(rect, 0.0, colour);
        }
        let ends = [
            (
                range.1,
                scale.left_top() - vec2(0.0, 2.0),
                Align2::LEFT_BOTTOM,
            ),
            (
                range.0,
                scale.left_bottom() + vec2(0.0, 2.0),
                Align2::LEFT_TOP,
            ),
        ];
        for (y, at, align) in ends {
            painter.text(at, align, y, regular(13.0), theme::QUIET);
            drawn.push(y.to_string());
        }

        // Each line with its height, colour and thickness.
        let mut lines = vec![(Line::Cut, shown, theme::TEXT, 3.0)];
        if let Some(held) = held.as_deref() {
            lines.push((Line::Top, held.top.y, theme::ACCENT, 2.0));
            lines.push((Line::Bottom, held.bottom.y, theme::ACCENT, 2.0));
        }
        for &(_, y, colour, thick) in &lines {
            let line = Rect::from_min_max(
                pos2(scale.left() - 4.0, line_at(y) - thick / 2.0),
                pos2(scale.right() + 4.0, line_at(y) + thick / 2.0),
            );
            painter.rect_filled(line.expand(1.0), 0.0, theme::DARK);
            painter.rect_filled(line, 0.0, colour);
        }

        let half = FIELD.y / 2.0;
        let wanted: Vec<f32> = lines.iter().map(|l| line_at(l.1)).collect();
        let middles = apart(&wanted, scale.top() + half, scale.bottom() - half);
        let mut fields = Vec::new();
        for (&(line, y, colour, _), middle) in lines.iter().zip(middles) {
            let field = Rect::from_center_size(pos2(region.right() - FIELD.x / 2.0, middle), FIELD);
            let label: Pos2 = field.left_center() - vec2(8.0, 0.0);
            let painter = ui.painter();
            let text = painter.text(
                label,
                Align2::RIGHT_CENTER,
                line.label(),
                regular(14.0),
                theme::TEXT,
            );
            drawn.push(line.label().to_string());
            painter.line_segment(
                [
                    pos2(scale.right() + 4.0, line_at(y)),
                    pos2(text.left() - 4.0, middle),
                ],
                Stroke::new(1.0, colour),
            );
            painter.rect(
                field,
                3.0,
                theme::BACKGROUND,
                Stroke::new(1.0, theme::BORDER),
                StrokeKind::Inside,
            );
            fields.push((line, y, field));
        }
        // The edited one first, so that it is done with before a click opens another.
        let edited = self.edit.as_ref().map(|e| e.line);
        fields.sort_by_key(|f| Some(f.0) != edited);
        for (line, y, field) in fields {
            if let Some(value) = self.field(ui, line, field, range, y, held.as_deref_mut(), drawn) {
                apply = Some(value);
            }
        }

        if let Some(value) = due(&mut self.pending, released, now) {
            apply = Some(value);
        } else if let Some(pending) = self.pending {
            ctx.request_repaint_after_secs((REST - (now - pending.since)) as f32 + 0.01);
        }
        apply
    }

    /// The number of a line in its field, edited after a click; returns a height for the cut to
    /// show at once.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut egui::Ui,
        line: Line,
        field: Rect,
        range: (i32, i32),
        shown: i32,
        mut held: Option<&mut RenderBox>,
        drawn: &mut Vec<String>,
    ) -> Option<i32> {
        let ctx = ui.ctx().clone();
        let Some(edit) = self.edit.as_mut().filter(|e| e.line == line) else {
            ui.painter().text(
                field.center(),
                Align2::CENTER_CENTER,
                shown,
                semibold(14.0),
                theme::TEXT,
            );
            drawn.push(shown.to_string());
            let id = egui::Id::unique(("cut field", line.label()));
            let click = ui.interact(field, id, Sense::click());
            if click.hovered() {
                ctx.set_cursor_icon(CursorIcon::Text);
            }
            if !click.clicked() {
                return None;
            }
            // A field still being edited is done with first.
            let other = self.commit(range, held.as_deref_mut(), false);
            if other.is_some() {
                self.pending = None;
            }
            let set = held
                .and_then(|held| slot(line, held).map(|s| s.set))
                .unwrap_or(false);
            self.edit = Some(Edit {
                line,
                text: shown.to_string(),
                old: Height { y: shown, set },
                fresh: true,
            });
            ctx.request_repaint();
            return other;
        };

        let id = egui::Id::unique(("cut edit", line.label()));
        let now = ctx.input(|i| i.time);
        let step = ui.input_mut(|i| {
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            i32::from(up) - i32::from(down)
        });
        if step != 0 {
            let limits = held
                .as_deref()
                .map_or(range, |held| allowed(line, held, range));
            let from = entry(&edit.text, limits).unwrap_or(shown);
            let y = (from + step).clamp(limits.0, limits.1);
            edit.text = y.to_string();
            match held.as_deref_mut() {
                // While editing, the map's height is not at hand; an unchanged one is applied
                // anew.
                _ if line == Line::Cut => self.pending = Some(Pending { y, since: now }),
                Some(held) => {
                    set_line(line, held, y, range);
                    ctx.request_repaint();
                }
                None => {}
            }
        }
        let fresh = std::mem::take(&mut edit.fresh);
        if fresh {
            let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
            let all = CCursorRange::select_all_str(&edit.text);
            state.cursor.set_char_range(Some(all));
            state.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let response = ui.put(
            field.shrink(2.0),
            TextEdit::singleline(&mut edit.text)
                .id(id)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(semibold(14.0))
                .text_color(theme::TEXT)
                .align(Align2::CENTER_CENTER),
        );
        drawn.push(edit.text.clone());
        if fresh || (response.has_focus() && !response.lost_focus()) {
            return None;
        }
        let escaped = ctx.input(|i| i.key_pressed(Key::Escape));
        let value = self.commit(range, held, escaped);
        if line == Line::Cut {
            self.pending = None;
        }
        ctx.request_repaint();
        value
    }
}

/// The places the dimensions were left at, in blocks.
#[derive(Default)]
pub struct Places {
    end: [f64; 2],
    /// The last dimension other than the End, and where.
    outside: Option<(Dimension, [f64; 2])>,
}

impl Places {
    /// Leaves `from` at `centre` and returns where `to` is to be shown.
    pub fn go(&mut self, from: Dimension, centre: [f64; 2], to: Dimension) -> [f64; 2] {
        if from == Dimension::End {
            self.end = centre;
        } else {
            self.outside = Some((from, centre));
        }
        if to == Dimension::End {
            return self.end;
        }
        let Some((dim, at)) = self.outside else {
            return [0.0; 2];
        };
        // A block of the Nether stands for eight of the Overworld.
        let factor = match (dim, to) {
            (Dimension::Overworld, Dimension::Nether) => 0.125,
            (Dimension::Nether, Dimension::Overworld) => 8.0,
            _ => 1.0,
        };
        at.map(|v| v * factor)
    }
}

/// The dimension segments in `rect`; returns the one clicked.
pub fn segments(
    ui: &mut egui::Ui,
    rect: Rect,
    dims: &[Dimension],
    chosen: Dimension,
    drawn: &mut Vec<String>,
) -> Option<Dimension> {
    ui.painter().rect_filled(rect, 3.0, theme::BACKGROUND);
    let inner = rect.shrink(3.0);
    let width = inner.width() / dims.len() as f32;
    let mut clicked = None;
    for (i, &dim) in dims.iter().enumerate() {
        let segment = Rect::from_min_size(
            inner.min + vec2(i as f32 * width, 0.0),
            vec2(width, inner.height()),
        );
        let response = ui.interact(segment, egui::Id::unique(("segment", dim)), Sense::click());
        if response.hovered() && dim != chosen {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() && dim != chosen {
            clicked = Some(dim);
        }
        let font = if dim == chosen {
            ui.painter().rect_filled(segment, 2.0, theme::CHOSEN);
            semibold(14.0)
        } else {
            regular(14.0)
        };
        let name = match dim {
            Dimension::Overworld => "Overworld",
            Dimension::Nether => "Nether",
            Dimension::End => "End",
        };
        ui.painter().text(
            segment.center(),
            Align2::CENTER_CENTER,
            name,
            font,
            theme::TEXT,
        );
        drawn.push(name.to_string());
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVERWORLD: (i32, i32) = (-64, 319);

    #[test]
    fn the_ranges() {
        assert_eq!(range(Dimension::Overworld), OVERWORLD);
        assert_eq!(range(Dimension::Nether), (0, 127));
        assert_eq!(range(Dimension::End), (0, 255));
    }

    #[test]
    fn a_height_has_a_place_and_back() {
        for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            let range = range(dim);
            for height in [96.0, 307.0, 384.0, 871.5] {
                for y in range.0..=range.1 {
                    let at = place(y, range, height);
                    assert!(at > 0.0 && at < height);
                    assert_eq!(height_at(at, range, height), y);
                }
                assert_eq!(height_at(0.0, range, height), range.1);
                assert_eq!(height_at(height, range, height), range.0);
                assert_eq!(height_at(-8.0, range, height), range.1);
                assert_eq!(height_at(height + 8.0, range, height), range.0);
            }
        }
    }

    #[test]
    fn bars_take_the_root_of_the_share() {
        let got = bars(&[1, 0, 4], 10, 6);
        let bar = |top, bottom, y, length| Bar {
            top,
            bottom,
            y,
            length,
        };
        assert_eq!(got, [bar(0.0, 2.0, 12, 1.0), bar(4.0, 6.0, 10, 0.5)]);
        assert!(bars(&[0, 0], 0, 10).is_empty());
    }

    #[test]
    fn a_pixel_row_takes_the_largest_of_its_heights() {
        let got = bars(&[4, 1, 0, 16, 0, 0], 0, 3);
        let rows: Vec<_> = got.iter().map(|b| (b.top, b.y, b.length)).collect();
        // From the top: heights 5 and 4, then 3 and 2, then 1 and 0.
        assert_eq!(rows, [(1.0, 2, 1.0), (2.0, 0, 0.5)]);
        // Rows that share a height both show it.
        let got = bars(&[0, 9, 0], 0, 2);
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn counts_the_tops_in_view() {
        let mut columns = vec![NO_TOP; 512 * 512];
        columns[0] = 5;
        columns[1] = 5;
        columns[512] = 7;
        columns[513] = 400;
        let columns: Arc<[i16]> = columns.into();
        let mut asked = Vec::new();
        let counts = heights([-2, 0, 2, 2], OVERWORLD, |region| {
            asked.push(region.x);
            (region.x == 0).then(|| Arc::clone(&columns))
        });
        assert_eq!(asked, [-1, 0]);
        assert_eq!(counts[64 + 5], 2);
        assert_eq!(counts[64 + 7], 1);
        assert_eq!(counts.iter().sum::<u32>(), 3);
        // A wide view is sampled.
        let all: Arc<[i16]> = vec![0; 512 * 512].into();
        let counts = heights([0, 0, 4000, 4000], OVERWORLD, |_| Some(Arc::clone(&all)));
        assert_eq!(counts[64], 128 * 128);
    }

    #[test]
    fn a_height_rests_before_it_is_shown() {
        let mut pending = None;
        choose(&mut pending, 70, 319, 1.0);
        choose(&mut pending, 70, 319, 1.2);
        assert_eq!(due(&mut pending, false, 1.24), None);
        assert_eq!(due(&mut pending, false, 1.25), Some(70));
        assert_eq!(pending, None);
        choose(&mut pending, 71, 70, 2.0);
        choose(&mut pending, 72, 70, 2.2);
        assert_eq!(due(&mut pending, false, 2.3), None);
        assert_eq!(due(&mut pending, true, 2.3), Some(72));
        choose(&mut pending, 73, 72, 3.0);
        choose(&mut pending, 72, 72, 3.1);
        assert_eq!(due(&mut pending, true, 4.0), None);
    }

    #[test]
    fn the_field_takes_whole_numbers() {
        assert_eq!(entry("104", OVERWORLD), Some(104));
        assert_eq!(entry(" -12 ", OVERWORLD), Some(-12));
        assert_eq!(entry("1000", OVERWORLD), Some(319));
        assert_eq!(entry("-1000", OVERWORLD), Some(-64));
        assert_eq!(entry("99999999999999999999", OVERWORLD), Some(319));
        assert_eq!(entry("-99999999999999999999", OVERWORLD), Some(-64));
        for bad in ["", "-", "1.5", "12a", "+-1", "--1"] {
            assert_eq!(entry(bad, OVERWORLD), None, "{bad}");
        }
    }

    fn boxed(top: i32, bottom: i32) -> RenderBox {
        let mut held = RenderBox::new(crate::render_box::drawn([0, 0], [9, 9]));
        held.top.y = top;
        held.bottom.y = bottom;
        held
    }

    #[test]
    fn a_line_is_held_only_near_it() {
        let lines = Some([100.0, 200.0]);
        let at = |y| held_line(y, 50.0, lines);
        assert_eq!(at(40.0), Some(Line::Cut));
        assert_eq!(at(60.0), Some(Line::Cut));
        assert_eq!(at(61.0), None);
        assert_eq!(at(150.0), None);
        assert_eq!(at(91.0), Some(Line::Top));
        assert_eq!(at(209.0), Some(Line::Bottom));
        assert_eq!(held_line(61.0, 50.0, None), None);
        assert_eq!(held_line(55.0, 50.0, None), Some(Line::Cut));
        // The nearest wins.
        assert_eq!(held_line(56.0, 50.0, Some([60.0, 200.0])), Some(Line::Top));
        // Hide above and a box line at one place.
        let same = |y| held_line(y, 100.0, lines);
        assert_eq!(same(97.0), Some(Line::Cut));
        assert_eq!(same(103.0), Some(Line::Top));
        let low = |y| held_line(y, 200.0, lines);
        assert_eq!(low(197.0), Some(Line::Cut));
        assert_eq!(low(203.0), Some(Line::Bottom));
        // Top and bottom at one place.
        let flat = |y| held_line(y, 0.0, Some([80.0, 80.0]));
        assert_eq!(flat(77.0), Some(Line::Top));
        assert_eq!(flat(83.0), Some(Line::Bottom));
        // All three.
        let all = |y| held_line(y, 80.0, Some([80.0, 80.0]));
        assert_eq!(all(77.0), Some(Line::Cut));
        assert_eq!(all(83.0), Some(Line::Bottom));
    }

    #[test]
    fn box_heights_stop_at_each_other_and_at_the_range() {
        let mut held = boxed(100, 20);
        set_line(Line::Top, &mut held, -5, OVERWORLD);
        assert_eq!(held.top, Height { y: 20, set: true });
        assert!(!held.bottom.set);
        set_line(Line::Top, &mut held, 999, OVERWORLD);
        assert_eq!(held.top.y, 319);
        set_line(Line::Bottom, &mut held, 999, OVERWORLD);
        assert_eq!(held.bottom, Height { y: 319, set: true });
        set_line(Line::Bottom, &mut held, -999, OVERWORLD);
        assert_eq!(held.bottom.y, -64);
    }

    #[test]
    fn a_typed_box_height_goes_to_the_nearest_allowed() {
        let edit = |line, text: &str, old| Cut {
            edit: Some(Edit {
                line,
                text: text.to_string(),
                old: Height { y: old, set: false },
                fresh: false,
            }),
            ..Cut::default()
        };
        let mut held = boxed(100, 20);
        assert_eq!(
            edit(Line::Top, "5", 100).finish(OVERWORLD, Some(&mut held)),
            None
        );
        assert_eq!(held.top, Height { y: 20, set: true });
        // Unchanged or not a number: not the user's choice.
        for text in ["20", "x"] {
            let mut held = boxed(100, 20);
            edit(Line::Bottom, text, 20).finish(OVERWORLD, Some(&mut held));
            assert_eq!(held, boxed(100, 20), "{text}");
        }
        // Escape takes back what the arrows did.
        let mut held = boxed(101, 20);
        held.top.set = true;
        edit(Line::Top, "101", 100).commit(OVERWORLD, Some(&mut held), true);
        assert_eq!(held, boxed(100, 20));
        assert_eq!(
            edit(Line::Cut, "999", 70).finish(OVERWORLD, None),
            Some(319)
        );
    }

    #[test]
    fn fields_are_pushed_apart_the_least() {
        let got = |wanted: &[f32]| apart(wanted, 20.0, 400.0);
        assert_eq!(got(&[100.0]), [100.0]);
        assert_eq!(got(&[100.0, 200.0, 300.0]), [100.0, 200.0, 300.0]);
        assert_eq!(got(&[100.0, 100.0]), [81.0, 119.0]);
        // Equal places keep the order given.
        assert_eq!(got(&[100.0, 100.0, 100.0]), [62.0, 100.0, 138.0]);
        assert_eq!(got(&[200.0, 100.0, 110.0]), [200.0, 86.0, 124.0]);
        assert_eq!(got(&[20.0, 20.0, 25.0]), [20.0, 58.0, 96.0]);
        assert_eq!(got(&[400.0, 400.0, 390.0]), [362.0, 400.0, 324.0]);
        // One alone is held inside.
        assert_eq!(got(&[5.0]), [20.0]);
        assert_eq!(got(&[500.0]), [400.0]);
    }

    #[test]
    fn dimensions_keep_their_places() {
        use Dimension::{End, Nether, Overworld};
        let mut places = Places::default();
        assert_eq!(
            places.go(Overworld, [800.0, -100.0], Nether),
            [100.0, -12.5]
        );
        assert_eq!(places.go(Nether, [-20.0, 4.0], Overworld), [-160.0, 32.0]);
        assert_eq!(places.go(Overworld, [640.0, -8.0], End), [0.0, 0.0]);
        assert_eq!(places.go(End, [50.0, 60.0], Overworld), [640.0, -8.0]);
        assert_eq!(places.go(Overworld, [640.0, -8.0], End), [50.0, 60.0]);
        assert_eq!(places.go(End, [50.0, 60.0], Nether), [80.0, -1.0]);
        let mut from_end = Places::default();
        assert_eq!(from_end.go(End, [5.0, 5.0], Nether), [0.0, 0.0]);
    }
}
