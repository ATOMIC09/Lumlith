//! The isometric view of an opened world: the tiles with pan and zoom, and the status bar.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::{self, CursorIcon, Pos2, Rect, Sense, TextureId, pos2, vec2};
use map::MapLevel;
use project::{ISO_SAMPLES, IsoHit, IsoPlane, IsoTops};
use world::Dimension;

use crate::areas::Areas;
use crate::block_name::Named;
use crate::column;
use crate::iso_pick::{Ask, Picker};
use crate::iso_worker::{IsoOf, IsoWorker};
use crate::map_screen::{Progress, pixel_area, wheel_levels};
use crate::map_worker::SharedPacks;
use crate::opening::World;
use crate::shelf::{Place, Shelf};
use crate::slide::Slide;
use crate::status::{Under, status_named};
use crate::view::MapView;

mod cover;
mod dial;
mod draw;
mod feed;
mod find;
mod keys;
mod makers;
mod picture;
mod room;
mod save;
mod side;
mod swing;
#[cfg(test)]
mod tests;

pub use room::{PICTURE_GAP, Room};
pub use save::{Offer, duration_words, time_words};

/// The most tiles the window holds, unless the view needs more.
const TILES: usize = 128;
/// The first side looked from.
const FIRST_YAW: u16 = 135;
/// What the left button and Q add to the yaw. The picture spins the way the button's arrow
/// points, so the camera goes the other way round.
const TURN_LEFT: u16 = 90;
/// What the right button and E add to the yaw.
const TURN_RIGHT: u16 = 270;
/// The first time of day, in game ticks: 15:00.
const FIRST_TICKS: f64 = 9000.0;
/// The height of the ground the world's shape lies on, and of a place whose top is not known.
const GROUND: f64 = 63.0;
/// Sample points along a side of the view, for the height scale.
const SAMPLES: u32 = 64;
/// Said when a tile in view cannot be made.
const TOO_DENSE: &str = "This part is too dense for this zoom. Zoom in.";
/// Said when the worker ends without a word.
const STOPPED: &str = "The view could not be drawn. Go back and open the world again.";

/// What the isometric view keeps of a world when it is left.
#[derive(Clone, Copy)]
pub struct IsoKept {
    yaw: u16,
    ticks: f64,
    focus: [f64; 3],
    sun_turn: u16,
    homes: keys::Homes,
}

/// What the screen of the world gives to draw the view.
pub struct Ground<'a> {
    /// The dimension on screen.
    pub dim: Dimension,
    /// Its height cut.
    pub cut: Option<i32>,
    /// The height chosen on the scale that is not yet the cut.
    pub dragged: Option<i32>,
    /// The shape of its chunks and the block area it covers.
    pub shape: Option<&'a (egui::TextureHandle, [i32; 4])>,
}

/// The place to show when the tab is opened.
struct Enter {
    level: MapLevel,
    centre: [f64; 2],
    y: Option<i32>,
}

/// The isometric view of the world on screen.
pub struct IsoScreen {
    world: Arc<World>,
    packs: SharedPacks,
    /// The blocks without files of the regions read, not yet taken.
    missing: Vec<String>,
    gpu: gpu::Gpu,
    ctx: egui::Context,
    yaw: u16,
    ticks: f64,
    /// The degrees the sun is turned from the direction of the time.
    sun_turn: u16,
    samples: u32,
    /// Where each dimension was first shown, for Home.
    homes: keys::Homes,
    /// The point of the world that was put in the middle.
    focus: [f64; 3],
    /// The level and origin of the view while `focus` is in its middle.
    anchor: Option<(MapLevel, [i64; 2])>,
    entering: Option<Enter>,
    entered: bool,
    view: Option<MapView>,
    wheel: f64,
    /// The tile makers, and what shows under the ceiling while a height is chosen.
    makers: makers::Makers,
    cover: cover::Cover,
    swing: swing::Swing,
    /// The top blocks of the regions the makers have loaded.
    tops: Arc<IsoTops>,
    picker: Option<Picker>,
    shelf: Shelf<gpu::SharedImage, TextureId, IsoOf>,
    too_large: HashSet<Place<IsoOf>>,
    /// The places whose picture on the shelf is a draft.
    drafts: HashSet<Place<IsoOf>>,
    /// The places that have had a picture in their own light, not just one left from another.
    fresh: HashSet<Place<IsoOf>>,
    /// The picture last drawn.
    of: Option<IsoOf>,
    /// The time strip or the sun on the dial is being dragged.
    strip_held: bool,
    progress: Progress,
    error: Option<String>,
    /// The area on screen in physical pixels: left and top.
    corner: [f32; 2],
    /// The point last asked about under the pointer, and its answer.
    asked_pointer: Option<(IsoOf, [f64; 2])>,
    pointer: Option<(IsoOf, Option<IsoHit>)>,
    /// The words for the block of that answer.
    name: Option<String>,
    /// The same for the middle of the view.
    asked_middle: Option<(IsoOf, [f64; 2])>,
    middle: Option<(IsoOf, [f64; 2], Option<IsoHit>)>,
    /// What the heights of the scale were asked for, and the columns counted at each height.
    asked_tops: Option<(IsoOf, MapLevel, [i64; 2])>,
    counts: Vec<u32>,
    /// Which kinds of question await an answer: a newer one takes the place of an older one.
    waiting: [bool; 4],
    /// Where the right click was that awaits its block.
    menu_at: Option<Pos2>,
    /// What the makers have measured, for the time a saving takes.
    paces: save::Paces,
    /// That click with its block, for the menu.
    clicked: Option<(Pos2, [i32; 3])>,
}

impl IsoScreen {
    /// A view of `world`, as `kept` says if it was open before; nothing runs yet.
    pub fn new(
        world: Arc<World>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
        kept: Option<IsoKept>,
    ) -> IsoScreen {
        IsoScreen {
            world,
            packs,
            missing: Vec::new(),
            gpu,
            ctx,
            yaw: kept.map_or(FIRST_YAW, |k| k.yaw),
            ticks: kept.map_or(FIRST_TICKS, |k| k.ticks),
            sun_turn: kept.map_or(0, |k| k.sun_turn),
            samples: ISO_SAMPLES,
            homes: kept.map_or_else(Default::default, |k| k.homes),
            focus: kept.map_or([f64::NAN; 3], |k| k.focus),
            anchor: None,
            entering: None,
            entered: false,
            view: None,
            wheel: 0.0,
            makers: Default::default(),
            cover: Default::default(),
            swing: Default::default(),
            tops: Default::default(),
            picker: None,
            shelf: Shelf::new(TILES),
            drafts: HashSet::new(),
            fresh: HashSet::new(),
            too_large: HashSet::new(),
            of: None,
            strip_held: false,
            progress: Progress::default(),
            error: None,
            corner: [0.0; 2],
            asked_pointer: None,
            pointer: None,
            name: None,
            asked_middle: None,
            middle: None,
            asked_tops: None,
            counts: Vec::new(),
            waiting: [false; 4],
            menu_at: None,
            paces: Default::default(),
            clicked: None,
        }
    }

    /// What is kept when the world is left.
    pub fn kept(&self) -> IsoKept {
        IsoKept {
            yaw: self.yaw,
            ticks: self.ticks,
            focus: self.focus,
            sun_turn: self.sun_turn,
            homes: self.homes,
        }
    }

    /// Sets the samples of a finished tile.
    pub fn set_samples(&mut self, samples: u32) {
        self.samples = samples;
    }

    /// Turns the sun by `degrees` from the direction of the time of day.
    pub fn set_sun_turn(&mut self, degrees: u16) {
        self.sun_turn = degrees % 360;
    }

    /// Whether the view has been given a place to show.
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// Shows the map's place: `centre` at the level, with `y` the top block there if known.
    pub fn enter(&mut self, level: MapLevel, centre: [f64; 2], y: Option<i32>) {
        self.entered = true;
        self.entering = Some(Enter { level, centre, y });
    }

    /// The level and the block column in the middle, for the map. The point there is kept, so
    /// that coming back shows the same.
    pub fn place(&mut self) -> Option<(MapLevel, [f64; 2])> {
        let view = self.view.as_ref()?;
        if !self.entered || self.entering.is_some() {
            return None;
        }
        let focus = self.focus_now(view);
        self.focus = focus;
        self.anchor = Some((view.level(), view.origin()));
        Some((view.level(), [focus[0], focus[2]]))
    }

    /// Stops drawing until the tab is shown again.
    pub fn leave(&mut self) {
        self.entered = false;
        self.entering = None;
        self.strip_held = false;
        self.menu_at = None;
        self.clicked = None;
        self.progress.reset();
        self.swing.drop_all();
        if let Some(of) = self.of {
            self.makers.rest(of);
        }
    }

    /// Notes that the height scale, or what else hides blocks, is in use.
    pub fn use_scale(&mut self, ctx: &egui::Context) {
        self.cover.used(ctx.input(|i| i.time));
    }

    /// Whether parts of the view in sight are still missing.
    pub fn loading(&self) -> bool {
        self.progress.loading()
    }

    /// The counts of the height scale.
    pub fn counts(&self) -> &[u32] {
        &self.counts
    }

    fn plane(&self) -> IsoPlane {
        IsoPlane::new(f64::from(self.yaw))
    }

    /// The point of the world in the middle of the view.
    fn focus_now(&self, view: &MapView) -> [f64; 3] {
        if self.anchor == Some((view.level(), view.origin())) {
            return self.focus;
        }
        let plane = self.plane();
        let centre = view.centre();
        let pixel = view.level().blocks_per_pixel() as f64 / view.level().pixels_per_block() as f64;
        let answer = self.middle.filter(|(of, uv, _)| {
            of.yaw == self.yaw
                && (uv[0] - centre[0]).abs() <= pixel
                && (uv[1] - centre[1]).abs() <= pixel
        });
        match answer.and_then(|a| a.2) {
            Some(hit) => hit.point,
            None => plane.at_height(centre, GROUND),
        }
    }

    /// Puts `focus` in the middle.
    fn centre_on(&mut self, focus: [f64; 3]) {
        let plane = self.plane();
        if let Some(view) = &mut self.view {
            view.centre_on(plane.to_plane(focus));
            self.focus = focus;
            self.anchor = Some((view.level(), view.origin()));
        }
    }

    /// Looks from `by` degrees further round, keeping the block in the middle.
    fn turn(&mut self, by: u16) {
        let now = self.ctx.input(|i| i.time);
        if let Some(view) = &mut self.view {
            view.halt(now);
        }
        let Some(view) = &self.view else {
            return;
        };
        let focus = self.focus_now(view);
        let before = view.clone();
        let from = self.of.map(|of| of.seen_from(self.yaw));
        self.yaw = (self.yaw + by) % 360;
        self.centre_on(focus);
        if let Some(from) = from {
            self.swing_from(from, before, focus, by == 90);
        }
    }

    /// The area on screen: its size in pixels and the part of `area` it covers.
    fn screen(&mut self, ppp: f32, area: Rect) -> ([u32; 2], Rect) {
        // Whole physical pixels, so that a resting tile covers 512 screen pixels.
        let (corner, size) = pixel_area(area, ppp);
        self.corner = corner;
        let clip = Rect::from_min_size(
            pos2(corner[0] / ppp, corner[1] / ppp),
            vec2(size[0] as f32, size[1] as f32) / ppp,
        );
        (size, clip)
    }

    /// Takes the place to show and the area's size, and lets the pointer move the view.
    /// Called before the side column, which may turn it.
    pub fn input(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        bounds: [i32; 4],
        dim: Dimension,
        // The pointer is on something that lies over the view.
        under: bool,
    ) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (size, _) = self.screen(ppp, area);
        if size.contains(&0) {
            return;
        }
        if let Some(enter) = self.entering.take() {
            let close = 1.0;
            let [x, z] = enter.centre;
            // The same column as when the tab was left keeps its height.
            let focus = if (self.focus[0] - x).abs() < close && (self.focus[2] - z).abs() < close {
                [x, self.focus[1], z]
            } else {
                [x, enter.y.map_or(GROUND, |y| f64::from(y + 1)), z]
            };
            self.view = Some(MapView::new(enter.level, [0; 2], size));
            self.centre_on(focus);
        }
        let Some(view) = &mut self.view else {
            return;
        };
        if view.size() != size {
            let anchored = self.anchor == Some((view.level(), view.origin()));
            view.resize(size);
            if anchored {
                self.centre_on(self.focus);
            }
        }
        let now = ctx.input(|i| i.time);
        let around = plane_bounds(self.plane(), bounds, column::range(dim));
        let Some(view) = &mut self.view else {
            return;
        };
        view.settle(now);
        // Not in the order of Tab.
        let response = ui.interact(area, egui::Id::unique("isometric"), Sense::DRAG);
        // A press on the picture takes the focus off a button.
        if response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(held) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(held));
        }
        // A press on the picture ends a flight where it is.
        if response.contains_pointer() && !under && ctx.input(|i| i.pointer.any_pressed()) {
            view.halt(now);
        }
        // The press frame's movement is from wherever the pointer was before.
        if (response.dragged() || response.drag_stopped()) && !response.drag_started() {
            let delta = ctx.input(|i| i.pointer.delta()) * ppp;
            if delta != egui::Vec2::ZERO {
                view.drag([delta.x, delta.y]);
                view.keep_near(around);
            }
        }
        if response.dragged() {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if let Some(at) = pointer.filter(|&p| area.contains(p) && !under) {
            let steps = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if steps != 0 {
                let at = [at.x * ppp - self.corner[0], at.y * ppp - self.corner[1]];
                view.zoom(steps, at, now);
                view.keep_near(around);
            }
        }
        let clicked = ctx.input(|i| i.pointer.secondary_clicked());
        if let Some(at) = pointer.filter(|_| clicked && response.contains_pointer())
            && let Some(of) = self.of
        {
            let pixel = [at.x * ppp - self.corner[0], at.y * ppp - self.corner[1]];
            let uv = view.point_at(pixel, now);
            self.menu_at = Some(at);
            self.ask(Ask::Menu(of, uv));
        }
    }

    /// Lets the held keys slide the view, within the same limits as the pointer.
    pub fn slide(
        &mut self,
        ctx: &egui::Context,
        slide: &mut Slide,
        bounds: [i32; 4],
        dim: Dimension,
        stopped: bool,
    ) {
        let around = plane_bounds(self.plane(), bounds, column::range(dim));
        if let Some(view) = &mut self.view {
            slide.run(ctx, view, around, stopped);
        }
    }

    /// Where the picture was right clicked in this frame.
    pub fn right_clicked(&self, ctx: &egui::Context) -> Option<Pos2> {
        let clicked = ctx.input(|i| i.pointer.secondary_clicked());
        self.menu_at.filter(|_| clicked)
    }

    /// Drops the right click that awaits its block.
    pub fn forget_click(&mut self) {
        self.menu_at = None;
    }

    /// The place and block of a right click answered since the last call.
    pub fn take_click(&mut self) -> Option<(Pos2, [i32; 3])> {
        self.clicked.take()
    }

    /// The status bar; its buttons zoom at the middle of the view.
    pub fn status(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        bounds: [i32; 4],
        dim: Dimension,
        drawn: &mut Vec<String>,
    ) {
        let ppp = ui.ctx().pixels_per_point();
        let now = ui.input(|i| i.time);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let Some(view) = &self.view else {
            return;
        };
        let at = pointer.filter(|&p| areas.main.contains(p)).map(|p| {
            view.point_at(
                [p.x * ppp - self.corner[0], p.y * ppp - self.corner[1]],
                now,
            )
        });
        if let (Some(uv), Some(of)) = (at, self.of)
            && self.asked_pointer != Some((of, uv))
        {
            self.asked_pointer = Some((of, uv));
            self.ask(Ask::Pointer(of, uv));
        }
        let under = self
            .pointer
            .filter(|_| at.is_some())
            .filter(|(of, _)| {
                self.of
                    .is_some_and(|now| now.same_plane(of) && now.cut == of.cut)
            })
            .and_then(|(_, hit)| hit)
            .map(|hit| Under {
                x: hit.block[0],
                y: Some(hit.block[1]),
                z: hit.block[2],
            });
        // The isometric view names the block only.
        let name = under.as_ref().and(self.name.clone());
        let name = name.map(|block| Named { block, biome: None });
        let around = plane_bounds(self.plane(), bounds, column::range(dim));
        let Some(view) = &mut self.view else {
            return;
        };
        let steps = status_named(ui, areas.status, view.level(), under, name, drawn);
        if steps != 0 {
            let middle = view.size().map(|n| n as f32 / 2.0);
            view.zoom(steps, middle, now);
            view.keep_near(around);
            ui.ctx().request_repaint();
        }
    }

    /// The blocks without files of the regions read since the last call.
    pub fn take_missing(&mut self) -> Vec<String> {
        std::mem::take(&mut self.missing)
    }

    /// Ends the drawing; returns the worker, which goes on for a moment, and the textures to
    /// free.
    pub fn close(mut self) -> (Option<IsoWorker>, Vec<TextureId>) {
        let worker = self.makers.close();
        self.cover.clear();
        self.shelf.clear();
        self.drafts.clear();
        self.swing.drop_all();
        let mut freed = self.shelf.take_freed();
        freed.extend(self.cover.take_freed());
        freed.extend(self.swing.take_freed());
        (worker, freed)
    }
}

/// The area of the plane that holds all of the block area `[x0, z0, x1, z1]` between the
/// lowest and the highest block, so that any block of the world can be put in the middle.
fn plane_bounds(plane: IsoPlane, [x0, z0, x1, z1]: [i32; 4], (low, high): (i32, i32)) -> [i32; 4] {
    let flat = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)];
    // The highest block's top face is one above its height.
    let corners: Vec<[f64; 2]> = [low, high + 1]
        .into_iter()
        .flat_map(|y| flat.map(|(x, z)| plane.to_plane([f64::from(x), f64::from(y), f64::from(z)])))
        .collect();
    let least = [0, 1].map(|i| corners.iter().map(|c| c[i]).fold(f64::INFINITY, f64::min));
    let most = [0, 1].map(|i| {
        corners
            .iter()
            .map(|c| c[i])
            .fold(f64::NEG_INFINITY, f64::max)
    });
    [
        least[0].floor() as i32,
        least[1].floor() as i32,
        most[0].ceil() as i32,
        most[1].ceil() as i32,
    ]
}
