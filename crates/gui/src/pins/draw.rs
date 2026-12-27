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

/// The head of a pin, which no other pin's name may cover.
fn head(tip: Pos2) -> Rect {
    Rect::from_center_size(tip - vec2(0.0, RISE), vec2(2.0 * HEAD, 2.0 * HEAD))
}

/// Which names show, of pins with these heads and names: each in turn that lies clear of the
/// other heads and of the names before it that show. That of the pin `top` shows whatever it
/// covers, and the others give way to it.
fn clear_names(pins: &[(Rect, Option<Rect>)], top: Option<usize>) -> Vec<bool> {
    let mut held: Vec<Rect> = top.and_then(|t| pins[t].1).into_iter().collect();
    let mut show = vec![false; pins.len()];
    for (i, &(_, name)) in pins.iter().enumerate() {
        let Some(name) = name else {
            continue;
        };
        if top == Some(i) {
            show[i] = true;
            continue;
        }
        let mut others = pins.iter().enumerate().filter(|p| p.0 != i);
        show[i] =
            !held.iter().any(|h| h.intersects(name)) && !others.any(|(_, p)| p.0.intersects(name));
        if show[i] {
            held.push(name);
        }
    }
    show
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
        // Of the pins as they were drawn last, the one the pointer is on.
        let pointer = painter.ctx().input(|i| i.pointer.latest_pos());
        let pointed = pointer
            .filter(|&p| clip.contains(p))
            .and_then(|p| self.hit(p));
        self.shown.clear();
        let painter = painter.with_clip_rect(clip);
        let renamed = self.naming.as_ref().and_then(|n| n.renames());
        let mut laid = Vec::new();
        for pin in pins {
            let tip = place(pin.tip());
            if !clip.expand(200.0).contains(tip) {
                continue;
            }
            let held = renamed.is_some_and(|n| pin.kind == super::Kind::Saved(n));
            let words = text::shown(&pin.name).into_owned();
            let galley = painter.layout_no_wrap(words, regular(13.0), theme::TEXT);
            let size = galley.size() + 2.0 * vec2(SIDE, PAD);
            let middle = tip - vec2(0.0, RISE + HEAD + APART + size.y / 2.0);
            let name = Rect::from_center_size(middle.round(), size);
            laid.push((pin, tip, (!held).then_some((name, galley))));
        }
        // All pins under all names.
        for &(_, tip, _) in &laid {
            self.pin(&painter, tip);
        }
        let rooms: Vec<_> = laid
            .iter()
            .map(|l| (head(l.1), l.2.as_ref().map(|n| n.0)))
            .collect();
        let top = pointed.and_then(|kind| laid.iter().position(|l| l.0.kind == kind));
        let show = clear_names(&rooms, top);
        let mut laid: Vec<_> = laid.into_iter().zip(show).collect();
        // The pointed one is drawn last, so that it lies on top.
        if let Some(top) = top {
            let pointed = laid.remove(top);
            laid.push(pointed);
        }
        for ((pin, tip, name), show) in laid {
            let rect = name.filter(|_| show).map(|(rect, galley)| {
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

    /// Paints as [`Pins::paint`] does, for a picture: what is on screen stays as it is.
    pub fn paint_aside(
        &mut self,
        dim: Dimension,
        pins: &[Pin],
        painter: &Painter,
        clip: Rect,
        place: impl Fn([f64; 3]) -> Pos2,
    ) {
        let shown = self.shown.clone();
        self.paint(dim, pins, painter, clip, place, &mut Vec::new());
        self.shown = shown;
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

    fn at(x: f32) -> Rect {
        Rect::from_min_size(pos2(x, 0.0), vec2(40.0, 16.0))
    }

    #[test]
    fn a_name_over_an_earlier_one_is_left_out() {
        let far = head(pos2(0.0, 500.0));
        let names = [at(0.0), at(30.0), at(60.0)].map(|n| (far, Some(n)));
        // The third lies only over the second, which does not show.
        assert_eq!(clear_names(&names, None), [true, false, true]);
        assert_eq!(clear_names(&names, Some(1)), [false, true, false]);
    }

    #[test]
    fn a_name_over_another_head_is_left_out_unless_pointed_at() {
        let own = pos2(20.0, 45.0);
        let other = pos2(30.0, 25.0);
        let pins = [(head(own), Some(at(0.0))), (head(other), None)];
        assert_eq!(clear_names(&pins, None), [false, false]);
        assert_eq!(clear_names(&pins, Some(0)), [true, false]);
        // Its own head does not count.
        assert_eq!(clear_names(&[(head(other), Some(at(0.0)))], None), [true]);
    }

    #[test]
    fn a_pin_stands_on_its_tip() {
        let tip = pos2(100.0, 100.0);
        let bounds = Rect::from_points(&outline(tip, HEAD, RISE));
        assert!((bounds.max.y - 100.0).abs() < 1e-3);
        assert!(shape(tip).expand(0.1).contains_rect(bounds));
    }
}
