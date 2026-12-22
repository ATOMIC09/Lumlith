//! The map of an opened world: what is asked of the worker, pan, zoom and drawing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, Color32, CursorIcon, Event, MouseWheelUnit, Pos2, Rect, Sense, TextureId, TextureOptions,
    pos2, vec2,
};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::{MapLevel, TileKey};
use project::{SceneBox, Tile};
use world::{ChunkPos, Dimension, RegionPos};

use crate::box_view;
use crate::column::{self, Cut, Places};
use crate::map_worker::{MapOf, MapWorker, Message, SharedPacks};
use crate::opening::World;
use crate::render_box::{BlockRect, Boxes, RenderBox, part_at};
use crate::save::{self, Saved};
use crate::shelf::{Place, Shelf, Tops};
use crate::status::{Under, status};
use crate::theme;
use crate::view::MapView;

/// Points of wheel movement that make one level.
const POINTS_PER_LEVEL: f64 = 50.0;
/// Seconds parts may be missing before the progress line shows.
const PROGRESS_AFTER: f64 = 0.3;
/// The most chunks along a side of the shape texture.
const SHAPE_SIDE: i64 = 4096;
/// Said when the worker ends without a word.
const STOPPED: &str = "The map could not be drawn. Go back and open the world again.";

/// What the heights of the scale were counted from: blocks, map and the tops held.
type HeightsOf = ([i32; 4], MapOf, u64);

/// How a world was left, to be shown so again.
pub struct Kept {
    of: MapOf,
    level: MapLevel,
    centre: [f64; 2],
    /// The height cuts of the other dimensions.
    cuts: HashMap<Dimension, Option<i32>>,
    places: Places,
    boxes: Boxes,
}

/// The map of the world on screen.
pub struct MapScreen {
    world: Arc<World>,
    /// The world's name.
    name: String,
    scenes_dir: Option<PathBuf>,
    /// The last save of a scene.
    saved: Option<Saved>,
    /// The path of a saved scene, for a script to print.
    printed: Option<PathBuf>,
    /// Where the world's name has to end in the top bar.
    name_end: Option<f32>,
    /// The level and place to open at.
    resume: Option<(MapLevel, [f64; 2])>,
    /// What the box's heights were last made to follow.
    followed: Option<(RenderBox, MapOf, u64)>,
    of: MapOf,
    /// The dimensions the world has.
    dims: Vec<Dimension>,
    /// The height cuts of the dimensions not on screen.
    cuts: HashMap<Dimension, Option<i32>>,
    places: Places,
    cut: Cut,
    /// The render boxes of the dimensions.
    boxes: Boxes,
    heights: Option<(HeightsOf, Vec<u32>)>,
    spawn: Option<[i32; 2]>,
    /// The chunks of the dimension and its block area.
    chunks: Vec<ChunkPos>,
    bounds: [i32; 4],
    shape: Option<(egui::TextureHandle, [i32; 4])>,
    view: Option<MapView>,
    /// Wheel movement that has not yet made a level.
    wheel: f64,
    shelf: Shelf<gpu::MapTile, TextureId>,
    tops: Tops,
    worker: MapWorker,
    messages: Receiver<Message>,
    /// The steps taken over from the worker.
    steps: u64,
    /// The last request.
    sent: Option<(MapOf, Vec<TileKey>)>,
    error: Option<String>,
    progress: Progress,
    /// The area on screen in physical pixels: left and top.
    corner: [f32; 2],
}

/// How far the missing parts of the view have come.
#[derive(Default)]
struct Progress {
    missing: Option<usize>,
    peak: usize,
    since: Option<f64>,
}

impl MapScreen {
    /// Starts the worker of the world `name`, shown as `kept` says, if it was open before.
    pub fn new(
        world: Arc<World>,
        name: String,
        scenes_dir: Option<PathBuf>,
        kept: Option<Kept>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
    ) -> MapScreen {
        let source = world.open.source();
        let mut dims = source.dimensions();
        dims.retain(|&d| matches!(source.bounds(d), Ok(Some(_))));
        dims.sort_unstable();
        let dim = dims.first().copied().unwrap_or(Dimension::Overworld);
        let spawn = world.open.spawn();
        let (worker, messages) = MapWorker::start(Arc::clone(&world), packs, gpu, ctx);
        let mut screen = MapScreen {
            world,
            name,
            scenes_dir,
            saved: None,
            printed: None,
            name_end: None,
            resume: None,
            followed: None,
            of: MapOf { dim, cut: None },
            dims,
            cuts: HashMap::new(),
            places: Places::default(),
            cut: Cut::default(),
            boxes: Boxes::default(),
            heights: None,
            spawn,
            chunks: Vec::new(),
            bounds: [0; 4],
            shape: None,
            view: None,
            wheel: 0.0,
            shelf: Shelf::new(),
            tops: Tops::default(),
            worker,
            messages,
            steps: 0,
            sent: None,
            error: None,
            progress: Progress::default(),
            corner: [0.0; 2],
        };
        if let Some(kept) = kept.filter(|k| screen.dims.contains(&k.of.dim)) {
            screen.of = kept.of;
            screen.cuts = kept.cuts;
            screen.places = kept.places;
            screen.boxes = kept.boxes;
            screen.resume = Some((kept.level, kept.centre));
        }
        screen.load();
        screen
    }

    /// The same for every way of opening the world.
    pub fn key(&self) -> &Path {
        &self.world.key
    }

    /// Where the world's name has to end, where the top bar holds more than the name.
    pub fn name_end(&self) -> Option<f32> {
        self.name_end
    }

    /// The path of a scene saved since the last call.
    pub fn take_saved(&mut self) -> Option<PathBuf> {
        self.printed.take()
    }

    /// Reads where the chunks of the dimension on screen are.
    fn load(&mut self) {
        let source = self.world.open.source();
        self.chunks = match source.chunks(self.of.dim) {
            Ok(chunks) => chunks,
            Err(e) => {
                self.error = Some(e.to_string());
                Vec::new()
            }
        };
        self.bounds = match source.bounds(self.of.dim) {
            Ok(Some(b)) => [
                b.min.x * 16,
                b.min.z * 16,
                (b.max.x + 1) * 16,
                (b.max.z + 1) * 16,
            ],
            _ => [0; 4],
        };
    }

    /// Goes to another dimension, at the matching place.
    fn switch(&mut self, ctx: &egui::Context, to: Dimension) {
        self.finish_fields();
        let Some(view) = &self.view else {
            return;
        };
        let centre = self.places.go(self.of.dim, view.centre(), to);
        self.cuts.insert(self.of.dim, self.of.cut);
        self.of = MapOf {
            dim: to,
            cut: self.cuts.get(&to).copied().flatten(),
        };
        self.load();
        self.shape = shape_texture(ctx, &self.chunks);
        let Some(view) = &mut self.view else {
            return;
        };
        view.centre_on(centre);
        let block = centre.map(|c| c.floor() as i32);
        if let Some(nearest) = unseen_target(&self.chunks, view.area(), block) {
            view.centre_on(nearest.map(f64::from));
        }
    }

    /// Hides the blocks above `y`; the highest height of the dimension hides none.
    fn apply_cut(&mut self, y: i32) {
        self.of.cut = (y < column::range(self.of.dim).1).then_some(y);
    }

    /// Ends the editing of the scale's fields, keeping what they hold.
    fn finish_fields(&mut self) {
        let dim = self.of.dim;
        let mut held = self.boxes.get(dim);
        if let Some(y) = self.cut.finish(column::range(dim), held.as_mut()) {
            self.apply_cut(y);
        }
        if let Some(held) = held {
            self.boxes.set(dim, held);
        }
    }

    /// Takes Escape if a height field or the render box has a use for it.
    pub fn escape(&mut self) -> bool {
        self.boxes.escape(self.cut.editing())
    }

    /// Takes over what the worker has made. Called before anything is drawn; the textures
    /// to free go to `freed`.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        loop {
            let message = match self.messages.try_recv() {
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
                    tops,
                    missing,
                } => {
                    self.steps += 1;
                    for (key, tile) in tiles {
                        let (tile, finished) = match &tile {
                            Tile::Waiting => continue,
                            Tile::Partly(t) => (Some(t), false),
                            Tile::Finished(t) => (t.as_ref(), true),
                        };
                        self.shelf.put((of, key), tile, finished, |t| {
                            render.renderer.write().register_native_texture(
                                &render.device,
                                t.view(),
                                wgpu::FilterMode::Nearest,
                            )
                        });
                    }
                    for (region, heights) in tops {
                        self.tops.put(of, region, heights);
                    }
                    if of == self.of {
                        self.progress.missing = Some(missing);
                    }
                }
                Message::Failed(e) => self.error = Some(e),
            }
        }
        if let Some(view) = &self.view {
            let keep: Vec<Place> = view
                .wanted(None)
                .into_iter()
                .map(|k| (self.of, k))
                .collect();
            self.shelf.trim(&keep);
        }
        freed.append(&mut self.shelf.take_freed());
    }

    /// Ends the map; returns the worker, which goes on for a moment, the textures to free and
    /// how the world was left, if it was shown at all.
    pub fn close(mut self) -> (MapWorker, Vec<TextureId>, Option<Kept>) {
        self.finish_fields();
        self.boxes.stop();
        self.worker.stop();
        self.shelf.clear();
        let shown = self.view.as_ref().map(|v| (v.level(), v.centre()));
        let kept = shown.or(self.resume).map(|(level, centre)| Kept {
            of: self.of,
            level,
            centre,
            cuts: self.cuts,
            places: self.places,
            boxes: self.boxes,
        });
        (self.worker, self.shelf.take_freed(), kept)
    }

    /// Moves and draws the map with its column and status bar in `below`, under the top bar
    /// `bar`; true while something is still changing.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        below: Rect,
        bar: Rect,
        packs: &SharedPacks,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let areas = Areas::of(below);
        let area = areas.map;
        areas.paint(ui.painter());
        self.name_end = None;
        let response = ui.interact(area, egui::Id::unique("map"), Sense::drag());
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);

        let failed = match (&self.error, packs.get()) {
            (_, Some(Err(e))) => Some(e.clone()),
            (Some(e), _) => Some(e.clone()),
            _ => None,
        };
        if let Some(text) = failed {
            self.cut = Cut::default();
            self.boxes.stop();
            message(ui, area, &text);
            drawn.push(text);
            return false;
        }

        // Whole physical pixels, so that a resting tile covers 512 screen pixels.
        let corner = [(area.left() * ppp).ceil(), (area.top() * ppp).ceil()];
        let size = [
            (area.right() * ppp - corner[0]).floor().max(0.0) as u32,
            (area.bottom() * ppp - corner[1]).floor().max(0.0) as u32,
        ];
        self.corner = corner;
        if size.contains(&0) {
            return false;
        }
        let now = ctx.input(|i| i.time);
        if self.view.is_none() {
            let view = first_view(self.resume, self.spawn, self.bounds, &self.chunks, size);
            self.view = Some(view);
            self.shape = shape_texture(&ctx, &self.chunks);
        }
        let Some(view) = &mut self.view else {
            return false;
        };
        view.resize(size);
        // The part of the area the map is drawn on.
        let clip = Rect::from_min_size(
            pos2(corner[0] / ppp, corner[1] / ppp),
            vec2(size[0] as f32, size[1] as f32) / ppp,
        );
        // The box's button does not move the map.
        let holding = self.boxes.holding();

        // The press frame's movement is from wherever the pointer was before.
        let panning = (response.dragged() || response.drag_stopped()) && !holding;
        if panning && !response.drag_started() {
            let delta = ctx.input(|i| i.pointer.delta()) * ppp;
            if delta != egui::Vec2::ZERO {
                view.drag([delta.x, delta.y]);
                view.keep_near(self.bounds);
            }
        }
        if response.dragged() && !holding {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if let Some(at) = pointer.filter(|&p| area.contains(p)) {
            let steps = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if steps != 0 {
                let at = [at.x * ppp - corner[0], at.y * ppp - corner[1]];
                view.zoom(steps, at, now);
                view.keep_near(self.bounds);
            }
        }
        self.box_input(&response, clip, now);

        self.column_ui(ui, areas.side, drawn);
        self.status_ui(ui, areas.status, area, now, drawn);
        // After the column, so that the scene has the heights just typed.
        self.save_ui(ui, bar, drawn);
        let Some(view) = &mut self.view else {
            return false;
        };
        if self.sent.as_ref().is_some_and(|s| s.0 != self.of) {
            self.progress = Progress::default();
        }

        self.shelf.show(self.of);
        let wanted = view.wanted(None);
        let unfinished: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| !self.shelf.finished((self.of, k)))
            .collect();
        let complete = unfinished.is_empty();

        let painter = ui.painter().with_clip_rect(clip);
        let place = |r| points(r, corner, ppp);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some((texture, blocks)) = &self.shape {
            let rect = place(view.rect(*blocks, now));
            painter.image(texture.id(), rect, uv, Color32::WHITE);
        }
        let previous = self.shelf.previous();
        let order = draw_order(
            self.shelf.places(),
            self.shelf.finished_places(),
            self.of,
            previous,
            view,
            !complete,
            now,
        );
        for draw in order {
            match draw {
                Draw::Black(key) => {
                    // A mesh has the same edges as the tile's picture.
                    let mut black = egui::Mesh::default();
                    black.add_colored_rect(place(view.tile_rect(key, now)), Color32::BLACK);
                    painter.add(black);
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
        if let Some(held) = self.boxes.get(self.of.dim) {
            let area = held.area;
            let shape = place(view.rect(blocks(area), now));
            let shade = self.boxes.changing();
            box_view::paint(&painter, clip, shape, area.size(), shade, drawn);
        }

        let request = (self.of, unfinished);
        if self.sent.as_ref() != Some(&request) {
            self.worker.want(request.0, request.1.clone(), self.steps);
            self.sent = Some(request);
        }

        if complete {
            self.progress = Progress::default();
        } else {
            let since = *self.progress.since.get_or_insert(now);
            let missing = self.progress.missing;
            self.progress.peak = self.progress.peak.max(missing.unwrap_or(0));
            if now - since > PROGRESS_AFTER {
                let width = bar.width() * share(missing, self.progress.peak);
                let line = Rect::from_min_size(
                    bar.left_bottom() - vec2(0.0, theme::PROGRESS_HEIGHT),
                    vec2(width, theme::PROGRESS_HEIGHT),
                );
                ui.painter().rect_filled(line, 0.0, theme::ACCENT);
            } else {
                ctx.request_repaint_after_secs((PROGRESS_AFTER - (now - since)) as f32 + 0.01);
            }
        }
        let moving = view.moving(now);
        if moving {
            ctx.request_repaint();
        }
        moving || !complete || self.cut.waiting()
    }

    /// What the left button and the pointer do to the render box on the map at `clip`.
    fn box_input(&mut self, response: &egui::Response, clip: Rect, now: f64) {
        let Some(view) = &self.view else {
            return;
        };
        let ctx = &response.ctx;
        let ppp = ctx.pixels_per_point();
        let corner = self.corner;
        let point = |p: Pos2| view.point_at([p.x * ppp - corner[0], p.y * ppp - corner[1]], now);
        let shape = |boxes: &Boxes| {
            let held = boxes.get(self.of.dim)?;
            Some(points(view.rect(blocks(held.area), now), corner, ppp))
        };
        let (pointer, origin, pressed, down) = ctx.input(|i| {
            let p = &i.pointer;
            (
                p.latest_pos(),
                p.press_origin(),
                p.primary_pressed(),
                p.primary_down(),
            )
        });
        if pressed
            && response.is_pointer_button_down_on()
            && let Some(at) = origin.filter(|&p| clip.contains(p))
        {
            let part = shape(&self.boxes).and_then(|s| part_at(s, clip, at));
            self.boxes.press(self.of.dim, at, point(at), part);
        }
        if let Some(at) = pointer {
            self.boxes.drag(at, point(at));
        }
        if !down {
            self.boxes.release();
        }
        let cursor = if self.boxes.holding() {
            self.boxes.cursor()
        } else {
            pointer
                .filter(|&p| response.hovered() && !response.dragged() && clip.contains(p))
                .and_then(|at| {
                    if self.boxes.drawing() {
                        return Some(CursorIcon::Crosshair);
                    }
                    let part = part_at(shape(&self.boxes)?, clip, at)?;
                    Some(part.cursor())
                })
        };
        if let Some(cursor) = cursor {
            ctx.set_cursor_icon(cursor);
        }
    }

    /// The dimension segments, the box button and the height scale.
    fn column_ui(&mut self, ui: &mut egui::Ui, side: Rect, drawn: &mut Vec<String>) {
        let mut region = side.shrink(theme::SIDE_PADDING);
        if self.dims.len() > 1 {
            let rect = Rect::from_min_size(region.min, vec2(region.width(), 36.0));
            region.min.y = rect.bottom() + 24.0;
            if let Some(to) = column::segments(ui, rect, &self.dims, self.of.dim, drawn) {
                let ctx = ui.ctx().clone();
                self.switch(&ctx, to);
                ctx.request_repaint();
            }
        }
        let button = Rect::from_min_size(region.min, vec2(region.width(), 36.0));
        region.min.y = button.bottom() + 24.0;
        let drawing = self.boxes.drawing();
        let has_box = self.boxes.get(self.of.dim).is_some();
        if box_view::button(ui, button, drawing, has_box, drawn) {
            self.boxes.toggle();
            ui.ctx().request_repaint();
        }
        let Some(view) = &self.view else {
            return;
        };
        let range = column::range(self.of.dim);
        let of = self.of;
        let key = (view.area(), of, self.tops.version());
        if self.heights.as_ref().is_none_or(|h| h.0 != key) {
            let tops = &mut self.tops;
            let uncut = MapOf { cut: None, ..of };
            let counts = column::heights(key.0, range, |region| {
                let held = tops.get(uncut, region).or_else(|| tops.get(of, region));
                held.map(|h| h.tops)
            });
            self.heights = Some((key, counts));
        }
        let counts = self.heights.as_ref().map_or(&[][..], |h| &h.1);
        let applied = of.cut.unwrap_or(range.1);
        // A box being drawn has no lines yet; one being changed keeps its heights.
        let mut held = self.boxes.get(of.dim);
        if self.boxes.drawing_new() {
            held = None;
        } else if let Some(held) = &mut held
            && !self.boxes.changing()
        {
            let version = self.tops.version();
            if self.followed != Some((*held, of, version)) {
                let tops = &mut self.tops;
                let uncut = MapOf { cut: None, ..of };
                held.follow(of.cut, range, |region| {
                    tops.get(uncut, region).or_else(|| tops.get(of, region))
                });
                self.boxes.set(of.dim, *held);
                self.followed = Some((*held, of, version));
            }
        }
        let before = held;
        let cut = self
            .cut
            .ui(ui, region, range, applied, counts, held.as_mut(), drawn);
        if held != before
            && let Some(held) = held
        {
            self.boxes.set(of.dim, held);
        }
        if let Some(y) = cut {
            self.apply_cut(y);
            ui.ctx().request_repaint();
        }
    }

    /// The top bar's button that saves the box's scene, and what became of the last save.
    fn save_ui(&mut self, ui: &mut egui::Ui, bar: Rect, drawn: &mut Vec<String>) {
        let dim = self.of.dim;
        let Some(held) = self.boxes.get(dim).filter(|_| !self.boxes.drawing_new()) else {
            return;
        };
        let note = self
            .saved
            .as_ref()
            .filter(|s| s.is_of(dim, held.scene_box()))
            .map(Saved::note);
        let note = note.as_ref().map(|(text, colour)| (text.as_str(), *colour));
        let (clicked, end) = box_view::save_button(ui, bar, note, drawn);
        self.name_end = Some(end);
        if !clicked {
            return;
        }
        self.finish_fields();
        let Some(held) = self.boxes.get(dim) else {
            return;
        };
        let saved = save::save(
            self.scenes_dir.as_deref(),
            &self.world.named,
            &self.name,
            dim,
            held.scene_box(),
        );
        self.printed = saved.path().map(Path::to_path_buf);
        self.saved = Some(saved);
        ui.ctx().request_repaint();
    }

    /// The status bar; its buttons zoom at the middle of the map.
    fn status_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        map: Rect,
        now: f64,
        drawn: &mut Vec<String>,
    ) {
        let ppp = ui.ctx().pixels_per_point();
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let Some(view) = &mut self.view else {
            return;
        };
        let under = pointer.filter(|&p| map.contains(p)).map(|p| {
            let at = [p.x * ppp - self.corner[0], p.y * ppp - self.corner[1]];
            let [x, z] = view.block_at(at, now);
            let region = RegionPos {
                x: x.div_euclid(512),
                z: z.div_euclid(512),
            };
            let tops = self.tops.get(self.of, region);
            let y = tops.and_then(|t| column::top_at(&t.tops, [x, z]));
            Under { x, y, z }
        });
        let steps = status(ui, bar, view.level(), under, drawn);
        if steps != 0 {
            let middle = view.size().map(|n| n as f32 / 2.0);
            view.zoom(steps, middle, now);
            view.keep_near(self.bounds);
            ui.ctx().request_repaint();
        }
    }

    /// The lines a script prints for a screenshot.
    pub fn line(&self) -> Option<String> {
        let view = self.view.as_ref()?;
        let cut = self.of.cut.map_or("none".to_string(), |y| y.to_string());
        let [x, z] = view.origin();
        let [w, h] = view.size();
        let held = self.boxes.get(self.of.dim);
        let held = held.map_or("none".to_string(), |b| box_text(b.scene_box()));
        Some(format!(
            "map {} cut {cut} level {}/{} origin {x} {z} area {} {} {w} {h}\nbox {held}",
            project::dimension_name(self.of.dim),
            view.level().blocks_per_pixel(),
            view.level().pixels_per_block(),
            self.corner[0],
            self.corner[1],
        ))
    }
}

/// The corners of a box as a script's line has them.
fn box_text(held: SceneBox) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (held.min, held.max);
    format!("{x0} {y0} {z0} {x1} {y1} {z1}")
}

/// A block area as `[x0, z0, x1, z1]`.
fn blocks(area: BlockRect) -> [i32; 4] {
    [area.min[0], area.min[1], area.max[0], area.max[1]]
}

/// The place in points of `[left, top, right, bottom]` in pixels of the map, which begins at
/// the screen pixel `corner`.
fn points(r: [f64; 4], corner: [f32; 2], ppp: f32) -> Rect {
    let point = |x: f64, y: f64| pos2((corner[0] + x as f32) / ppp, (corner[1] + y as f32) / ppp);
    Rect::from_min_max(point(r[0], r[1]), point(r[2], r[3]))
}

/// The parts of the screen below the top bar.
struct Areas {
    map: Rect,
    status: Rect,
    side: Rect,
}

impl Areas {
    fn of(below: Rect) -> Areas {
        let side_left = below.right() - theme::SIDE_WIDTH;
        let status_top = below.bottom() - theme::STATUS_HEIGHT;
        // A line of 1 lies between areas.
        let left_right = side_left - 1.0;
        Areas {
            map: Rect::from_min_max(below.min, pos2(left_right, status_top - 1.0)),
            status: Rect::from_min_max(
                pos2(below.left(), status_top),
                pos2(left_right, below.bottom()),
            ),
            side: Rect::from_min_max(pos2(side_left, below.top()), below.max),
        }
    }

    /// The backgrounds and the lines between them.
    fn paint(&self, painter: &egui::Painter) {
        painter.rect_filled(self.side, 0.0, theme::SIDE);
        painter.rect_filled(self.status, 0.0, theme::BAR);
        let across = Rect::from_min_max(self.map.left_bottom(), self.status.right_top());
        painter.rect_filled(across, 0.0, theme::LINE);
        let down = Rect::from_min_max(
            pos2(self.map.right(), self.side.top()),
            self.side.left_bottom(),
        );
        painter.rect_filled(down, 0.0, theme::LINE);
    }
}

/// A plain text in the middle of the map area.
fn message(ui: &egui::Ui, area: Rect, text: &str) {
    let painter = ui.painter();
    let galley = painter.layout(
        text.to_string(),
        egui::FontId::proportional(14.0),
        theme::TEXT,
        (area.width() - 64.0).max(0.0),
    );
    let at: Pos2 = area.center() - galley.size() / 2.0;
    painter.galley(at.round(), galley, theme::TEXT);
}

/// The whole levels the wheel and pinch events make; `sum` keeps what is left over.
fn wheel_levels(sum: &mut f64, events: &[Event]) -> i32 {
    for event in events {
        *sum += match event {
            Event::MouseWheel { unit, delta, .. } => match unit {
                MouseWheelUnit::Point => f64::from(delta.y) / POINTS_PER_LEVEL,
                MouseWheelUnit::Line | MouseWheelUnit::Page => f64::from(delta.y),
            },
            Event::Zoom(factor) if *factor > 0.0 => f64::from(*factor).log2(),
            _ => 0.0,
        };
    }
    let whole = sum.trunc();
    *sum -= whole;
    whole as i32
}

/// The view a world is shown with: as it was left, or else around its spawn point.
fn first_view(
    resume: Option<(MapLevel, [f64; 2])>,
    spawn: Option<[i32; 2]>,
    bounds: [i32; 4],
    chunks: &[ChunkPos],
    size: [u32; 2],
) -> MapView {
    if let Some((level, centre)) = resume {
        let mut view = MapView::new(level, [0; 2], size);
        view.centre_on(centre);
        return view;
    }
    let level = MapLevel::ALL[4];
    let centre = opening_centre(spawn, bounds, chunks, level, size);
    MapView::new(level, centre, size)
}

/// The block in the middle of a world that is first shown.
fn opening_centre(
    spawn: Option<[i32; 2]>,
    bounds: [i32; 4],
    chunks: &[ChunkPos],
    level: MapLevel,
    size: [u32; 2],
) -> [i32; 2] {
    let middle = [0, 1].map(|i| ((i64::from(bounds[i]) + i64::from(bounds[i + 2])) / 2) as i32);
    let centre = spawn.unwrap_or(middle);
    let area = MapView::new(level, centre, size).area();
    unseen_target(chunks, area, centre).unwrap_or(centre)
}

/// The middle of the chunk nearest to `centre`, if no chunk lies in the block area.
fn unseen_target(chunks: &[ChunkPos], area: [i32; 4], centre: [i32; 2]) -> Option<[i32; 2]> {
    let [x0, z0, x1, z1] = area;
    let seen = |c: &ChunkPos| {
        let (x, z) = (c.x * 16, c.z * 16);
        x < x1 && x + 16 > x0 && z < z1 && z + 16 > z0
    };
    if chunks.iter().any(seen) {
        return None;
    }
    let distance = |c: &&ChunkPos| {
        let x = i64::from(c.x) * 16 + 8 - i64::from(centre[0]);
        let z = i64::from(c.z) * 16 + 8 - i64::from(centre[1]);
        i128::from(x).pow(2) + i128::from(z).pow(2)
    };
    let nearest = chunks.iter().min_by_key(distance);
    nearest.map(|c| [c.x * 16 + 8, c.z * 16 + 8])
}

/// Which chunks exist, a pixel for each chunk or for a square of them.
#[derive(Debug, PartialEq)]
struct Shape {
    /// Width and height in pixels.
    size: [usize; 2],
    /// The block area the pixels cover.
    blocks: [i32; 4],
    set: Vec<bool>,
}

fn shape(chunks: &[ChunkPos]) -> Option<Shape> {
    let min = [
        chunks.iter().map(|c| c.x).min()?,
        chunks.iter().map(|c| c.z).min()?,
    ];
    let max = [
        chunks.iter().map(|c| c.x).max()?,
        chunks.iter().map(|c| c.z).max()?,
    ];
    let span = [0, 1].map(|i| i64::from(max[i]) - i64::from(min[i]) + 1);
    let mut step = 1;
    while span[0].max(span[1]) > SHAPE_SIDE * step {
        step *= 2;
    }
    let size = span.map(|s| ((s + step - 1) / step) as usize);
    let mut set = vec![false; size[0] * size[1]];
    for c in chunks {
        let x = (i64::from(c.x - min[0]) / step) as usize;
        let z = (i64::from(c.z - min[1]) / step) as usize;
        set[z * size[0] + x] = true;
    }
    let start = min.map(|m| m * 16);
    let end = [0, 1].map(|i| start[i] + (size[i] as i64 * step * 16) as i32);
    Some(Shape {
        size,
        blocks: [start[0], start[1], end[0], end[1]],
        set,
    })
}

fn shape_texture(
    ctx: &egui::Context,
    chunks: &[ChunkPos],
) -> Option<(egui::TextureHandle, [i32; 4])> {
    let shape = shape(chunks)?;
    let pixels = shape
        .set
        .iter()
        .map(|&s| if s { theme::TILE } else { Color32::TRANSPARENT })
        .collect();
    let image = egui::ColorImage::new(shape.size, pixels);
    let texture = ctx.load_texture("world shape", image, TextureOptions::NEAREST);
    Some((texture, shape.blocks))
}

/// One thing to draw of the tiles.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Draw {
    /// Black where a finished tile lies, so that its empty pixels hide what is below.
    Black(TileKey),
    /// A held tile's picture.
    Tile(Place),
}

/// What to draw of the held tiles, the bottom first. While the view is unfinished they are led
/// by those of the map before; while it is unfinished or gliding, then by those of other
/// levels; each the farthest level first. Then comes the black under each finished tile of the
/// map at the view's level, and last the tiles of that level.
fn draw_order(
    held: impl Iterator<Item = Place>,
    finished: impl Iterator<Item = Place>,
    of: MapOf,
    previous: Option<MapOf>,
    view: &MapView,
    unfinished: bool,
    now: f64,
) -> Vec<Draw> {
    let index = |level| MapLevel::ALL.iter().position(|&l| l == level).unwrap_or(0);
    let [width, height] = view.size().map(f64::from);
    let previous = previous.filter(|p| p.dim == of.dim && *p != of);
    let seen = |key: TileKey| {
        let [l, t, r, b] = view.tile_rect(key, now);
        r > 0.0 && b > 0.0 && l < width && t < height
    };
    let black = finished
        .filter(|&(map, key)| map == of && key.level == view.level() && seen(key))
        .map(|(_, key)| ((2, 0, key), Draw::Black(key)));
    let tiles = held.filter_map(|place| {
        let (map, key) = place;
        if !seen(key) {
            return None;
        }
        let far = index(key.level).abs_diff(index(view.level()));
        let group = if map == of && far == 0 {
            3
        } else if (unfinished || view.moving(now)) && map == of {
            1
        } else if unfinished && Some(map) == previous {
            0
        } else {
            return None;
        };
        Some(((group, usize::MAX - far, key), Draw::Tile(place)))
    });
    let mut order: Vec<((u8, usize, TileKey), Draw)> = black.chain(tiles).collect();
    order.sort_unstable_by_key(|o| o.0);
    order.into_iter().map(|o| o.1).collect()
}

/// The finished share of the missing regions.
fn share(missing: Option<usize>, peak: usize) -> f32 {
    match missing {
        Some(missing) if peak > 0 => 1.0 - missing as f32 / peak as f32,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Modifiers, MouseWheelSource, TouchPhase};

    use super::*;

    fn wheel(unit: MouseWheelUnit, y: f32) -> Event {
        Event::MouseWheel {
            unit,
            delta: vec2(0.0, y),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn wheel_and_pinch_add_up_to_levels() {
        let mut sum = 0.0;
        let line = |y| wheel(MouseWheelUnit::Line, y);
        let point = |y| wheel(MouseWheelUnit::Point, y);
        assert_eq!(wheel_levels(&mut sum, &[line(1.0)]), 1);
        assert_eq!(wheel_levels(&mut sum, &[line(-1.0), line(-1.0)]), -2);
        assert_eq!(wheel_levels(&mut sum, &[point(20.0), point(20.0)]), 0);
        assert_eq!(wheel_levels(&mut sum, &[point(20.0)]), 1);
        sum = 0.0;
        assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(1.5)]), 0);
        assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(1.5)]), 1);
        sum = 0.0;
        assert_eq!(wheel_levels(&mut sum, &[Event::Zoom(0.25)]), -2);
    }

    #[test]
    fn a_world_opens_at_its_spawn_or_nearest_chunk() {
        let chunks = [ChunkPos { x: 0, z: 0 }, ChunkPos { x: 9, z: 0 }];
        let bounds = [0, 0, 160, 16];
        let level = MapLevel::ALL[4];
        let centre = |spawn| opening_centre(spawn, bounds, &chunks, level, [100, 100]);
        assert_eq!(centre(Some([5, 6])), [5, 6]);
        assert_eq!(centre(Some([100_000, 0])), [152, 8]);
        assert_eq!(centre(Some([-100_000, 0])), [8, 8]);
        // Without a spawn point, the middle of the bounds if a chunk is in view there.
        let wide = opening_centre(None, bounds, &chunks, level, [200, 100]);
        assert_eq!(wide, [80, 8]);
        // Two chunks are equally near; the first one is taken.
        assert_eq!(centre(None), [8, 8]);
        assert_eq!(opening_centre(None, [0; 4], &[], level, [10, 10]), [0, 0]);
    }

    #[test]
    fn the_shape_has_a_pixel_for_each_chunk_or_square() {
        let at = |x, z| ChunkPos { x, z };
        let one = shape(&[at(-1, 0), at(1, 1)]).unwrap();
        assert_eq!(one.size, [3, 2]);
        assert_eq!(one.blocks, [-16, 0, 32, 32]);
        assert_eq!(one.set, [true, false, false, false, false, true]);
        let two = shape(&[at(0, 0), at(4096, 1)]).unwrap();
        assert_eq!(two.size, [2049, 1]);
        assert_eq!(two.blocks, [0, 0, 2049 * 32, 32]);
        assert!(two.set[0] && two.set[2048] && !two.set[1]);
        assert_eq!(shape(&[]), None);
    }

    #[test]
    fn draws_the_old_below_the_new() {
        let view = MapView::new(MapLevel::ALL[4], [0, 0], [100, 100]);
        let of = MapOf {
            dim: Dimension::Overworld,
            cut: None,
        };
        let before = MapOf { cut: Some(1), ..of };
        let nether = MapOf {
            dim: Dimension::Nether,
            cut: None,
        };
        let key = |level: usize, x| TileKey {
            level: MapLevel::ALL[level],
            x,
            z: 0,
        };
        let held = [
            (of, key(4, 0)),
            (of, key(5, 0)),
            (of, key(7, 0)),
            (of, key(4, 50)),
            (before, key(4, 0)),
            (nether, key(4, 0)),
        ];
        let tile = |i: usize| Draw::Tile(held[i]);
        let order = |previous, unfinished| {
            let none = std::iter::empty();
            draw_order(held.into_iter(), none, of, previous, &view, unfinished, 0.0)
        };
        assert_eq!(
            order(Some(before), true),
            [tile(4), tile(2), tile(1), tile(0)]
        );
        assert_eq!(order(Some(nether), true), [tile(2), tile(1), tile(0)]);
        assert_eq!(order(Some(before), false), [tile(0)]);

        // While a zoom glides, the other levels lie underneath even when all is finished.
        let mut gliding = view.clone();
        gliding.zoom(-1, [50.0, 50.0], 0.0);
        let glide = |now| {
            let none = std::iter::empty();
            draw_order(
                held.into_iter(),
                none,
                of,
                Some(before),
                &gliding,
                false,
                now,
            )
        };
        assert_eq!(glide(0.06), [tile(2), tile(0), tile(1)]);
        assert_eq!(glide(1.0), [tile(1)]);
    }

    #[test]
    fn black_lies_under_the_finished_tiles_of_the_view_level() {
        let view = MapView::new(MapLevel::ALL[4], [0, 0], [100, 100]);
        let of = MapOf {
            dim: Dimension::Overworld,
            cut: None,
        };
        let before = MapOf { cut: Some(1), ..of };
        let key = |level: usize, x| TileKey {
            level: MapLevel::ALL[level],
            x,
            z: 0,
        };
        // A finished tile with a picture, an unfinished one and another level.
        let held = [(of, key(4, -1)), (of, key(4, 0)), (of, key(5, 0))];
        // Finished too: one without a picture, one off screen, one of the map before.
        let finished = [
            held[0],
            held[2],
            (of, TileKey { z: -1, ..key(4, 0) }),
            (of, key(4, 50)),
            (before, key(4, 0)),
        ];
        let order = draw_order(
            held.into_iter(),
            finished.into_iter(),
            of,
            None,
            &view,
            true,
            0.0,
        );
        let mut black = [key(4, -1), TileKey { z: -1, ..key(4, 0) }];
        black.sort_unstable();
        assert_eq!(
            order,
            [
                Draw::Tile(held[2]),
                Draw::Black(black[0]),
                Draw::Black(black[1]),
                Draw::Tile(held[0]),
                Draw::Tile(held[1]),
            ]
        );
    }

    #[test]
    fn a_world_opened_again_is_where_it_was() {
        let first = |resume| first_view(resume, Some([5, 6]), [0; 4], &[], [101, 80]);
        let mut left = first(None);
        left.drag([-333.0, 47.0]);
        left.zoom(2, [10.0, 20.0], 0.0);
        let again = first(Some((left.level(), left.centre())));
        assert_eq!(again.level(), left.level());
        assert_eq!(again.origin(), left.origin());
    }

    #[test]
    fn a_box_reads_with_its_heights() {
        let mut held = RenderBox::new(crate::render_box::drawn([-2, 3], [5, 9]));
        (held.bottom.y, held.top.y) = (-8, 70);
        assert_eq!(box_text(held.scene_box()), "-2 -8 3 6 71 10");
    }

    #[test]
    fn progress_is_the_finished_share() {
        assert_eq!(share(None, 0), 0.0);
        assert_eq!(share(None, 8), 0.0);
        assert_eq!(share(Some(8), 8), 0.0);
        assert_eq!(share(Some(2), 8), 0.75);
        assert_eq!(share(Some(0), 0), 0.0);
    }
}
