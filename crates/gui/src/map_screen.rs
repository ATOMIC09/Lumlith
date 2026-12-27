//! The screen of an opened world: the map with pan, zoom and drawing, and the tabs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, TextureId, pos2, vec2};
use map::{MapLevel, TileKey};
use world::{ChunkPos, Dimension};

use crate::areas::{Areas, message};
use crate::block_name::Names;
use crate::box_settings::BoxSettings;
use crate::box_view;
use crate::choose::{self, Choose, Which};
use crate::chunk_grid;
use crate::column::{self, Cut, Places};
use crate::copy_picture;
use crate::find::Finder;
use crate::help::Help;
use crate::iso_screen::{IsoKept, IsoScreen};
use crate::light;
use crate::map_layers::{Draw, draw_order, shape_texture};
use crate::map_worker::{MapOf, MapWorker, Message, NO_PACKS, SharedPacks, Want};
use crate::menu::Menu;
use crate::missing::Tally;
use crate::missing::panel::Missing;
use crate::opened::{Tab, tabs};
use crate::opening::World;
use crate::pins::Pins;
use crate::preview_column::Aside;
use crate::preview_screen::PreviewScreen;
use crate::render_box::{BlockRect, Boxes, RenderBox};
use crate::renders::Renders;
use crate::save::Saved;
use crate::save_picture::{Pixels, SavedPicture, Saves};
use crate::saving::Saving;
use crate::scene_ask::NewBox;
use crate::scene_doc::SceneDoc;
use crate::shelf::{self, Shelf, Tops};
use crate::slide::Slide;
use crate::switch;
use crate::theme;
use crate::view::MapView;
use crate::world_info::{self, WorldInfo};

mod find;
mod flow;
mod follow;
mod home;
mod iso;
mod picture;
mod pins;
mod places;
mod progress;
mod right_click;
mod scene;
mod side;
mod top;

pub(crate) use find::{middle_for, near_enough};
use follow::Follow;
use places::{blocks, box_text, first_view, unseen_target};
pub use places::{pixel_area, points, wheel_levels};
pub use progress::Progress;

/// Said when the worker ends without a word.
const STOPPED: &str = "The map could not be drawn. Go back and open the world again.";

/// What the heights of the scale were counted from: blocks, map and the tops held.
type HeightsOf = ([i32; 4], MapOf, u64);

/// A scene on its way from the window that chose its place: its number and what became of it.
type Written = (u64, Saved);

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
    doc: SceneDoc,
    iso: IsoKept,
    /// The blocks found missing, while the world stays open.
    missing: Tally,
    /// What was read for the panel about the world; gone once the world is left.
    info: Option<world_info::Held>,
    /// The world as a scene file names it, and its name.
    named: String,
    name: String,
}

impl Kept {
    /// Drops what was found missing.
    pub fn forget_missing(&mut self) {
        self.missing = Tally::default();
    }

    /// Drops what was read about the world and stops the count.
    pub fn forget_info(&mut self) {
        self.info = None;
    }
}

/// The map of the world on screen.
pub struct MapScreen {
    world: Arc<World>,
    /// The world's name.
    name: String,
    /// The last save of a scene.
    saved: Option<Saved>,
    /// The last picture saved.
    saved_picture: Option<SavedPicture>,
    /// The picture was asked for the clipboard in this frame, and whether a script runs.
    copy_wanted: bool,
    scripted: bool,
    /// The pixels on their way to the clipboard.
    copying: Option<Receiver<Result<Pixels, String>>>,
    /// What the top bar says of a copy or a place, and until when.
    said: Option<(f64, String)>,
    /// The pictures on their way to files.
    saves: Saves,
    /// The scenes written since the window chose their place, each with its scene's number.
    scenes_written: (Sender<Written>, Receiver<Written>),
    /// A picture of the map that waits for its tiles.
    pending_picture: Option<picture::Pending>,
    /// The name of the block under the pointer.
    names: Names,
    /// The path of a saved scene or picture, for a script to print.
    printed: Option<PathBuf>,
    /// The top bar's names were drawn in this frame.
    bar_drawn: bool,
    /// Until when "Save" says that the file is written, and of which scene.
    saved_until: Option<(u64, f64)>,
    /// "Save as" and "Open scene" were chosen in the scene's menu.
    save_as_wanted: bool,
    open_scene_wanted: bool,
    /// A new box that waits for the question whether to save.
    wants_box: Option<NewBox>,
    /// The size of the map chosen in the arrow's menu, with the part of it, if not all.
    map_wanted: Option<(MapLevel, Option<[i32; 4]>)>,
    /// The same for the isometric view.
    iso_wanted: Option<(MapLevel, Option<[i64; 4]>)>,
    /// What a job that draws the map needs beside the world.
    packs: SharedPacks,
    gpu: gpu::Gpu,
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
    /// The scene of the box, as a document.
    doc: SceneDoc,
    tab: Tab,
    preview: PreviewScreen,
    iso: IsoScreen,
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
    sent: Option<Want>,
    /// The number of the last request the worker has nothing more to do for.
    answered: u64,
    /// What following "Hide above" holds.
    follow: Follow,
    error: Option<String>,
    progress: Progress,
    /// The area on screen in physical pixels: left and top.
    corner: [f32; 2],
    /// The menu of a right click.
    menu: Menu,
    /// The panel under "?".
    help: Help,
    /// The label of the blocks without files, and its panel.
    missing: Missing,
    /// The panel under the world's name.
    info: WorldInfo,
    /// The field "Find" on the map and the isometric view.
    finder: Finder,
    /// Where the isometric view lay last.
    iso_area: Rect,
    /// The places with pins.
    pins: Pins,
    /// The keys held that slide the map and the isometric view.
    slide: Slide,
    /// The text for the clipboard.
    copy: Option<String>,
    /// A box made from a block, until its heights are read; the preview waits for it.
    pending: Option<RenderBox>,
    /// The chunk grid's lines were drawn over the map in the last frame.
    lined: bool,
}

impl MapScreen {
    /// Starts the worker of the world `name`, shown as `kept` says, if it was open before.
    pub fn new(
        world: Arc<World>,
        name: String,
        kept: Option<Kept>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
        places: Option<PathBuf>,
    ) -> MapScreen {
        let source = world.open.source();
        let mut dims = source.dimensions();
        dims.retain(|&d| matches!(source.bounds(d), Ok(Some(_))));
        dims.sort_unstable();
        let dim = dims.first().copied().unwrap_or(Dimension::Overworld);
        let spawn = world.open.spawn();
        let preview = PreviewScreen::new(Arc::clone(&world), Arc::clone(&packs), gpu.clone());
        let iso = IsoScreen::new(
            Arc::clone(&world),
            Arc::clone(&packs),
            gpu.clone(),
            ctx.clone(),
            kept.as_ref().map(|k| k.iso),
        );
        let info = WorldInfo::new(&world.open, None);
        let (worker, messages) = MapWorker::start(
            Arc::clone(&world),
            Arc::clone(&packs),
            gpu.clone(),
            ctx.clone(),
        );
        let pins = Pins::new(places, &world.named);
        let mut screen = MapScreen {
            world,
            name,
            saved: None,
            saved_picture: None,
            copy_wanted: false,
            scripted: false,
            copying: None,
            said: None,
            saves: Saves::default(),
            scenes_written: channel(),
            pending_picture: None,
            iso_area: Rect::NOTHING,
            names: Names::default(),
            printed: None,
            bar_drawn: false,
            saved_until: None,
            save_as_wanted: false,
            open_scene_wanted: false,
            wants_box: None,
            map_wanted: None,
            iso_wanted: None,
            packs,
            gpu,
            resume: None,
            followed: None,
            of: MapOf {
                dim,
                cut: None,
                light: light::current(&ctx),
            },
            dims,
            cuts: HashMap::new(),
            places: Places::default(),
            cut: Cut::default(),
            boxes: Boxes::default(),
            settings: HashMap::new(),
            doc: SceneDoc::default(),
            tab: Tab::Map,
            preview,
            iso,
            heights: None,
            spawn,
            chunks: Vec::new(),
            bounds: [0; 4],
            shape: None,
            view: None,
            wheel: 0.0,
            shelf: Shelf::new(shelf::TILES),
            tops: Tops::default(),
            worker,
            messages,
            steps: 0,
            sent: None,
            answered: 0,
            follow: Follow::default(),
            error: None,
            progress: Progress::default(),
            corner: [0.0; 2],
            menu: Menu::default(),
            help: Help::default(),
            missing: Missing::default(),
            info,
            finder: Finder::default(),
            pins,
            slide: Slide::default(),
            copy: None,
            pending: None,
            lined: false,
        };
        if let Some(mut kept) = kept.filter(|k| screen.dims.contains(&k.of.dim)) {
            screen.info = WorldInfo::new(&screen.world.open, kept.info.take());
            screen.of = MapOf {
                light: screen.of.light,
                ..kept.of
            };
            screen.cuts = kept.cuts;
            screen.places = kept.places;
            screen.boxes = kept.boxes;
            screen.settings = kept.settings;
            screen.doc = kept.doc;
            screen.missing.tally = kept.missing;
            screen.resume = Some((kept.level, kept.centre));
        }
        screen.load();
        screen
    }

    /// After the world was read again: a box that lies outside the dimension's chunks is cut
    /// to them, or dropped if nothing is left.
    pub fn fit_boxes(&mut self) {
        for &dim in &self.dims {
            let Ok(Some(b)) = self.world.open.source().bounds(dim) else {
                continue;
            };
            let bounds = BlockRect {
                min: [b.min.x * 16, b.min.z * 16],
                max: [(b.max.x + 1) * 16, (b.max.z + 1) * 16],
            };
            self.boxes.cut_to(dim, bounds);
        }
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

    /// Whether the last frame had the world's name in the top bar.
    pub fn bar_drawn(&self) -> bool {
        self.bar_drawn
    }

    /// Whether "Open scene" was pressed since the last call.
    pub fn take_open_scene(&mut self) -> bool {
        std::mem::take(&mut self.open_scene_wanted)
    }

    /// The path of a scene or picture saved since the last call.
    pub fn take_saved(&mut self) -> Option<PathBuf> {
        self.printed.take()
    }

    /// Whether the large view of a render was drawn since the last call.
    pub fn take_large_shown(&mut self) -> bool {
        self.preview.take_large_shown()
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
        self.end_follow();
        let Some(view) = &self.view else {
            return;
        };
        let centre = self.places.go(self.of.dim, view.centre(), to);
        self.cuts.insert(self.of.dim, self.of.cut);
        self.of = MapOf {
            dim: to,
            cut: self.cuts.get(&to).copied().flatten(),
            light: self.of.light,
        };
        self.finder.switched();
        self.pins.leave();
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
        let cut = (y < column::range(self.of.dim).1).then_some(y);
        if cut != self.of.cut && self.tab == Tab::Map {
            self.follow.heights.changed(cut);
        }
        self.of.cut = cut;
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

    /// Moves and draws the map with its column and status bar in `below`, under the top bar
    /// `bar`; true while something is still changing.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        below: Rect,
        bar: Rect,
        renders: &mut Renders,
        saving: &mut Saving,
        choose: &mut Choose,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        self.of.light = light::current(&ctx);
        let areas = Areas::of(below, ppp);
        let area = areas.main;
        areas.paint(ui.painter());
        self.bar_drawn = false;
        self.lined = false;

        let failed = match (&self.error, self.packs.get()) {
            (_, Some(Err(e))) => Some(e.clone()),
            (Some(e), _) => Some(e.clone()),
            _ => None,
        };
        if let Some(text) = failed {
            self.cut = Cut::default();
            self.boxes.stop();
            self.go_to(Tab::Map);
            // There is no bar, so no "?".
            self.help.close();
            self.help.set_button(None);
            self.missing.panel.close();
            self.info.panel.close();
            // The releases are not read here.
            self.slide.clear();
            ui.painter().rect_filled(area, 0.0, Color32::BLACK);
            if text == NO_PACKS {
                choose::prompt(ui, area, &text, Which::Game, None, choose, None, drawn);
            } else {
                message(ui, area, &text, theme::TEXT);
                drawn.push(text);
            }
            return false;
        }

        self.act(&ctx);
        self.pins_news(&ctx);
        self.scripted = renders.scripted();
        // The name of a place being typed keeps the copy, with only a caret too.
        if !self.pins.typing() && copy_picture::wanted(&ctx) {
            if renders.large_open() {
                if renders.copy_large(&ctx) {
                    self.say(&ctx, copy_picture::COPIED, copy_picture::SAYS_COPIED);
                }
            } else {
                self.copy_wanted = true;
            }
        }
        if self.tab == Tab::Preview && self.finished_box().is_none() && self.pending.is_none() {
            self.go_to(Tab::Map);
        }
        let places = self.bar_places(ui, bar, saving.map.running());
        if let Some(tab) = tabs(ui, bar, places.tabs, self.tab, drawn) {
            let boxed = self.finished_box().is_some() || self.pending.is_some();
            if tab == Tab::Preview && !boxed {
                self.open_in_view();
            } else {
                self.go_to(tab);
            }
            ui.ctx().request_repaint();
        }
        if self.tab != Tab::Map {
            self.picture_step(&ctx);
        }
        if self.tab == Tab::Iso {
            let changing = self.iso_ui(ui, &areas, bar, renders.unfinished(), drawn);
            // After the view, so that the picture is of what it has just drawn.
            self.save_ui(ui, bar, saving, drawn);
            return changing || self.picture_coming();
        }
        if self.tab == Tab::Preview && !self.read_heights(ui, &areas, drawn) {
            self.save_ui(ui, bar, saving, drawn);
            return true;
        }
        if self.tab == Tab::Preview
            && let Some(bounds) = self.finished_box()
        {
            self.doc.seen_in_3d();
            let scene_name = self.doc.file_name();
            let keys_taken = self.help.is_open() || self.panel_open();
            let settings = self.settings.entry(self.of.dim).or_default();
            let of = (self.of.dim, bounds);
            let aside = Aside {
                name: &self.name,
                scene_name: scene_name.as_deref(),
                saving,
                renders,
                world: &self.world.open,
                scene: self.doc.serial(),
            };
            self.preview.stop_keys(keys_taken);
            let changing = self.preview.ui(ui, &areas, bar, of, settings, aside, drawn);
            if self.preview.take_copied() {
                self.say(&ctx, copy_picture::COPIED, copy_picture::SAYS_COPIED);
            }
            if let Some(camera) = self.preview.take_rendered() {
                self.doc.render_started(camera);
            }
            if let Some((at, block, point)) = self.preview.take_click() {
                self.picture_menu(at, block, point);
            }
            // After the preview, so that the scene has this frame's camera.
            self.save_ui(ui, bar, saving, drawn);
            return changing || self.picture_coming();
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
        let (corner, size) = pixel_area(area, ppp);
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
        let finding = self.find_ui(&ctx, clip_of(area, ppp), drawn);
        self.home_key(&ctx);
        let stopped = self.keys_stopped();
        let Some(view) = &mut self.view else {
            return false;
        };
        view.resize(size);
        view.settle(now);
        // The part of the area the map is drawn on.
        let clip = Rect::from_min_size(
            pos2(corner[0] / ppp, corner[1] / ppp),
            vec2(size[0] as f32, size[1] as f32) / ppp,
        );
        // A press on the map ends a flight where it is.
        if response.contains_pointer() && ctx.input(|i| i.pointer.any_pressed()) {
            view.halt(now);
        }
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
        if let Some(at) = pointer.filter(|&p| area.contains(p) && !self.finder.covers(p)) {
            let steps = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if steps != 0 {
                let at = [at.x * ppp - corner[0], at.y * ppp - corner[1]];
                view.zoom(steps, at, now);
                view.keep_near(self.bounds);
            }
        }
        // After the pointer and the wheel, and before the box, which is placed on the new view.
        if let Some(view) = &mut self.view {
            self.slide.run(&ctx, view, self.bounds, stopped);
        }
        self.pins_pressed(&ctx, clip);
        self.box_input(&response, clip, now);
        self.take_drawn();
        self.map_click(&response, now);

        self.column_ui(ui, areas.side, drawn);
        self.status_ui(ui, areas.status, area, now, drawn);
        // After the column, so that the scene has the heights just typed.
        self.save_ui(ui, bar, saving, drawn);
        let Some(view) = &mut self.view else {
            return false;
        };
        let changing = self.cut.changing() || self.follow.lighting;
        if !changing && self.sent.as_ref().is_some_and(|s| s.of != self.of) {
            self.progress.reset();
        }

        match self.follow.start.filter(|s| s.dim == self.of.dim) {
            Some(start) => self.shelf.follow(self.of, start),
            None => self.shelf.show(self.of),
        }
        if !changing {
            self.follow.start = None;
        }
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
        // The same ground: another dimension's tiles would lie at unrelated places.
        let previous = self.shelf.previous().filter(|p| p.dim == self.of.dim);
        // A mesh has the same edges as the tile's picture.
        let black = |key| {
            let mut mesh = egui::Mesh::default();
            mesh.add_colored_rect(place(view.tile_rect(key, now)), Color32::BLACK);
            painter.add(mesh);
        };
        // Under the pictures of the map before as well: their empty pixels are black.
        if !complete {
            for (_, key) in self.shelf.solid_places().filter(|p| Some(p.0) == previous) {
                if key.level == view.level() {
                    black(key);
                }
            }
        }
        let order = draw_order(
            self.shelf.places(),
            self.shelf.solid_places(),
            self.of,
            previous,
            view,
            !complete,
            now,
        );
        for draw in order {
            match draw {
                Draw::Blank(key) => black(key),
                Draw::Tile(at) => {
                    if let Some(texture) = self.shelf.texture(at) {
                        let rect = place(view.tile_rect(at.1, now));
                        painter.image(texture, rect, uv, Color32::WHITE);
                        self.shelf.drawn(at);
                    }
                }
            }
        }
        // Over the tiles and under the box.
        let grid = switch::chunk_grid(&ctx);
        self.lined = chunk_grid::paint(&painter, view, corner, ppp, now, grid);
        if let Some(held) = self.boxes.get(self.of.dim) {
            let area = held.area;
            let shape = place(view.rect(blocks(area), now));
            let shade = self.boxes.changing();
            box_view::paint(&painter, clip, shape, area.size(), shade, drawn);
        }

        self.find_marks(&painter, clip, now);
        self.map_pins(&painter, clip, now, drawn);
        // Over the pins and their names, so that nothing hides the chosen find.
        self.find_ring(&painter, clip, now);
        let Some(view) = &mut self.view else {
            return false;
        };
        veil(&painter, clip, view.veil(now), Color32::BLACK);
        let moving = view.moving(now);
        if moving {
            ctx.request_repaint();
        }
        // After the target's tiles, those that cover the way of a flight.
        let mut tiles = unfinished;
        let way = view.way(now).into_iter();
        tiles.extend(way.filter(|&k| !self.shelf.finished((self.of, k))));
        self.ask(&ctx, tiles, wanted);

        // While the height moves, only what shows nothing of it counts as missing.
        let there = if changing {
            self.follow.undrawn == 0
        } else {
            complete
        };
        self.progress.show(ui, bar, there, now);
        moving
            || !complete
            || self.cut.waiting()
            || self.follow.building
            || self.follow.lighting
            || self.names.waiting(now)
            || self.picture_coming()
            || finding
    }

    /// Whether parts of the map in view are still missing.
    pub fn loading(&self) -> bool {
        match self.tab {
            Tab::Map => self.progress.loading(),
            Tab::Iso => self.iso.loading(),
            Tab::Preview => false,
        }
    }

    /// The lines a script prints for a screenshot.
    pub fn line(&self, renders: &Renders, path: bool) -> Option<String> {
        if self.tab == Tab::Preview {
            let line = self.preview.line(path);
            return line.map(|line| line + &renders.lines());
        }
        if self.tab == Tab::Iso {
            return self.iso.line(path);
        }
        let view = self.view.as_ref()?;
        let cut = self.of.cut.map_or("none".to_string(), |y| y.to_string());
        let [x, z] = view.origin();
        let [w, h] = view.size();
        let held = self.boxes.get(self.of.dim);
        let held = held.map_or("none".to_string(), |b| box_text(b.scene_box()));
        let grid = if self.lined { " grid" } else { "" };
        Some(format!(
            "map {} cut {cut} level {}/{} origin {x} {z} area {} {} {w} {h} {}{grid}\nbox {held}",
            project::dimension_name(self.of.dim),
            view.level().blocks_per_pixel(),
            view.level().pixels_per_block(),
            self.corner[0],
            self.corner[1],
            self.of.light.line(),
        ))
    }
}

/// Lays `colour` over the picture as far as a fade has hidden it.
fn veil(painter: &egui::Painter, clip: Rect, hidden: f64, colour: Color32) {
    if hidden > 0.0 {
        painter.rect_filled(clip, 0.0, colour.gamma_multiply(hidden as f32));
    }
}

/// The part of `area` the picture is drawn on, in points.
fn clip_of(area: Rect, ppp: f32) -> Rect {
    let (corner, size) = pixel_area(area, ppp);
    Rect::from_min_size(
        pos2(corner[0] / ppp, corner[1] / ppp),
        vec2(size[0] as f32, size[1] as f32) / ppp,
    )
}

#[cfg(test)]
mod tests;
