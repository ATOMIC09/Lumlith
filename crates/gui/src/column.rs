//! The side column of an opened world: the dimension and the height scale.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Align2, CursorIcon, Key, Pos2, Rect, Sense, Stroke, pos2, vec2};
use map::MapLevel;
use project::NO_TOP;
use world::{Dimension, RegionPos};

use crate::box_view;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::map_screen::wheel_levels;
use crate::number_field;
use crate::render_box::{Height, RenderBox};
use crate::{pixels, text, theme};

mod handles;
mod notes;

/// Seconds a height has to rest before the map changes.
const REST: f64 = 0.25;
/// Seconds after a notch of the wheel or an arrow key in which the height still counts as being
/// changed.
const SETTLE: f64 = 0.3;
/// Seconds after the last use of the scale in which the blocks of the view stay in memory.
const KEEP: f64 = 60.0;
/// Width of the scale.
const SCALE_WIDTH: f32 = 120.0;
/// Room beside the scale that also takes hold of a line.
const GRAB: f32 = 8.0;
/// Points from a line that still take hold of it.
const REACH: f32 = 10.0;
/// The least points between the middles of two fields.
const APART: f32 = 38.0;
/// Room above and below the scale for the numbers at its ends.
pub const END_ROOM: f32 = 22.0;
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

/// The top of the `k`th of `n` heights, counted from the highest, on a scale of `pixels` rows.
fn edge(k: usize, n: usize, pixels: u32) -> f32 {
    (k as f64 * f64::from(pixels) / n as f64).round() as f32
}

/// The heights, counted from the highest, that touch the pixel `row` where `n` of them share
/// fewer than `n` rows: the first and the one after the last.
fn row_heights(row: u32, n: usize, pixels: u32) -> (usize, usize) {
    let (p, n, pixels) = (u64::from(row), n as u64, u64::from(pixels));
    let end = ((p + 1) * n).div_ceil(pixels);
    ((p * n / pixels) as usize, end as usize)
}

/// The bars of a scale `pixels` high, from the columns counted at each height from `min` on.
fn bars(counts: &[u32], min: i32, pixels: u32) -> Vec<Bar> {
    let most = counts.iter().copied().max().unwrap_or(0);
    let n = counts.len();
    if most == 0 || pixels == 0 {
        return Vec::new();
    }
    let length = |c: u32| (f64::from(c) / f64::from(most)).sqrt() as f32;
    let top_index = counts.len() - 1;
    if pixels as usize >= n {
        return (0..n)
            .map(|k| {
                let index = top_index - k;
                Bar {
                    top: edge(k, n, pixels),
                    bottom: edge(k + 1, n, pixels),
                    y: min + index as i32,
                    length: length(counts[index]),
                }
            })
            .filter(|b| b.length > 0.0)
            .collect();
    }
    (0..pixels)
        .map(|p| {
            let (first, end) = row_heights(p, n, pixels);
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

/// The lines the wheel's events move the scale by, with what is left over in `sum`; up is
/// positive, and with Shift a notch is ten.
fn notches(sum: &mut f64, events: &[egui::Event], shift: bool) -> i32 {
    let mut steps = 0;
    for event in events {
        let egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } = event
        else {
            continue;
        };
        let shift = shift || modifiers.shift;
        // Some systems turn a wheel with Shift to the side.
        let turned = if shift && delta.y == 0.0 {
            delta.x
        } else {
            delta.y
        };
        let whole = wheel_levels(
            sum,
            &[egui::Event::MouseWheel {
                unit: *unit,
                delta: vec2(0.0, turned),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: *modifiers,
            }],
        );
        steps += whole * if shift { 10 } else { 1 };
    }
    steps
}

/// How long the blocks of the view are still to be kept after the scale was used.
#[derive(Default)]
pub struct Keep {
    used: Option<f64>,
}

impl Keep {
    /// Notes a use.
    pub fn used(&mut self, now: f64) {
        self.used = Some(now);
    }

    /// The seconds left, if any; after the time the use is forgotten.
    pub fn left(&mut self, now: f64) -> Option<f64> {
        let left = self.used.map(|at| KEEP - (now - at)).filter(|&l| l > 0.0);
        if left.is_none() {
            self.used = None;
        }
        left
    }

    /// Whether the scale has been used lately.
    pub fn active(&self) -> bool {
        self.used.is_some()
    }

    /// Gives the blocks up; true when they were kept.
    pub fn drop_all(&mut self) -> bool {
        self.used.take().is_some()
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

    /// How thick the line is, in points.
    fn thick(self) -> f32 {
        match self {
            Line::Cut => 3.0,
            Line::Top | Line::Bottom => 2.0,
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

/// The line of a height at `at` on the scale, `thick` points wide on whole pixels.
fn line_rect(ppp: f32, scale: Rect, at: f32, thick: f32) -> Rect {
    let thick = pixels::width(ppp, thick);
    let top = pixels::edge(ppp, at - thick / 2.0);
    Rect::from_min_max(
        pos2(scale.left() - 4.0, top),
        pos2(scale.right() + 4.0, top + thick),
    )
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
    /// The wheel's movement that has not yet made a notch.
    wheel: f64,
    /// When the wheel or an arrow key last changed "Hide above".
    nudged: Option<f64>,
    changing: bool,
    used: bool,
    until_release: bool,
}

impl Cut {
    /// Whether "Hide above" is being changed right now: its line held and moved, an arrow key
    /// held, or the wheel or a key used a moment ago.
    pub fn changing(&self) -> bool {
        self.changing
    }

    /// Whether the last frame used the scale: the pointer over it, or "Hide above" held or
    /// its field focused.
    pub fn used(&self) -> bool {
        self.used
    }

    /// Forgets what the pointer was doing, for a screen that leaves the scale.
    pub fn rest(&mut self) {
        self.nudged = None;
        self.changing = false;
        self.used = false;
    }

    /// Whether a field is being edited.
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// The height the pointer or the arrows chose and that is not yet shown.
    pub fn pending(&self) -> Option<i32> {
        self.pending.map(|p| p.y)
    }

    /// Whether a height is waiting to be shown.
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Whether the cut's line is being dragged.
    pub fn dragging(&self) -> bool {
        let cut = |p: &Press| p.line == Some(Line::Cut) && p.stirred;
        self.press.as_ref().is_some_and(cut)
    }

    /// For the next [`Cut::ui`] only: a dragged height is taken at the release, however long it
    /// rests before.
    pub fn wait_for_release(&mut self) {
        self.until_release = true;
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
    /// whose heights it changes; returns the height the map is to show from now on. A map that
    /// `follows` is told each new height at once, others after a rest or the release.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        region: Rect,
        range: (i32, i32),
        mut applied: i32,
        counts: &[u32],
        mut held: Option<&mut RenderBox>,
        follows: bool,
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
            self.rest();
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
            // Not in the order of Tab: each line's field stands for it.
            Sense::CLICK | Sense::DRAG,
        );
        let down = grab.is_pointer_button_down_on();
        let shown = self.pending.map_or(applied, |p| p.y);
        let boxed = held
            .as_deref()
            .map(|b| [line_at(b.top.y), line_at(b.bottom.y)]);
        let line_under = |at: Pos2| handles::held_at(at, ppp, scale, line_at(shown), boxed);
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

        let over = grab.contains_pointer();
        let (turned, pointer_at) = ctx.input(|i| {
            let turned = if over {
                notches(&mut self.wheel, &i.events, i.modifiers.shift)
            } else {
                0
            };
            (turned, i.pointer.hover_pos())
        });
        if turned != 0
            && self.press.is_none()
            && let Some(at) = pointer_at
        {
            if self.edit.is_some() {
                apply = self.commit(range, held.as_deref_mut(), false);
                applied = apply.unwrap_or(applied);
                self.pending = None;
            }
            let shown = self.pending.map_or(applied, |p| p.y);
            let boxed = held
                .as_deref()
                .map(|b| [line_at(b.top.y), line_at(b.bottom.y)]);
            let line = handles::held_at(at, ppp, scale, line_at(shown), boxed).unwrap_or(Line::Cut);
            match held.as_deref_mut() {
                Some(held) if line != Line::Cut => {
                    let y = slot(line, held).map_or(0, |s| s.y);
                    set_line(line, held, y.saturating_add(turned), range);
                }
                _ => {
                    let y = shown.saturating_add(turned).clamp(range.0, range.1);
                    choose(&mut self.pending, y, applied, now);
                    self.nudged = Some(now);
                }
            }
            ctx.request_repaint();
        }

        let shown = self.pending.map_or(applied, |p| p.y);
        let painter = ui.painter();
        painter.rect_filled(scale, 0.0, theme::BACKGROUND);
        let rows = (scale.height() * ppp).round() as u32;
        // The pointer while no button is held.
        let resting = ctx.input(|i| i.pointer.hover_pos().filter(|_| !i.pointer.any_down()));
        // The pixel row of the bar a hint is about, and the hint.
        let boxed = held
            .as_deref()
            .map(|b| [line_at(b.top.y), line_at(b.bottom.y)]);
        let on_bar = resting
            .filter(|&at| over && scale.contains(at))
            .filter(|&at| handles::held_at(at, ppp, scale, line_at(shown), boxed).is_none())
            .and_then(|at| {
                let row = (((at.y - scale.top()) * ppp).floor().max(0.0) as u32).min(rows - 1);
                let index = notes::pointed(counts, rows, row)?;
                let total = counts.iter().map(|&c| u64::from(c)).sum();
                let says = notes::share(range.0 + index as i32, counts[index], total)?;
                Some((row as f32, at, says))
            });
        for bar in bars(counts, range.0, rows) {
            let under = on_bar
                .as_ref()
                .is_some_and(|h| (bar.top..bar.bottom).contains(&h.0));
            let colour = if under {
                theme::TEXT
            } else if bar.y <= shown {
                theme::QUIET
            } else {
                theme::LINE
            };
            let mut right = scale.left() + bar.length * SCALE_WIDTH;
            if under {
                right = pixels::edge(ppp, right);
            }
            let rect = Rect::from_min_max(
                pos2(scale.left(), scale.top() + bar.top / ppp),
                pos2(right, scale.top() + bar.bottom / ppp),
            );
            painter.rect_filled(rect, 0.0, colour);
        }
        // Clear of a handle at that end.
        let beside = box_view::HANDLE / 2.0 + 4.0;
        let ends = [
            (
                range.1,
                scale.left_top() + vec2(beside, -2.0),
                Align2::LEFT_BOTTOM,
            ),
            (
                range.0,
                scale.left_bottom() + vec2(beside, 2.0),
                Align2::LEFT_TOP,
            ),
        ];
        for (y, at, align) in ends {
            painter.text(at, align, y, regular(13.0), theme::QUIET);
            drawn.push(y.to_string());
        }

        // Each line with its height and colour.
        let mut lines = vec![(Line::Cut, shown, theme::TEXT)];
        if let Some(held) = held.as_deref() {
            lines.push((Line::Top, held.top.y, theme::ACCENT));
            lines.push((Line::Bottom, held.bottom.y, theme::ACCENT));
        }
        for &(line, y, colour) in &lines {
            let line = line_rect(ppp, scale, line_at(y), line.thick());
            painter.rect_filled(line.expand(pixels::width(ppp, 1.0)), 0.0, theme::DARK);
            painter.rect_filled(line, 0.0, colour);
        }

        let half = FIELD.y / 2.0;
        let wanted: Vec<f32> = lines.iter().map(|l| line_at(l.1)).collect();
        let middles = apart(&wanted, scale.top() + half, scale.bottom() - half);
        let handles: Vec<(Line, Rect, _)> = lines
            .iter()
            .map(|&(line, y, colour)| {
                let rect = handles::handle_rect(ppp, scale, line, line_at(y));
                (line, rect, colour)
            })
            .collect();
        let mut fields = Vec::new();
        // The label of "Hide above" and its field.
        let mut cut_at = None;
        for (&(line, y, colour), middle) in lines.iter().zip(middles) {
            let field = Rect::from_center_size(pos2(region.right() - FIELD.x / 2.0, middle), FIELD);
            let label: Pos2 = field.left_center() - vec2(8.0, 0.0);
            let painter = ui.painter();
            let text = text::line(
                painter,
                label,
                Align::Max,
                line.label(),
                regular(14.0),
                theme::TEXT,
            );
            drawn.push(line.label().to_string());
            if line == Line::Cut {
                cut_at = Some((text, field));
            }
            // Where a handle of the box covers the end of the line, it starts outside it.
            let from = handles
                .iter()
                .filter(|h| h.0 != Line::Cut && h.1.y_range().contains(line_at(y)))
                .fold(scale.right() + 4.0, |from, h| from.max(h.1.right()));
            painter.line_segment(
                [pos2(from, line_at(y)), pos2(text.left() - 4.0, middle)],
                Stroke::new(pixels::width(ppp, 1.0), colour),
            );
            number_field::frame(painter, field);
            fields.push((line, y, field));
        }
        if let Some((label, field)) = cut_at
            && held.is_none()
            && shown >= range.1
        {
            notes::texts(
                ui.painter(),
                scale,
                label.left(),
                field,
                range,
                counts,
                drawn,
            );
        }
        // What a hint leaves free.
        let keep = cut_at.map(|(label, field)| [label, field]);
        if let Some((_, at, says)) = on_bar {
            notes::hint(&ctx, at, region.right(), keep, &says, drawn);
        }
        let holds = self.press.as_ref().is_some_and(|p| p.line.is_some());
        if let Some(at) = ctx.input(|i| i.pointer.hover_pos())
            && !holds
        {
            let boxed = held
                .as_deref()
                .map(|b| [line_at(b.top.y), line_at(b.bottom.y)]);
            let line = handles::held_at(at, ppp, scale, line_at(shown), boxed);
            let on_line = over && line == Some(Line::Cut);
            let on_label = cut_at.is_some_and(|(label, _)| ui.rect_contains_pointer(label));
            if on_line || on_label {
                notes::hint(&ctx, at, region.right(), keep, notes::CUT_HINT, drawn);
            }
        }
        // Over all the lines.
        for &(_, rect, colour) in &handles {
            box_view::handle(ui.painter(), rect.center(), colour);
        }
        // The edited one first, so that it is done with before a click opens another.
        let edited = self.edit.as_ref().map(|e| e.line);
        fields.sort_by_key(|f| Some(f.0) != edited);
        for (line, y, field) in fields {
            let mark = line_rect(ppp, scale, line_at(y), line.thick());
            let rects = [field, mark];
            if let Some(value) = self.field(ui, line, rects, range, y, held.as_deref_mut(), drawn) {
                apply = Some(value);
            }
            let edited = self.edit.as_ref().is_some_and(|e| e.line == line);
            if line != Line::Cut || edited || y >= range.1 {
                continue;
            }
            let had_focus = ctx.memory(|m| m.has_focus(handles::cross_id()));
            if handles::cross(ui, field, drawn) {
                // As if the highest height had been typed; a field of the box is done with.
                self.commit(range, held.as_deref_mut(), false);
                self.pending = None;
                apply = Some(range.1);
                // The "x" goes away; the keyboard stays beside it.
                if had_focus {
                    let number = egui::Id::unique(("cut field", line.label()));
                    ctx.memory_mut(|m| m.request_focus(number));
                }
                ctx.request_repaint();
            }
        }

        let focused = ctx.memory(|m| {
            let label = Line::Cut.label();
            m.has_focus(egui::Id::unique(("cut field", label)))
                || m.has_focus(egui::Id::unique(("cut edit", label)))
                || m.has_focus(handles::cross_id())
        });
        let arrow = focused
            && ctx.input(|i| i.key_down(Key::ArrowUp) || i.key_down(Key::ArrowDown))
            && self.nudged.is_some();
        let pressed = self.press.as_ref();
        let dragged = pressed.is_some_and(|p| p.line == Some(Line::Cut) && p.stirred);
        let recent = self.nudged.is_some_and(|at| now - at < SETTLE);
        if !recent && !arrow {
            self.nudged = None;
        }
        self.changing = follows && (dragged || recent || arrow);
        self.used = over || pressed.is_some_and(|p| p.line == Some(Line::Cut)) || focused;
        if self.changing && !dragged {
            // To notice when it is over.
            ctx.request_repaint_after_secs(SETTLE as f32);
        }

        let held = std::mem::take(&mut self.until_release) && self.dragging();
        if !held && let Some(value) = due(&mut self.pending, released || follows, now) {
            apply = Some(value);
        } else if let Some(pending) = self.pending.filter(|_| !held) {
            ctx.request_repaint_after_secs((REST - (now - pending.since)) as f32 + 0.01);
        }
        apply
    }

    /// Takes the height `y` the arrows chose for a line.
    fn nudge(
        &mut self,
        ctx: &egui::Context,
        line: Line,
        y: i32,
        range: (i32, i32),
        held: Option<&mut RenderBox>,
    ) {
        match held {
            // While editing, the map's height is not at hand; an unchanged one is applied anew.
            _ if line == Line::Cut => {
                let since = ctx.input(|i| i.time);
                self.pending = Some(Pending { y, since });
                self.nudged = Some(since);
            }
            Some(held) => set_line(line, held, y, range),
            None => {}
        }
        ctx.request_repaint();
    }

    /// The number of a line in its `field`, edited after a click; `mark` is the line's place on
    /// the scale. Returns a height for the cut to show at once.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut egui::Ui,
        line: Line,
        [field, mark]: [Rect; 2],
        range: (i32, i32),
        shown: i32,
        mut held: Option<&mut RenderBox>,
        drawn: &mut Vec<String>,
    ) -> Option<i32> {
        let ctx = ui.ctx().clone();
        let shown_id = egui::Id::unique(("cut field", line.label()));
        let Some(edit) = self.edit.as_mut().filter(|e| e.line == line) else {
            focus::stop_with(&ctx, Region::Side, shown_id, field, mark);
            let step = focus::arrows(ui, shown_id, focus::UPWARD);
            if step.0 != 0 {
                let limits = held
                    .as_deref()
                    .map_or(range, |held| allowed(line, held, range));
                let y = focus::stepped(shown, step, [1, 10], limits);
                self.nudge(&ctx, line, y, range, held.as_deref_mut());
            }
            let room = if line == Line::Cut && shown < range.1 {
                handles::left_of_cross(field)
            } else {
                field
            };
            if !number_field::shown(ui, shown_id, room, shown.to_string(), drawn) {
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
        focus::stop_with(&ctx, Region::Side, id, field, mark);
        let step = focus::arrows(ui, id, focus::UPWARD);
        let fresh = std::mem::take(&mut edit.fresh);
        if step.0 != 0 {
            let limits = held
                .as_deref()
                .map_or(range, |held| allowed(line, held, range));
            let from = entry(&edit.text, limits).unwrap_or(shown);
            let y = focus::stepped(from, step, [1, 10], limits);
            edit.text = y.to_string();
            self.nudge(&ctx, line, y, range, held.as_deref_mut());
        }
        let edit = self.edit.as_mut()?;
        let escaped =
            number_field::edited(ui, [id, shown_id], field, &mut edit.text, fresh, drawn)?;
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
    /// The zoom and the middle each dimension's map first showed.
    homes: HashMap<Dimension, (MapLevel, [f64; 2])>,
}

impl Places {
    /// Where the map of `dim` opened, which is `now` if it has not yet.
    pub fn home(&mut self, dim: Dimension, now: (MapLevel, [f64; 2])) -> (MapLevel, [f64; 2]) {
        *self.homes.entry(dim).or_insert(now)
    }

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
    let id = |i: usize| egui::Id::unique(("segment", dims[i]));
    for (i, &dim) in dims.iter().enumerate() {
        let segment = Rect::from_min_size(
            inner.min + vec2(i as f32 * width, 0.0),
            vec2(width, inner.height()),
        );
        let response = ui.interact(segment, id(i), Sense::click());
        focus::stop(ui.ctx(), Region::Side, response.id, segment);
        let step = focus::arrows(ui, response.id, focus::ACROSS);
        let last = dims.len() as i32 - 1;
        let to = focus::stepped(i as i32, step, [1, 1], (0, last)) as usize;
        if to != i {
            ui.memory_mut(|m| m.request_focus(id(to)));
            clicked = Some(dims[to]).filter(|&d| d != chosen);
        }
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
        text::line(
            ui.painter(),
            segment.center(),
            Align::Center,
            name,
            font,
            theme::TEXT,
        );
        drawn.push(name.to_string());
    }
    clicked
}

#[cfg(test)]
mod tests;
