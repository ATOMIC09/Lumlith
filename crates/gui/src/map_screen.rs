//! The map of an opened world: what is asked of the worker, pan, zoom and drawing.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use eframe::egui::{
    self, Color32, CursorIcon, Event, MouseWheelUnit, Pos2, Rect, Sense, TextureId, TextureOptions,
    pos2, vec2,
};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::{MapLevel, TileKey};
use project::Tile;
use world::{ChunkPos, Dimension};

use crate::map_worker::{MapOf, MapWorker, Message, SharedPacks};
use crate::opening::World;
use crate::shelf::{Place, Shelf, Tops};
use crate::theme;
use crate::view::MapView;

/// Points of wheel movement that make one level.
const POINTS_PER_LEVEL: f64 = 50.0;
/// Seconds parts may be missing before the progress line shows.
const PROGRESS_AFTER: f64 = 0.3;
/// The most chunks along a side of the shape texture.
const SHAPE_SIDE: i64 = 4096;

/// The map of the world on screen.
pub struct MapScreen {
    of: MapOf,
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
    /// Starts the worker of a world.
    pub fn new(
        world: Arc<World>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
    ) -> MapScreen {
        let source = world.open.source();
        let dims = source.dimensions();
        let dim = dims
            .iter()
            .copied()
            .find(|&d| matches!(source.bounds(d), Ok(Some(_))))
            .unwrap_or(Dimension::Overworld);
        let (chunks, error) = match source.chunks(dim) {
            Ok(chunks) => (chunks, None),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        let bounds = match source.bounds(dim) {
            Ok(Some(b)) => [
                b.min.x * 16,
                b.min.z * 16,
                (b.max.x + 1) * 16,
                (b.max.z + 1) * 16,
            ],
            _ => [0; 4],
        };
        let spawn = world.open.spawn();
        let (worker, messages) = MapWorker::start(world, packs, gpu, ctx);
        MapScreen {
            of: MapOf { dim, cut: None },
            spawn,
            chunks,
            bounds,
            shape: None,
            view: None,
            wheel: 0.0,
            shelf: Shelf::new(),
            tops: Tops::default(),
            worker,
            messages,
            steps: 0,
            sent: None,
            error,
            progress: Progress::default(),
            corner: [0.0; 2],
        }
    }

    /// Takes over what the worker has made. Called before anything is drawn; the textures
    /// to free go to `freed`.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        while let Ok(message) = self.messages.try_recv() {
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
                    for (region, tops) in tops {
                        self.tops.put(of, region, tops);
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

    /// Ends the map; returns the worker, which goes on for a moment, and the textures to free.
    pub fn close(mut self) -> (MapWorker, Vec<TextureId>) {
        self.worker.stop();
        self.shelf.clear();
        (self.worker, self.shelf.take_freed())
    }

    /// Moves and draws the map in `area`, below the top bar `bar`; true while something is
    /// still changing.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        bar: Rect,
        packs: &SharedPacks,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let response = ui.interact(area, egui::Id::unique("map"), Sense::drag());
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);

        let failed = match (&self.error, packs.get()) {
            (_, Some(Err(e))) => Some(e.clone()),
            (Some(e), _) => Some(e.clone()),
            _ => None,
        };
        if let Some(text) = failed {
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
            let level = MapLevel::ALL[4];
            let centre = opening_centre(self.spawn, self.bounds, &self.chunks, level, size);
            self.view = Some(MapView::new(level, centre, size));
            self.shape = shape_texture(&ctx, &self.chunks);
        }
        let Some(view) = &mut self.view else {
            return false;
        };
        view.resize(size);

        // The press frame's movement is from wherever the pointer was before.
        if (response.dragged() || response.drag_stopped()) && !response.drag_started() {
            let delta = ctx.input(|i| i.pointer.delta()) * ppp;
            if delta != egui::Vec2::ZERO {
                view.drag([delta.x, delta.y]);
                view.keep_near(self.bounds);
            }
        }
        if response.dragged() {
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

        self.shelf.show(self.of);
        let wanted = view.wanted(None);
        let unfinished: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| !self.shelf.finished((self.of, k)))
            .collect();
        let complete = unfinished.is_empty();

        let clip = Rect::from_min_size(
            pos2(corner[0] / ppp, corner[1] / ppp),
            vec2(size[0] as f32, size[1] as f32) / ppp,
        );
        let painter = ui.painter().with_clip_rect(clip);
        let place = |r: [f64; 4]| {
            let point =
                |x: f64, y: f64| pos2((corner[0] + x as f32) / ppp, (corner[1] + y as f32) / ppp);
            Rect::from_min_max(point(r[0], r[1]), point(r[2], r[3]))
        };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some((texture, blocks)) = &self.shape {
            let rect = place(view.rect(*blocks, now));
            painter.image(texture.id(), rect, uv, Color32::WHITE);
        }
        let previous = self.shelf.previous();
        let order = draw_order(self.shelf.places(), self.of, previous, view, !complete, now);
        for at in order {
            if let Some(texture) = self.shelf.texture(at) {
                let rect = place(view.tile_rect(at.1, now));
                painter.image(texture, rect, uv, Color32::WHITE);
                self.shelf.drawn(at);
            }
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
        moving || !complete
    }

    /// The line a script prints for a screenshot.
    pub fn line(&self) -> Option<String> {
        let view = self.view.as_ref()?;
        let cut = self.of.cut.map_or("none".to_string(), |y| y.to_string());
        let [x, z] = view.origin();
        let [w, h] = view.size();
        Some(format!(
            "map {} cut {cut} level {}/{} origin {x} {z} area {} {} {w} {h}",
            project::dimension_name(self.of.dim),
            view.level().blocks_per_pixel(),
            view.level().pixels_per_block(),
            self.corner[0],
            self.corner[1],
        ))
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
    let [x0, z0, x1, z1] = MapView::new(level, centre, size).area();
    let seen = |c: &ChunkPos| {
        let (x, z) = (c.x * 16, c.z * 16);
        x < x1 && x + 16 > x0 && z < z1 && z + 16 > z0
    };
    if chunks.iter().any(seen) {
        return centre;
    }
    let distance = |c: &&ChunkPos| {
        let x = i64::from(c.x) * 16 + 8 - i64::from(centre[0]);
        let z = i64::from(c.z) * 16 + 8 - i64::from(centre[1]);
        i128::from(x).pow(2) + i128::from(z).pow(2)
    };
    let nearest = chunks.iter().min_by_key(distance);
    nearest.map_or(centre, |c| [c.x * 16 + 8, c.z * 16 + 8])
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

/// The held tiles to draw, the bottom one first. While the view is unfinished they are led by
/// those of the map before and then by those of other levels, each the farthest level first.
fn draw_order(
    held: impl Iterator<Item = Place>,
    of: MapOf,
    previous: Option<MapOf>,
    view: &MapView,
    unfinished: bool,
    now: f64,
) -> Vec<Place> {
    let index = |level| MapLevel::ALL.iter().position(|&l| l == level).unwrap_or(0);
    let [width, height] = view.size().map(f64::from);
    let previous = previous.filter(|p| p.dim == of.dim && *p != of);
    let mut order: Vec<((u8, usize, TileKey), Place)> = held
        .filter_map(|place| {
            let (map, key) = place;
            let [l, t, r, b] = view.tile_rect(key, now);
            if r <= 0.0 || b <= 0.0 || l >= width || t >= height {
                return None;
            }
            let far = index(key.level).abs_diff(index(view.level()));
            let group = if map == of && far == 0 {
                2
            } else if unfinished && map == of {
                1
            } else if unfinished && Some(map) == previous {
                0
            } else {
                return None;
            };
            Some(((group, usize::MAX - far, key), place))
        })
        .collect();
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
        let order = |previous, unfinished| {
            draw_order(held.into_iter(), of, previous, &view, unfinished, 0.0)
        };
        assert_eq!(
            order(Some(before), true),
            [held[4], held[2], held[1], held[0]]
        );
        assert_eq!(order(Some(nether), true), [held[2], held[1], held[0]]);
        assert_eq!(order(Some(before), false), [held[0]]);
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
