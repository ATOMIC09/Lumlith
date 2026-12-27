//! The pin and the name above it.

use std::f32::consts::TAU;

use eframe::egui::{Align, Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use world::Dimension;

use super::{Pin, Pins};
use crate::fonts::regular;
use crate::text;
use crate::theme;

/// The radius of the pin's head and the height of its middle over the tip.
const HEAD: f32 = 9.0;
const RISE: f32 = 15.0;
/// The room around a name, left and right and above and below, and between it and its pin.
const SIDE: f32 = 6.0;
const PAD: f32 = 2.0;
const APART: f32 = 5.0;

/// The outline of a pin whose tip is at `tip`: two straight sides and the round head.
fn outline(tip: Pos2, head: f32, rise: f32) -> Vec<Pos2> {
    let middle = tip - vec2(0.0, rise);
    // Where the sides touch the head, as an angle from straight down.
    let touch = (head / rise).acos();
    const STEPS: usize = 20;
    let around = (0..=STEPS).map(|i| {
        let angle = touch + (TAU - 2.0 * touch) * i as f32 / STEPS as f32;
        middle + head * vec2(angle.sin(), angle.cos())
    });
    around.chain([tip]).collect()
}

/// The small pin before a place in the list, in the middle of `at`.
pub fn icon(painter: &Painter, at: Pos2, colour: Color32) {
    let tip = at + vec2(0.0, 6.5);
    let line = Stroke::new(1.4, colour);
    painter.add(Shape::closed_line(outline(tip, 4.8, 8.0), line));
    painter.circle_filled(tip - vec2(0.0, 8.0), 1.6, colour);
}

/// The room a pin takes.
fn shape(tip: Pos2) -> Rect {
    Rect::from_min_max(tip - vec2(HEAD, RISE + HEAD), tip + vec2(HEAD, 0.0))
}

/// For each name in turn, whether it lies clear of those before it that show.
fn clear_names(names: &[Rect]) -> Vec<bool> {
    let mut held: Vec<Rect> = Vec::new();
    let show = |&name: &Rect| {
        let free = !held.iter().any(|h| h.intersects(name));
        if free {
            held.push(name);
        }
        free
    };
    names.iter().map(show).collect()
}

impl Pins {
    /// Draws the pins of `pins` within `clip`, and the one that waits for its name; `place`
    /// gives where a point of the world is on the screen.
    pub fn paint(
        &mut self,
        dim: Dimension,
        pins: &[Pin],
        painter: &Painter,
        clip: Rect,
        place: impl Fn([f64; 3]) -> Pos2,
        drawn: &mut Vec<String>,
    ) {
        self.shown.clear();
        let painter = painter.with_clip_rect(clip);
        let renamed = self.naming.as_ref().and_then(|n| n.renames());
        let mut laid = Vec::new();
        for pin in pins {
            let tip = place(pin.tip());
            if !clip.expand(200.0).contains(tip) {
                continue;
            }
            self.pin(&painter, tip);
            let held = renamed.is_some_and(|n| pin.kind == super::Kind::Saved(n));
            let words = text::shown(&pin.name).into_owned();
            let galley = painter.layout_no_wrap(words, regular(13.0), theme::TEXT);
            let size = galley.size() + 2.0 * vec2(SIDE, PAD);
            let middle = tip - vec2(0.0, RISE + HEAD + APART + size.y / 2.0);
            let name = Rect::from_center_size(middle.round(), size);
            laid.push((pin, tip, (!held).then_some((name, galley))));
        }
        let names: Vec<Rect> = laid
            .iter()
            .filter_map(|l| l.2.as_ref().map(|n| n.0))
            .collect();
        let mut show = clear_names(&names).into_iter();
        for (pin, tip, name) in laid {
            let name = name.filter(|_| show.next().unwrap_or(false));
            let rect = name.map(|(rect, galley)| {
                painter.rect_filled(rect, 3.0, theme::BAR);
                let at = pos2(rect.center().x, rect.center().y);
                text::galley(&painter, at, Align::Center, galley, theme::TEXT);
                drawn.push(pin.name.clone());
                rect
            });
            self.shown.push((pin.kind, shape(tip), rect));
        }
        if let Some(naming) = &mut self.naming {
            naming.tip = None;
            if naming.dim == dim {
                let tip = place(naming.tip());
                naming.tip = Some(tip);
                if naming.renames().is_none() {
                    self.pin(&painter, tip);
                }
            }
        }
    }

    fn pin(&self, painter: &Painter, tip: Pos2) {
        painter.add(Shape::convex_polygon(
            outline(tip, HEAD, RISE),
            Color32::WHITE,
            Stroke::new(1.5, theme::DARK),
        ));
        painter.circle_filled(tip - vec2(0.0, RISE), 3.2, theme::DARK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_over_an_earlier_one_is_left_out() {
        let at = |x| Rect::from_min_size(pos2(x, 0.0), vec2(40.0, 16.0));
        // The third lies only over the second, which does not show.
        assert_eq!(
            clear_names(&[at(0.0), at(30.0), at(60.0)]),
            [true, false, true]
        );
    }

    #[test]
    fn a_pin_stands_on_its_tip() {
        let tip = pos2(100.0, 100.0);
        let bounds = Rect::from_points(&outline(tip, HEAD, RISE));
        assert!((bounds.max.y - 100.0).abs() < 1e-3);
        assert!(shape(tip).expand(0.1).contains_rect(bounds));
    }
}
