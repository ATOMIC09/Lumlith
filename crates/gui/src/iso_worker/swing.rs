//! The view swinging to another side: the angle over time and the frames drawn of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use project::{IsoPlane, IsoTiles, IsoView};

/// How long a swing takes, from its first picture on.
const LONG: Duration = Duration::from_millis(300);

/// A half picture drawn in less than this shows that the card is fast enough for full ones.
const FAST: f64 = 0.003;

/// A full picture that takes longer than this sends the swing back to half ones.
const SLOW: f64 = 0.014;

/// How many pixels the pictures in the middle of a swing get, from how long they took so far.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    /// Half ones, until one of them is fast.
    Try,
    Full,
    /// Full ones were too slow: half ones for the rest of the swing.
    Half,
}

impl Pace {
    fn half(self) -> bool {
        self != Pace::Full
    }

    /// The pace after a picture, half or full as this pace says, that took `seconds`.
    fn after(self, seconds: f64) -> Pace {
        match self {
            Pace::Try if seconds < FAST => Pace::Full,
            Pace::Full if seconds > SLOW => Pace::Half,
            same => same,
        }
    }
}

/// What a swing is asked with; the angle it goes to is that of the picture asked for with it.
#[derive(Clone, Copy, Debug)]
pub struct SwingAsk {
    /// Which swing of the window this is.
    pub id: u64,
    /// The side and the left and top edge on the plane of the view as it rests.
    pub from_yaw: f64,
    pub from_origin: [i64; 2],
    /// The same where it is to end, without the angle.
    pub origin: [i64; 2],
    /// The point of the world that stays in the middle.
    pub focus: [f64; 3],
    /// The click turned clockwise; only a half turn needs to know.
    pub clockwise: bool,
    pub size: [u32; 2],
    pub pixels_per_block: f64,
    /// A script holds the swing at this share of its way.
    pub hold: Option<f64>,
}

/// The way of a swing: the angle and the view's place at each share of it.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f64,
    to: f64,
    /// The degrees gone, the short way round.
    delta: f64,
    focus: [f64; 3],
    size: [u32; 2],
    pixels_per_block: f64,
    /// How far each end lies from having the focus exactly in the middle.
    off: [[f64; 2]; 2],
}

/// The left and top edge, in pixels, of a view from `yaw` with `focus` in its middle.
fn centred(yaw: f64, focus: [f64; 3], size: [u32; 2], scale: f64) -> [f64; 2] {
    let at = IsoPlane::new(yaw).to_plane(focus);
    std::array::from_fn(|k| at[k] * scale - f64::from(size[k]) / 2.0)
}

impl Motion {
    /// From the view `from` (its angle and edge) to the side `to` of the ask.
    pub fn new((yaw, origin): (f64, [f64; 2]), to: f64, ask: &SwingAsk) -> Motion {
        let mut delta = (to - yaw).rem_euclid(360.0);
        if delta > 180.0 || (delta == 180.0 && !ask.clockwise) {
            delta -= 360.0;
        }
        let (size, scale) = (ask.size, ask.pixels_per_block);
        let off = |yaw, edge: [f64; 2]| {
            let middle = centred(yaw, ask.focus, size, scale);
            [edge[0] - middle[0], edge[1] - middle[1]]
        };
        let goal = ask.origin.map(|o| o as f64);
        Motion {
            from: yaw,
            to,
            delta,
            focus: ask.focus,
            size,
            pixels_per_block: scale,
            off: [off(yaw, origin), off(to, goal)],
        }
    }

    /// The view at `share` of the time, 0 to 1: slow at both ends.
    pub fn at(&self, share: f64) -> IsoView {
        let share = share.clamp(0.0, 1.0);
        let eased = share * share * (3.0 - 2.0 * share);
        let yaw = if share >= 1.0 {
            self.to
        } else {
            (self.from + self.delta * eased).rem_euclid(360.0)
        };
        let middle = centred(yaw, self.focus, self.size, self.pixels_per_block);
        let mut origin: [f64; 2] = std::array::from_fn(|k| {
            middle[k] + self.off[0][k] * (1.0 - eased) + self.off[1][k] * eased
        });
        // The ends lie exactly on the pixels of the tiles.
        if share <= 0.0 || share >= 1.0 {
            origin = origin.map(f64::round);
        }
        IsoView {
            yaw,
            origin,
            size: self.size,
            pixels_per_block: self.pixels_per_block,
        }
    }
}

/// An image the pictures are drawn into, and its texture for the window.
type Target = (gpu::ViewImage, Arc<gpu::SharedImage>);

/// A swing the worker draws.
pub struct Running {
    pub id: u64,
    motion: Motion,
    size: [u32; 2],
    /// The full image and the half one, each made when it is first drawn into.
    images: [Option<Target>; 2],
    pace: Pace,
    /// When the first picture was drawn.
    begun: Option<Instant>,
    /// The view of the last picture.
    view: Option<IsoView>,
    pub hold: Option<f64>,
}

/// One picture of a swing.
pub struct Frame {
    pub image: Arc<gpu::SharedImage>,
    /// It has half the pixels along each side, see [`IsoView::halved`].
    pub half: bool,
    pub share: f64,
    /// No more follow.
    pub last: bool,
}

impl Running {
    /// Makes the swing of `ask` to the side `to`, going on from `old` if that still runs.
    pub fn new(ask: &SwingAsk, to: f64, old: Option<Running>) -> Running {
        let at_rest = (ask.from_yaw, ask.from_origin.map(|o| o as f64));
        let present = old.as_ref().and_then(|o| o.view);
        let from = present.map_or(at_rest, |v| (v.yaw, v.origin));
        let images = old.filter(|o| o.size == ask.size).map(|o| o.images);
        Running {
            id: ask.id,
            motion: Motion::new(from, to, ask),
            size: ask.size,
            images: images.unwrap_or_default(),
            pace: Pace::Try,
            begun: None,
            view: present,
            hold: ask.hold,
        }
    }

    /// Draws the picture of this moment; the one at the goal with `end`.
    pub fn frame(&mut self, tiles: &mut IsoTiles, end: bool) -> Result<Frame, project::Error> {
        let share = match (end, self.hold) {
            (true, _) => 1.0,
            (false, Some(held)) => held,
            (false, None) => self.begun.map_or(0.0, |at| {
                (at.elapsed().as_secs_f64() / LONG.as_secs_f64()).min(1.0)
            }),
        };
        let view = self.motion.at(share);
        let last = end || (self.hold.is_none() && share >= 1.0);
        // The last picture and a held one stay on screen: they are full.
        let half = !last && self.hold.is_none() && self.pace.half();
        let drawn = if half { view.halved() } else { view };
        let target = &mut self.images[usize::from(half)];
        let (image, shared) = match target {
            Some(target) => target,
            None => {
                let image = tiles.view_image(drawn.size)?;
                let shared = Arc::new(image.shared());
                target.insert((image, shared))
            }
        };
        let taken = tiles.draw_view(image, &drawn)?;
        self.pace = self.pace.after(taken);
        self.view = Some(view);
        self.begun.get_or_insert_with(Instant::now);
        Ok(Frame {
            image: Arc::clone(shared),
            half,
            share,
            last,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOCUS: [f64; 3] = [100.5, 70.0, -20.5];

    fn ask(from_yaw: f64, to: f64, clockwise: bool) -> SwingAsk {
        let rest = |yaw| centred(yaw, FOCUS, [801, 600], 4.0).map(|o| o.round() as i64);
        SwingAsk {
            id: 1,
            from_yaw,
            // The view at rest may be a pixel off the focus.
            from_origin: [rest(from_yaw)[0] + 1, rest(from_yaw)[1]],
            origin: rest(to),
            focus: FOCUS,
            clockwise,
            size: [801, 600],
            pixels_per_block: 4.0,
            hold: None,
        }
    }

    fn motion(from: f64, to: f64, clockwise: bool) -> Motion {
        let ask = ask(from, to, clockwise);
        Motion::new((from, ask.from_origin.map(|o| o as f64)), to, &ask)
    }

    #[test]
    fn a_swing_changes_its_pixels_at_most_twice() {
        let mut pace = Pace::Try;
        assert!(pace.half());
        // A card that rests keeps to half pictures.
        pace = pace.after(0.02).after(FAST);
        assert!(pace.half());
        pace = pace.after(0.002);
        assert!(!pace.half());
        pace = pace.after(SLOW);
        assert!(!pace.half());
        pace = pace.after(0.015);
        assert!(pace.half());
        // No way back to full ones.
        assert!(pace.after(0.001).half());
    }

    #[test]
    fn a_half_view_covers_the_same_part_of_the_plane() {
        let full = motion(135.0, 225.0, true).at(0.3);
        let half = full.halved();
        assert_eq!((half.yaw, half.size), (full.yaw, [401, 300]));
        for k in 0..2 {
            let edge = |v: IsoView| v.origin[k] / v.pixels_per_block;
            assert_eq!(edge(half), edge(full));
            let over = 2 * half.size[k] - full.size[k];
            let long = |v: IsoView| f64::from(v.size[k]) / v.pixels_per_block;
            assert_eq!(
                long(half),
                long(full) + f64::from(over) / full.pixels_per_block
            );
        }
    }

    #[test]
    fn a_swing_starts_and_ends_on_the_views_at_rest() {
        let ask = ask(135.0, 225.0, true);
        let motion = motion(135.0, 225.0, true);
        let (first, last) = (motion.at(0.0), motion.at(1.0));
        assert_eq!(
            (first.yaw, first.origin),
            (135.0, ask.from_origin.map(|o| o as f64))
        );
        assert_eq!(
            (last.yaw, last.origin),
            (225.0, ask.origin.map(|o| o as f64))
        );
        assert_eq!(motion.at(0.5).yaw, 180.0);
        // Slow at both ends.
        assert!(motion.at(0.1).yaw - 135.0 < 9.0 && 225.0 - motion.at(0.9).yaw < 9.0);
        // Ending at once is the same picture as the end of the time.
        assert_eq!(motion.at(7.0), last);
    }

    #[test]
    fn a_swing_takes_the_short_way_round() {
        assert_eq!(motion(315.0, 45.0, true).at(0.5).yaw, 0.0);
        assert_eq!(motion(45.0, 315.0, false).at(0.5).yaw, 0.0);
        assert_eq!(motion(315.0, 135.0, true).at(0.5).yaw, 45.0);
        assert_eq!(motion(315.0, 135.0, false).at(0.5).yaw, 225.0);
    }

    #[test]
    fn a_second_turn_goes_on_without_a_jump() {
        let first = motion(135.0, 225.0, true);
        let present = first.at(0.4);
        let next = Motion::new(
            (present.yaw, present.origin),
            315.0,
            &ask(225.0, 315.0, true),
        );
        let started = next.at(0.0);
        assert_eq!(started.yaw, present.yaw);
        for k in 0..2 {
            assert!((started.origin[k] - present.origin[k]).abs() <= 0.5);
        }
        assert_eq!(next.at(1.0).yaw, 315.0);
    }
}
