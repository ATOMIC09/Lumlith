//! The screen of an opened world: the map with pan, zoom and drawing, and the tabs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, TextureId, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::{MapLevel, TileKey};
use project::Tile;
use world::{ChunkPos, Dimension};

use crate::areas::{Areas, message};
use crate::box_settings::BoxSettings;
use crate::box_view;
use crate::column::{self, Cut, Places};
use crate::map_layers::{Draw, draw_order, shape_texture};
use crate::map_worker::{MapOf, MapWorker, Message, SharedPacks};
use crate::opened::{Tab, tabs};
use crate::opening::World;
use crate::preview_column::Aside;
use crate::preview_screen::PreviewScreen;
use crate::preview_worker::PreviewWorker;
use crate::render_box::{Boxes, RenderBox};
use crate::renders::Renders;
use crate::save::Saved;
use crate::shelf::{Place, Shelf, Tops};
use crate::view::MapView;
use crate::{pixels, theme};

mod places;
mod side;
mod top;

pub use places::wheel_levels;
use places::{blocks, box_text, first_view, points, share, unseen_target};

/// Seconds parts may be missing before the progress line shows.
const PROGRESS_AFTER: f64 = 0.3;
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
    settings: HashMap<Dimension, BoxSettings>,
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
    /// What else belongs to each box.
    settings: HashMap<Dimension, BoxSettings>,
    tab: Tab,
    preview: PreviewScreen,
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
        let preview = PreviewScreen::new(Arc::clone(&world), Arc::clone(&packs), gpu.clone());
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
            settings: HashMap::new(),
            tab: Tab::Map,
            preview,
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
            screen.settings = kept.settings;
            screen.resume = Some((kept.level, kept.centre));
        }
        screen.load();
        screen
    }

    /// The tab on screen.
    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// Puts a tab on screen, as when a window is made anew.
    pub fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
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

    /// The pictures the preview finished since the last call, while it is on screen.
    pub fn take_pictures(&mut self) -> Option<u32> {
        let pictures = self.preview.take_pictures();
        (self.tab == Tab::Preview).then_some(pictures)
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
        self.preview.take_over(render, freed);
    }

    /// Ends the map; returns the workers, which go on for a moment, the textures to free and
    /// how the world was left, if it was shown at all.
    pub fn close(
        mut self,
    ) -> (
        MapWorker,
        Option<PreviewWorker>,
        Vec<TextureId>,
        Option<Kept>,
    ) {
        self.finish_fields();
        self.finish_output_fields();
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
            settings: self.settings,
        });
        let (preview, mut textures) = self.preview.close();
        textures.append(&mut self.shelf.take_freed());
        (self.worker, preview, textures, kept)
    }

    /// Moves and draws the map with its column and status bar in `below`, under the top bar
    /// `bar`; true while something is still changing.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        below: Rect,
        bar: Rect,
        packs: &SharedPacks,
        renders: &mut Renders,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let areas = Areas::of(below, ppp);
        let area = areas.main;
        areas.paint(ui.painter());
        self.name_end = None;

        let failed = match (&self.error, packs.get()) {
            (_, Some(Err(e))) => Some(e.clone()),
            (Some(e), _) => Some(e.clone()),
            _ => None,
        };
        if let Some(text) = failed {
            self.cut = Cut::default();
            self.boxes.stop();
            self.go_to(Tab::Map);
            ui.painter().rect_filled(area, 0.0, Color32::BLACK);
            message(ui, area, &text, theme::TEXT);
            drawn.push(text);
            return false;
        }

        if self.finished_box().is_none() {
            self.go_to(Tab::Map);
        }
        // Where the tabs are, once there is a box.
        let mut tab_room = None;
        if self.finished_box().is_some() {
            let (clicked, room) = tabs(ui, bar, self.tab, drawn);
            tab_room = Some(room);
            if let Some(tab) = clicked {
                self.go_to(tab);
                ui.ctx().request_repaint();
            }
        }
        if self.tab == Tab::Preview
            && let Some(bounds) = self.finished_box()
        {
            let settings = self.settings.entry(self.of.dim).or_default();
            let of = (self.of.dim, bounds);
            let aside = Aside {
                name: &self.name,
                folder: self.scenes_dir.as_deref(),
                renders,
            };
            let changing = self.preview.ui(ui, &areas, bar, of, settings, aside, drawn);
            // After the preview, so that the scene has this frame's camera.
            self.save_ui(ui, bar, tab_room, drawn);
            return changing;
        }
        // Not in the order of Tab.
        let response = ui.interact(area, egui::Id::unique("map"), Sense::DRAG);
        // A press on the picture takes the focus off a button; fields end as they always did.
        if response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.any_pressed())
            && !self.cut.editing()
            && let Some(held) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(held));
        }
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);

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
        self.save_ui(ui, bar, tab_room, drawn);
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
                let high = pixels::width(ppp, theme::PROGRESS_HEIGHT);
                let line =
                    Rect::from_min_size(bar.left_bottom() - vec2(0.0, high), vec2(width, high));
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

    /// Whether parts of the map in view are still missing.
    pub fn loading(&self) -> bool {
        self.tab == Tab::Map && self.progress.since.is_some()
    }

    /// The lines a script prints for a screenshot.
    pub fn line(&self, renders: &Renders) -> Option<String> {
        if self.tab == Tab::Preview {
            return self.preview.line().map(|line| line + &renders.lines());
        }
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

#[cfg(test)]
mod tests;
