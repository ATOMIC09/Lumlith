//! W A S D slide the map and the isometric view while they are held.

use std::collections::HashSet;

use eframe::egui::{self, Event, Key};

use crate::fly::{FASTER, MOST_STEP};
use crate::view::MapView;
use crate::view_keys;

/// The share of the longer side of the view that it slides in a second.
const SPEED: f64 = 0.6;

/// The keys held that slide a view, by their places on the keyboard.
#[derive(Debug, Default)]
pub struct Slide {
    held: HashSet<Key>,
}

impl Slide {
    /// Lets go of all keys: each has to be pressed again to count.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Takes the presses and releases of a frame; while `stopped` no key is held.
    fn follow(&mut self, events: &[Event], stopped: bool) {
        for event in events {
            match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                } => {
                    let key = view_keys::place(*key, *physical_key);
                    if !pressed {
                        self.held.remove(&key);
                    // A repeat is of a key that was let go of here, by a field or another tab.
                    } else if matches!(key, Key::W | Key::A | Key::S | Key::D)
                        && !repeat
                        && !modifiers.alt
                    {
                        self.held.insert(key);
                    }
                }
                Event::WindowFocused(false) => self.held.clear(),
                _ => {}
            }
        }
        if stopped {
            self.held.clear();
        }
    }

    /// Slides `view` by the keys held in this frame, within `bounds` as a drag is, and repaints
    /// while one is held; while `stopped` nothing moves.
    pub fn run(
        &mut self,
        ctx: &egui::Context,
        view: &mut MapView,
        bounds: [i32; 4],
        stopped: bool,
    ) {
        let (ctrl, seconds) = ctx.input(|i| {
            self.follow(&i.events, stopped);
            (i.focused && i.modifiers.ctrl, f64::from(i.stable_dt))
        });
        if self.held.is_empty() {
            return;
        }
        let by = travel(&self.held, ctrl, view.size(), seconds);
        // A drag ends a zoom's glide, so opposite keys must not make one.
        if by != [0.0; 2] {
            view.halt(ctx.input(|i| i.time));
            view.drag(by);
            view.keep_near(bounds);
        }
        ctx.request_repaint();
    }
}

/// How far the held keys move the picture of a view of `size` physical pixels in `seconds` of a
/// frame, as a drag of the pointer would: W shows what is above, so the picture moves down.
fn travel(held: &HashSet<Key>, ctrl: bool, size: [u32; 2], seconds: f64) -> [f32; 2] {
    let axis =
        |plus, minus| f64::from(i8::from(held.contains(&plus)) - i8::from(held.contains(&minus)));
    let way = [axis(Key::A, Key::D), axis(Key::W, Key::S)];
    // Two keys are not faster than one.
    let length = way[0].hypot(way[1]).max(1.0);
    let faster = if ctrl { FASTER } else { 1.0 };
    let side = f64::from(size[0].max(size[1]));
    let distance = SPEED * side * faster * seconds.min(MOST_STEP);
    way.map(|w| (w / length * distance) as f32)
}

#[cfg(test)]
mod tests {
    use eframe::egui::Modifiers;
    use map::MapLevel;

    use super::*;

    const SIZE: [u32; 2] = [1000, 700];

    fn key(key: Key, physical_key: Option<Key>, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn press(k: Key) -> Event {
        key(k, None, true)
    }

    fn moved(keys: &[Key], ctrl: bool, seconds: f64) -> [f32; 2] {
        let mut slide = Slide::default();
        let events: Vec<Event> = keys.iter().map(|&k| press(k)).collect();
        slide.follow(&events, false);
        travel(&slide.held, ctrl, SIZE, seconds)
    }

    #[test]
    fn each_key_shows_what_lies_that_way() {
        // 0.6 of the longer side, for a twentieth of a second.
        assert_eq!(moved(&[Key::W], false, 0.05), [0.0, 30.0]);
        assert_eq!(moved(&[Key::S], false, 0.05), [0.0, -30.0]);
        assert_eq!(moved(&[Key::A], false, 0.05), [30.0, 0.0]);
        assert_eq!(moved(&[Key::D], false, 0.05), [-30.0, 0.0]);
    }

    #[test]
    fn two_keys_are_not_faster_and_opposite_ones_cancel() {
        let [x, y] = moved(&[Key::W, Key::A], false, 0.05);
        assert!(x > 0.0 && x == y);
        assert!((x.hypot(y) - 30.0).abs() < 1e-4);
        assert_eq!(moved(&[Key::W, Key::S], false, 0.05), [0.0; 2]);
        assert_eq!(moved(&[Key::A, Key::D], false, 0.05), [0.0; 2]);
        assert_eq!(moved(&[Key::W, Key::A, Key::D], false, 0.05), [0.0, 30.0]);
    }

    #[test]
    fn ctrl_is_faster_and_a_long_frame_is_capped() {
        assert_eq!(moved(&[Key::W], true, 0.05), [0.0, 150.0]);
        assert_eq!(
            moved(&[Key::W], false, 3.0),
            moved(&[Key::W], false, MOST_STEP)
        );
    }

    #[test]
    fn nothing_held_moves_nothing() {
        assert_eq!(moved(&[], true, 0.05), [0.0; 2]);
        assert_eq!(moved(&[Key::Q, Key::E], false, 0.05), [0.0; 2]);
    }

    #[test]
    fn release_lost_focus_and_editing_let_go() {
        let mut slide = Slide::default();
        slide.follow(&[press(Key::W), press(Key::D)], false);
        slide.follow(&[key(Key::W, None, false)], false);
        assert_eq!(slide.held, HashSet::from([Key::D]));
        slide.follow(&[Event::WindowFocused(false)], false);
        assert!(slide.held.is_empty());

        slide.follow(&[press(Key::W)], false);
        slide.follow(&[], true);
        assert!(slide.held.is_empty());
        // Neither a press while stopped nor the repeats of a key still down count.
        slide.follow(&[press(Key::W)], true);
        let mut repeat = press(Key::W);
        if let Event::Key { repeat, .. } = &mut repeat {
            *repeat = true;
        }
        slide.follow(&[repeat], false);
        assert!(slide.held.is_empty());

        slide.follow(&[press(Key::S)], false);
        slide.clear();
        assert!(slide.held.is_empty());
    }

    #[test]
    fn a_key_counts_by_its_place_and_not_with_alt() {
        let mut slide = Slide::default();
        // The place of W types Z on some keyboards, and the other way round.
        slide.follow(&[key(Key::Z, Some(Key::W), true)], false);
        assert_eq!(slide.held, HashSet::from([Key::W]));
        slide.follow(&[key(Key::Z, Some(Key::W), false)], false);
        slide.follow(&[key(Key::W, Some(Key::Z), true)], false);
        assert!(slide.held.is_empty());

        let mut with_alt = press(Key::W);
        if let Event::Key { modifiers, .. } = &mut with_alt {
            *modifiers = Modifiers::ALT;
        }
        slide.follow(&[with_alt], false);
        assert!(slide.held.is_empty());
    }

    #[test]
    fn the_frame_rate_does_not_change_the_way() {
        let origin = |frames: u32| {
            let mut view = MapView::new(MapLevel::new(1, 4).unwrap(), [0; 2], SIZE);
            let held = HashSet::from([Key::W]);
            for _ in 0..frames {
                view.drag(travel(&held, false, SIZE, 1.0 / f64::from(frames)));
            }
            view.origin()
        };
        let (few, many) = (origin(10), origin(100));
        assert!((few[1] - many[1]).abs() <= 1, "{few:?} {many:?}");
        assert_eq!(few[0], many[0]);
    }
}
