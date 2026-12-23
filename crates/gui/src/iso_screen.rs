//! The isometric view of an opened world: the tiles with pan and zoom, and the status bar.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::epaint::Mesh;
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Shape, TextureId, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::{MapLevel, TileKey};
use project::{ISO_SAMPLES, IsoHit, IsoPlane};
use world::Dimension;

use crate::areas::{Areas, message};
use crate::column;
use crate::iso_pick::{Answer, Ask, Picker};
use crate::iso_worker::{Drawn, IsoOf, IsoWorker, Message};
use crate::map_layers::{Draw, draw_order};
use crate::map_screen::{Progress, pixel_area, points, wheel_levels};
use crate::map_worker::SharedPacks;
use crate::opening::World;
use crate::shelf::{Place, Shelf};
use crate::status::{Under, status};
use crate::theme;
use crate::view::MapView;

mod side;
#[cfg(test)]
mod tests;

/// The most tiles the window holds, unless the view needs more.
const TILES: usize = 128;
/// The first side looked from.
const FIRST_YAW: u16 = 135;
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
}

/// What the screen of the world gives to draw the view.
pub struct Ground<'a> {
    /// The dimension on screen.
    pub dim: Dimension,
    /// Its height cut.
    pub cut: Option<i32>,
    /// The block area of its chunks.
    pub bounds: [i32; 4],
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
    gpu: gpu::Gpu,
    ctx: egui::Context,
    yaw: u16,
    ticks: f64,
    samples: u32,
    /// The point of the world that was put in the middle.
    focus: [f64; 3],
    /// The level and origin of the view while `focus` is in its middle.
    anchor: Option<(MapLevel, [i64; 2])>,
    entering: Option<Enter>,
    entered: bool,
    view: Option<MapView>,
    wheel: f64,
    /// Started when the tab is first shown.
    worker: Option<(IsoWorker, Receiver<Message>)>,
    picker: Option<Picker>,
    shelf: Shelf<gpu::SharedImage, TextureId, IsoOf>,
    too_large: HashSet<Place<IsoOf>>,
    /// The picture last drawn.
    of: Option<IsoOf>,
    /// The steps taken over from the worker.
    steps: u64,
    /// The last request.
    sent: Option<(IsoOf, Vec<TileKey>, bool)>,
    /// The time strip is being dragged.
    strip_held: bool,
    progress: Progress,
    /// The sky of the time of day last drawn by the worker.
    sky: Color32,
    error: Option<String>,
    /// The area on screen in physical pixels: left and top.
    corner: [f32; 2],
    /// The point last asked about under the pointer, and its answer.
    asked_pointer: Option<(IsoOf, [f64; 2])>,
    pointer: Option<(IsoOf, Option<IsoHit>)>,
    /// The same for the middle of the view.
    asked_middle: Option<(IsoOf, [f64; 2])>,
    middle: Option<(IsoOf, [f64; 2], Option<IsoHit>)>,
    /// What the heights of the scale were asked for, and the columns counted at each height.
    asked_tops: Option<(IsoOf, MapLevel, [i64; 2])>,
    counts: Vec<u32>,
    /// The questions not yet answered.
    open_asks: u8,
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
            gpu,
            ctx,
            yaw: kept.map_or(FIRST_YAW, |k| k.yaw),
            ticks: kept.map_or(FIRST_TICKS, |k| k.ticks),
            samples: ISO_SAMPLES,
            focus: kept.map_or([f64::NAN; 3], |k| k.focus),
            anchor: None,
            entering: None,
            entered: false,
            view: None,
            wheel: 0.0,
            worker: None,
            picker: None,
            shelf: Shelf::new(TILES),
            too_large: HashSet::new(),
            of: None,
            steps: 0,
            sent: None,
            strip_held: false,
            progress: Progress::default(),
            sky: theme::BACKGROUND,
            error: None,
            corner: [0.0; 2],
            asked_pointer: None,
            pointer: None,
            asked_middle: None,
            middle: None,
            asked_tops: None,
            counts: Vec::new(),
            open_asks: 0,
        }
    }

    /// What is kept when the world is left.
    pub fn kept(&self) -> IsoKept {
        IsoKept {
            yaw: self.yaw,
            ticks: self.ticks,
            focus: self.focus,
        }
    }

    /// Sets the samples of a finished tile.
    pub fn set_samples(&mut self, samples: u32) {
        self.samples = samples;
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

    /// The level and the block column in the middle, for the map.
    pub fn place(&self) -> Option<(MapLevel, [f64; 2])> {
        let view = self.view.as_ref()?;
        if !self.entered || self.entering.is_some() {
            return None;
        }
        let focus = self.focus_now(view);
        Some((view.level(), [focus[0], focus[2]]))
    }

    /// Stops drawing until the tab is shown again.
    pub fn leave(&mut self) {
        self.entered = false;
        self.entering = None;
        self.strip_held = false;
        self.progress.reset();
        if let (Some((worker, _)), Some(of)) = (&self.worker, self.of) {
            worker.want(of, Vec::new(), false, self.steps);
        }
        self.sent = None;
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
        let pixel =
            view.level().blocks_per_pixel() as f64 / view.level().pixels_per_block() as f64;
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
        let Some(view) = &self.view else {
            return;
        };
        let focus = self.focus_now(view);
        self.yaw = (self.yaw + by) % 360;
        self.centre_on(focus);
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
    pub fn input(&mut self, ui: &mut egui::Ui, area: Rect, bounds: [i32; 4]) {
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
        let around = plane_bounds(self.plane(), bounds);
        let Some(view) = &mut self.view else {
            return;
        };
        // Not in the order of Tab.
        let response = ui.interact(area, egui::Id::unique("isometric"), Sense::DRAG);
        // A press on the picture takes the focus off a button.
        if response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(held) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(held));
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
        if let Some(at) = pointer.filter(|&p| area.contains(p)) {
            let steps = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if steps != 0 {
                let at = [at.x * ppp - self.corner[0], at.y * ppp - self.corner[1]];
                view.zoom(steps, at, now);
                view.keep_near(around);
            }
        }
    }

    /// Takes over what the worker and the picker have made; textures to free go to `freed`.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        while let Some((_, messages)) = &self.worker {
            let message = match messages.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.error.get_or_insert_with(|| STOPPED.to_string());
                    break;
                }
            };
            match message {
                Message::Step {
                    of,
                    tiles,
                    missing,
                    sky: [r, g, b],
                } => {
                    self.sky = Color32::from_rgb(r, g, b);
                    self.put(render, of, tiles, missing);
                }
                Message::Failed(e) => self.error = Some(e),
            }
        }
        while let Some(answer) = self.picker.as_ref().and_then(Picker::answer) {
            self.open_asks = self.open_asks.saturating_sub(1);
            match answer {
                Answer::Pointer(of, hit) => self.pointer = Some((of, hit)),
                Answer::Middle(of, uv, hit) => self.middle = Some((of, uv, hit)),
                Answer::Tops(tops) => self.count(&tops),
            }
        }
        if let (Some(view), Some(of)) = (&self.view, self.of) {
            let keep: Vec<Place<IsoOf>> = view.wanted(None).into_iter().map(|k| (of, k)).collect();
            self.shelf.trim(&keep);
        }
        freed.append(&mut self.shelf.take_freed());
    }

    fn put(
        &mut self,
        render: &RenderState,
        of: IsoOf,
        tiles: Vec<(TileKey, Drawn)>,
        missing: usize,
    ) {
        self.steps += 1;
        // While the time changes, the picture of a moment ago is better than none.
        let late = self
            .of
            .filter(|&now| now != of && now.same_plane(&of) && now.cut == of.cut);
        for (key, drawn) in tiles {
            let (image, finished) = match &drawn {
                Drawn::Partly(image) => (Some(image), false),
                Drawn::Finished(image) => (image.as_ref(), late.is_none()),
                Drawn::TooLarge => (None, late.is_none()),
            };
            let place = (late.unwrap_or(of), key);
            if late.is_none() && matches!(drawn, Drawn::TooLarge) {
                self.too_large.insert(place);
            }
            self.shelf.put(place, image, finished, |t| {
                render.renderer.write().register_native_texture(
                    &render.device,
                    t.view(),
                    wgpu::FilterMode::Nearest,
                )
            });
        }
        if late.is_none() && self.of == Some(of) {
            if self.progress.missing != Some(missing) {
                // There are new region files to ask.
                self.asked_pointer = None;
                self.asked_middle = None;
                self.asked_tops = None;
            }
            self.progress.missing = Some(missing);
        }
    }

    /// Counts the top blocks of the sample columns for the scale.
    fn count(&mut self, tops: &[i32]) {
        let Some(of) = self.of else {
            return;
        };
        let (min, max) = column::range(of.dim());
        self.counts = vec![0; (max - min + 1) as usize];
        for &y in tops.iter().filter(|y| (min..=max).contains(y)) {
            self.counts[(y - min) as usize] += 1;
        }
    }

    fn ask(&mut self, ask: Ask) {
        let picker = self
            .picker
            .get_or_insert_with(|| Picker::start(Arc::clone(&self.world), self.ctx.clone()));
        picker.ask(ask);
        self.open_asks = self.open_asks.saturating_add(1).min(3);
    }

    /// The status bar; its buttons zoom at the middle of the view.
    pub fn status(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        bounds: [i32; 4],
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
        let around = plane_bounds(self.plane(), bounds);
        let Some(view) = &mut self.view else {
            return;
        };
        let steps = status(ui, areas.status, view.level(), under, drawn);
        if steps != 0 {
            let middle = view.size().map(|n| n as f32 / 2.0);
            view.zoom(steps, middle, now);
            view.keep_near(around);
            ui.ctx().request_repaint();
        }
    }

    /// Draws the view and asks for what it lacks; true while something is still changing.
    /// With `rendering` the card belongs to the render queue.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        bar: Rect,
        ground: &Ground,
        rendering: bool,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        let (size, clip) = self.screen(ppp, area);
        if let Some(text) = self.error.clone() {
            ui.painter().rect_filled(area, 0.0, Color32::BLACK);
            message(ui, area, &text, theme::TEXT);
            drawn.push(text);
            return false;
        }
        if size.contains(&0) || self.view.is_none() {
            return false;
        }
        // Another dimension was just chosen; its place is taken in the next frame.
        if self.entering.is_some() {
            return true;
        }
        let of = IsoOf::new(ground.dim, ground.cut, self.yaw, self.ticks, self.samples);
        match self.of {
            // Only the light changed: the old picture stays until the new one is there.
            Some(old) if old != of && old.same_plane(&of) && old.cut == of.cut => {
                self.shelf.rename(old, of);
            }
            Some(old) if old != of => {
                self.progress.reset();
                self.counts.clear();
            }
            _ => {}
        }
        self.of = Some(of);
        self.shelf.show(of);

        let plane = self.plane();
        let Some(view) = &self.view else {
            return false;
        };
        let wanted = view.wanted(None);
        let unfinished: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| !self.shelf.finished((of, k)))
            .collect();
        let complete = unfinished.is_empty();
        let too_dense = wanted.iter().any(|&k| self.too_large.contains(&(of, k)));

        let painter = ui.painter().with_clip_rect(clip);
        let sky = self.sky;
        painter.rect_filled(clip, 0.0, sky);
        let place = |r| points(r, self.corner, ppp);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // Land still being read, as a flat sheet on the ground.
        if let Some((texture, [x0, z0, x1, z1])) = ground.shape {
            let mut mesh = Mesh::with_texture(texture.id());
            let corners = [(x0, z0, 0, 0), (x1, z0, 1, 0), (x1, z1, 1, 1), (x0, z1, 0, 1)];
            for (x, z, u, v) in corners {
                let on_plane = plane.to_plane([f64::from(*x), GROUND, f64::from(*z)]);
                let [px, py] = view.pixel_of(on_plane, now);
                let at = place([px, py, px, py]).min;
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: at,
                    uv: pos2(u as f32, v as f32),
                    color: Color32::WHITE,
                });
            }
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            painter.add(Shape::mesh(mesh));
        }
        let previous = self.shelf.previous().filter(|p| p.same_plane(&of));
        let order = draw_order(
            self.shelf.places(),
            self.shelf.finished_places(),
            of,
            previous,
            view,
            !complete,
            now,
        );
        for draw in order {
            match draw {
                Draw::Blank(key) => {
                    // A mesh has the same edges as the tile's picture.
                    let mut blank = Mesh::default();
                    blank.add_colored_rect(place(view.tile_rect(key, now)), sky);
                    painter.add(blank);
                }
                Draw::Tile(at) => {
                    if let Some(texture) = self.shelf.texture(at) {
                        let rect = place(view.tile_rect(at.1, now));
                        painter.image(texture, rect, uv, Color32::WHITE);
                        self.shelf.drawn(at);
                    }
                }
            }
        }
        if too_dense {
            message(ui, area, TOO_DENSE, theme::QUIET);
            drawn.push(TOO_DENSE.to_string());
        }

        let moving = view.moving(now);
        let level = view.level();
        let origin = view.origin();
        let centre = view.centre();
        let anchored = self.anchor == Some((level, origin));
        // The picture as it rests: the columns for the scale and the block in the middle.
        if !moving {
            let tops = (of, level, origin);
            if self.asked_tops != Some(tops) {
                self.asked_tops = Some(tops);
                let columns = sample_columns(plane, view, now);
                self.ask(Ask::Tops(of, columns));
            }
            if !anchored && self.asked_middle != Some((of, centre)) {
                self.asked_middle = Some((of, centre));
                self.ask(Ask::Middle(of, centre));
            }
        }

        let quick = self.strip_held || rendering;
        let request = (of, unfinished, quick);
        if self.sent.as_ref() != Some(&request) {
            let (worker, _) = self.worker.get_or_insert_with(|| {
                IsoWorker::start(
                    Arc::clone(&self.world),
                    Arc::clone(&self.packs),
                    self.gpu.clone(),
                    self.ctx.clone(),
                )
            });
            worker.want(of, request.1.clone(), quick, self.steps);
            self.sent = Some(request);
        }
        self.progress
            .show(ui, bar, complete || self.progress.missing == Some(0), now);

        if moving {
            ctx.request_repaint();
        }
        moving || !complete || self.strip_held || self.open_asks > 0
    }

    /// The line a script prints for a screenshot.
    pub fn line(&self) -> Option<String> {
        let view = self.view.as_ref()?;
        let of = self.of?;
        let cut = of.cut.map_or("none".to_string(), |y| y.to_string());
        let [x, z] = view.origin();
        let [w, h] = view.size();
        Some(format!(
            "iso {} cut {cut} yaw {} time {} level {}/{} origin {x} {z} area {} {} {w} {h}",
            project::dimension_name(of.dim()),
            of.yaw,
            self.ticks,
            view.level().blocks_per_pixel(),
            view.level().pixels_per_block(),
            self.corner[0],
            self.corner[1],
        ))
    }

    /// Ends the drawing; returns the worker, which goes on for a moment, and the textures to
    /// free.
    pub fn close(mut self) -> (Option<IsoWorker>, Vec<TextureId>) {
        let worker = self.worker.take().map(|(worker, _)| {
            worker.stop();
            worker
        });
        self.shelf.clear();
        (worker, self.shelf.take_freed())
    }
}

/// The area of the plane that holds the ground of the block area `[x0, z0, x1, z1]`.
fn plane_bounds(plane: IsoPlane, [x0, z0, x1, z1]: [i32; 4]) -> [i32; 4] {
    let corners = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)]
        .map(|(x, z)| plane.to_plane([f64::from(x), GROUND, f64::from(z)]));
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

/// The columns of the ground under points spread over the view.
fn sample_columns(plane: IsoPlane, view: &MapView, now: f64) -> Vec<[i32; 2]> {
    let [width, height] = view.size().map(|n| n as f32);
    let step = |i: u32, side: f32| (i as f32 + 0.5) * side / SAMPLES as f32;
    (0..SAMPLES)
        .flat_map(|j| (0..SAMPLES).map(move |i| [step(i, width), step(j, height)]))
        .map(|at| {
            let p = plane.at_height(view.point_at(at, now), GROUND);
            [p[0].floor() as i32, p[2].floor() as i32]
        })
        .collect()
}
