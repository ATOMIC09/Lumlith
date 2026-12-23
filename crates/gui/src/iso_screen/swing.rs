//! The window's side of a turn: the view swings to the new side in pictures the worker draws, and
//! the last of them lies under the new side's tiles until they are all there.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Painter, Rect, TextureId, pos2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::{MapLevel, TileKey};

use super::{IsoScreen, feed};
use crate::iso_worker::{IsoOf, SwingAsk};
use crate::map_layers::{Draw, draw_order};
use crate::map_screen::points;
use crate::script;
use crate::view::MapView;

/// The longest the first picture is waited for.
const PATIENCE: Duration = Duration::from_millis(500);

/// Where a view rests.
#[derive(Clone, Copy, PartialEq)]
struct Rest {
    level: MapLevel,
    origin: [i64; 2],
    size: [u32; 2],
}

impl Rest {
    fn of(view: &MapView) -> Rest {
        Rest {
            level: view.level(),
            origin: view.origin(),
            size: view.size(),
        }
    }
}

/// The picture of the swing, a texture that is drawn anew.
struct Picture {
    image: Arc<gpu::SharedImage>,
    texture: TextureId,
    /// It has half the pixels along each side and is shown twice as large.
    half: bool,
    /// The view it ends at, on whose pixels it lies when it is under the tiles.
    place: Rest,
    share: f64,
}

impl Picture {
    /// The pixels of the view it is shown over: a half one of an odd size reaches one further.
    fn covered(&self) -> [u32; 2] {
        let size = self.place.size;
        if self.half {
            size.map(|s| s.div_ceil(2) * 2)
        } else {
            size
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// The worker is still to be asked.
    New,
    /// Asked; the view of before stays until the first picture.
    Asked(Instant),
    /// The pictures are the view.
    Moving,
    /// The turn is over; tiles of the new side are still missing.
    Under,
}

struct Turn {
    id: u64,
    stage: Stage,
    /// The view turned from: its picture, its place, and whether its tiles are what shows.
    from: (IsoOf, MapView, bool),
    focus: [f64; 3],
    clockwise: bool,
    /// The picture and the view the turn goes to.
    goal: (IsoOf, Rest),
}

/// The turn in hand, if any.
#[derive(Default)]
pub struct Swing {
    turn: Option<Turn>,
    picture: Option<Picture>,
    freed: Vec<TextureId>,
    /// The number of the last turn.
    last: u64,
    /// A picture came that has not been on screen.
    fresh: bool,
    /// The hold the worker knows of.
    hold: Option<f64>,
}

impl Swing {
    fn stage(&self) -> Option<Stage> {
        self.turn.as_ref().map(|t| t.stage)
    }

    /// Drops the turn and its picture.
    pub fn drop_all(&mut self) {
        self.turn = None;
        self.fresh = false;
        self.freed
            .extend(self.picture.take().map(|picture| picture.texture));
    }

    /// The textures no longer held, for the caller to free.
    pub fn take_freed(&mut self) -> Vec<TextureId> {
        std::mem::take(&mut self.freed)
    }
}

impl IsoScreen {
    /// Starts a turn from the view `before` of the picture `from`, with `focus` in the middle.
    pub(super) fn swing_from(
        &mut self,
        from: IsoOf,
        before: MapView,
        focus: [f64; 3],
        clockwise: bool,
    ) {
        let swing = &mut self.swing;
        swing.last += 1;
        let from = match swing.turn.take() {
            // Its view of before is still what shows.
            Some(turn) if matches!(turn.stage, Stage::New | Stage::Asked(_)) => turn.from,
            // While it moves its picture is all there is.
            Some(turn) => (from, before, turn.stage == Stage::Under),
            None => (from, before, true),
        };
        swing.turn = Some(Turn {
            id: swing.last,
            stage: Stage::New,
            goal: (from.0, Rest::of(&from.1)),
            from,
            focus,
            clockwise,
        });
    }

    /// Takes a picture of the turn `id`.
    pub(super) fn swung(
        &mut self,
        render: &RenderState,
        id: u64,
        (image, half): (Arc<gpu::SharedImage>, bool),
        share: f64,
        last: bool,
    ) {
        let swing = &mut self.swing;
        let Some(turn) = swing.turn.as_mut().filter(|t| t.id == id) else {
            return;
        };
        // A turn ended at once still waits for its last picture, which may be in another texture.
        if turn.stage == Stage::Under && !last {
            return;
        }
        turn.stage = if last { Stage::Under } else { Stage::Moving };
        let texture = match swing.picture.take() {
            Some(p) if p.image.view() == image.view() => p.texture,
            old => {
                swing.freed.extend(old.map(|p| p.texture));
                let filter = if half {
                    wgpu::FilterMode::Linear
                } else {
                    wgpu::FilterMode::Nearest
                };
                feed::register_filtered(render, &image, filter)
            }
        };
        swing.picture = Some(Picture {
            image,
            texture,
            half,
            place: turn.goal.1,
            share,
        });
        swing.fresh = true;
    }

    /// The worker cannot draw the turn `id`: the view is at its goal already.
    pub(super) fn swing_refused(&mut self, id: u64, why: &str) {
        if self.swing.turn.as_ref().is_some_and(|t| t.id == id) {
            script::turned_at_once(why);
            self.swing.drop_all();
        }
    }

    /// Ends the turn at its goal at once.
    fn end_swing(&mut self) {
        match self.swing.stage() {
            Some(Stage::Under) | None => return,
            Some(Stage::New) => {}
            Some(Stage::Asked(_) | Stage::Moving) => self.makers.end_swing(),
        }
        // The worker draws the goal into the texture that is shown.
        match (&mut self.swing.turn, &self.swing.picture) {
            (Some(turn), Some(_)) if turn.stage == Stage::Moving => turn.stage = Stage::Under,
            _ => self.swing.drop_all(),
        }
    }

    /// Moves the turn on for a frame that shows `of`, in which `unfinished` tiles are to be
    /// drawn; true while the turn has the whole view, so that no tile is to be shown or asked
    /// for. `busy` says that the card or the heights are in use otherwise.
    pub(super) fn swing_on(&mut self, of: IsoOf, unfinished: &[TileKey], busy: bool) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        let (place, moving) = (Rest::of(view), view.moving(self.ctx.input(|i| i.time)));
        let hold = script::swing_held();
        let Some(turn) = &mut self.swing.turn else {
            return false;
        };
        match turn.stage {
            Stage::New => {
                let side_only = turn.from.0.seen_from(of.yaw) == of;
                let ask = SwingAsk {
                    id: turn.id,
                    from_yaw: f64::from(turn.from.0.yaw),
                    from_origin: turn.from.1.origin(),
                    origin: place.origin,
                    focus: turn.focus,
                    clockwise: turn.clockwise,
                    size: place.size,
                    pixels_per_block: scale(place.level),
                    hold,
                };
                turn.goal = (of, place);
                turn.stage = Stage::Asked(Instant::now());
                self.swing.hold = hold;
                let want = (of, unfinished.to_vec(), false);
                if busy || moving || !side_only || !self.makers.swing(want, ask) {
                    let why = if busy {
                        "the card or the height scale is in use"
                    } else {
                        "the view is not ready"
                    };
                    script::turned_at_once(why);
                    // A turn that runs is not to go on.
                    self.makers.end_swing();
                    self.swing.drop_all();
                    return false;
                }
                true
            }
            Stage::Asked(since) => {
                let late = since.elapsed() > PATIENCE;
                if late {
                    script::turned_at_once("the first picture took too long");
                }
                if late || busy || turn.goal != (of, place) {
                    self.end_swing();
                    return false;
                }
                true
            }
            Stage::Moving => {
                if busy || turn.goal != (of, place) {
                    self.end_swing();
                    return false;
                }
                if hold != self.swing.hold {
                    self.swing.hold = hold;
                    self.makers.hold_swing(hold);
                }
                true
            }
            Stage::Under => {
                let there = self.view.as_ref().is_some_and(|view| {
                    view.wanted(None).into_iter().all(|k| {
                        let at = (of, k);
                        self.shelf.finished(at)
                            || self.too_large.contains(&at)
                            || (self.shelf.texture(at).is_some() && !self.drafts.contains(&at))
                    })
                });
                // The last picture, which lies under the tiles, counts for `mark` too.
                if std::mem::take(&mut self.swing.fresh)
                    && let Some(p) = &self.swing.picture
                {
                    script::swing_shown(turn.id, p.half);
                }
                if there || (of.dim(), of.yaw) != (turn.goal.0.dim(), turn.goal.0.yaw) {
                    self.swing.drop_all();
                }
                false
            }
        }
    }

    /// Whether the picture of the turn lies under the tiles.
    pub(super) fn swing_under(&self) -> bool {
        self.swing.picture.is_some()
    }

    /// Paints the picture of the turn where it ends, moved along with the view.
    pub(super) fn paint_under(&self, painter: &Painter, view: &MapView, now: f64, ppp: f32) {
        let Some(p) = &self.swing.picture else {
            return;
        };
        let scale = scale(p.place.level);
        let [width, height] = p.covered();
        let corner = |right: u32, down: u32| {
            let at = [
                (p.place.origin[0] + i64::from(right)) as f64 / scale,
                (p.place.origin[1] + i64::from(down)) as f64 / scale,
            ];
            view.pixel_of(at, now)
        };
        let [x0, y0] = corner(0, 0);
        let [x1, y1] = corner(width, height);
        let rect = points([x0, y0, x1, y1], self.corner, ppp);
        paint_picture(painter, rect, p.texture);
    }

    /// Paints the whole view while the turn has it; true while something is still changing.
    pub(super) fn paint_swing(&mut self, ui: &egui::Ui, painter: &Painter, sky: Color32) -> bool {
        let ctx = ui.ctx();
        let (ppp, now) = (ctx.pixels_per_point(), ctx.input(|i| i.time));
        let Some(turn) = &self.swing.turn else {
            return false;
        };
        painter.rect_filled(painter.clip_rect(), 0.0, sky);
        if turn.stage == Stage::Moving {
            if let Some(p) = &self.swing.picture {
                let [w, h] = p.covered().map(f64::from);
                paint_picture(
                    painter,
                    points([0.0, 0.0, w, h], self.corner, ppp),
                    p.texture,
                );
            }
        } else {
            // The view of before, until the first picture is there.
            let (of, view, tiles) = &turn.from;
            self.paint_under(painter, view, now, ppp);
            if *tiles {
                let places = self.shelf.places();
                let finished = self.shelf.finished_places();
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                for draw in draw_order(places, finished, *of, None, view, true, now) {
                    if let Draw::Tile(at) = draw
                        && let Some(texture) = self.shelf.texture(at)
                    {
                        let rect = points(view.tile_rect(at.1, now), self.corner, ppp);
                        painter.image(texture, rect, uv, Color32::WHITE);
                    }
                }
            }
        }
        if std::mem::take(&mut self.swing.fresh) {
            let half = self.swing.picture.as_ref().is_some_and(|p| p.half);
            script::swing_shown(turn.id, half);
            if turn.stage == Stage::Moving && self.swing.hold.is_none() {
                self.makers.next_picture();
            }
        }
        // A held swing whose picture is there is at rest.
        let share = self.swing.picture.as_ref().map(|p| p.share);
        let held = turn.stage == Stage::Moving && self.swing.hold.is_some();
        let changing = !(held && share == self.swing.hold);
        if changing {
            ctx.request_repaint();
        }
        changing
    }
}

/// Pixels per block of a level.
fn scale(level: MapLevel) -> f64 {
    level.pixels_per_block() as f64 / level.blocks_per_pixel() as f64
}

fn paint_picture(painter: &Painter, rect: Rect, texture: TextureId) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(texture, rect, uv, Color32::WHITE);
}
