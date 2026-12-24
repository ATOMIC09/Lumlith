//! Q and E turn the view, and Home goes back to where the tab first showed the dimension.

use eframe::egui;
use map::MapLevel;
use world::Dimension;

use super::{IsoScreen, TURN_LEFT, TURN_RIGHT};
use crate::view::MapView;
use crate::view_keys::{self, Press};

/// Where the tab was first opened: the zoom, the point in the middle and the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    level: MapLevel,
    focus: [f64; 3],
    yaw: u16,
}

/// The first place of each dimension.
#[derive(Clone, Copy, Debug, Default)]
pub struct Homes([Option<Home>; 3]);

impl Homes {
    /// The first place of `dim`, which is `now` if there is none yet.
    fn of(&mut self, dim: Dimension, now: Home) -> Home {
        let at = match dim {
            Dimension::Overworld => 0,
            Dimension::Nether => 1,
            Dimension::End => 2,
        };
        *self.0[at].get_or_insert(now)
    }
}

impl IsoScreen {
    /// Keeps where the view of `dim` opened and acts on the keys; not while `typing` a number.
    pub fn keys(&mut self, ctx: &egui::Context, dim: Dimension, typing: bool) {
        let Some(view) = &self.view else {
            return;
        };
        if self.entering.is_some() {
            return;
        }
        let now = Home {
            level: view.level(),
            focus: self.focus,
            yaw: self.yaw,
        };
        let size = view.size();
        let home = self.homes.of(dim, now);
        if typing {
            return;
        }
        for press in ctx.input(|i| view_keys::presses(&i.events)) {
            match press {
                // The picture spins the way the buttons' arrows point, so the camera goes the
                // other way round.
                Press::TurnLeft => self.turn(TURN_LEFT),
                Press::TurnRight => self.turn(TURN_RIGHT),
                // The top bar's: it saves a picture in every tab.
                Press::Picture => continue,
                Press::Home => {
                    self.yaw = home.yaw;
                    self.view = Some(MapView::new(home.level, [0; 2], size));
                    self.centre_on(home.focus);
                }
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_the_first_place_of_each_dimension() {
        let at = |x, yaw| Home {
            level: MapLevel::new(1, 4).unwrap(),
            focus: [x, 70.0, 0.0],
            yaw,
        };
        let mut homes = Homes::default();
        assert_eq!(homes.of(Dimension::Overworld, at(1.0, 135)), at(1.0, 135));
        assert_eq!(homes.of(Dimension::Overworld, at(2.0, 45)), at(1.0, 135));
        assert_eq!(homes.of(Dimension::Nether, at(3.0, 45)), at(3.0, 45));
        assert_eq!(homes.of(Dimension::End, at(4.0, 225)), at(4.0, 225));
    }
}
