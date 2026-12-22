//! The program behind the window.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, FontDefinitions, Key, ViewportCommand};
use eframe::egui_wgpu::RenderState;
use project::Folders;

use crate::close_ask::CloseAsk;
use crate::map_screen::{Kept, MapScreen};
use crate::map_worker::{MapWorker, SharedPacks, load_packs};
use crate::opened::{held_folders, world_name, world_screen};
use crate::opening::{self, ONE_AT_A_TIME, Opener, Screen, Tile, World};
use crate::pictures::Pictures;
use crate::preview_worker::PreviewWorker;
use crate::renders::Renders;
use crate::scan::{Found, Item, Scanner};
use crate::script::{Script, Step};
use crate::theme;
use crate::wall::{Mark, WallView};

/// How a script run ended.
pub type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

/// What the window starts with.
pub struct Begin {
    /// Where worlds are.
    pub folders: Folders,
    /// Where scenes are saved.
    pub scenes_dir: Option<PathBuf>,
    /// The worlds read before the window opened.
    pub items: Vec<Item>,
    /// A world to open at once.
    pub world: Option<String>,
    /// The interface fonts.
    pub fonts: FontDefinitions,
    /// The steps of a script run.
    pub script: Option<Vec<(usize, Step)>>,
    /// Where a script run's end is put.
    pub outcome: Outcome,
    /// When the program was started.
    pub start: Instant,
}

/// The times a script run prints.
struct Times {
    start: Instant,
    names: Option<Duration>,
    printed: bool,
}

/// The frames drawn while a world opens.
struct Frames {
    start: Instant,
    last: Instant,
    longest: Duration,
    /// The longest the window's thread spent on one of them.
    work: Duration,
    count: u32,
}

/// How long after the last input the window still counts as in use.
const IN_USE: Duration = Duration::from_secs(1);

/// The window's state.
pub struct App {
    render: RenderState,
    gpu: gpu::Gpu,
    scenes_dir: Option<PathBuf>,
    /// How the worlds closed in this run were left.
    kept: HashMap<PathBuf, Kept>,
    items: Vec<Item>,
    pictures: Pictures,
    scanner: Scanner,
    wall: WallView,
    screen: Screen<Arc<World>>,
    /// The map of the opened world.
    map: Option<MapScreen>,
    /// Workers of closed maps that may still be saving.
    leaving: Vec<MapWorker>,
    /// Workers of closed previews that may still be ending.
    leaving_previews: Vec<PreviewWorker>,
    packs: SharedPacks,
    /// Textures to free before the next frame is drawn.
    freed: Vec<egui::TextureId>,
    /// Opens all worlds, the wall's and the queue's.
    opener: Arc<Opener>,
    renders: Renders,
    close: CloseAsk,
    /// When the last pointer, key or wheel event came.
    last_input: Option<Instant>,
    /// The texts of the last frame, for scripts.
    drawn: Vec<String>,
    frames: Option<Frames>,
    /// When the frame before was begun, for a script's frame times.
    last_frame: Option<Instant>,
    script: Option<Script>,
    outcome: Outcome,
    times: Times,
    first_frame: bool,
}

impl App {
    /// Sets up fonts and the device, and starts reading the pictures.
    pub fn new(cc: &eframe::CreationContext<'_>, begin: Begin) -> Result<App, String> {
        let render = cc
            .wgpu_render_state
            .clone()
            .ok_or("the window has no GPU device")?;
        // Kept for the jobs that read pictures.
        let gpu = gpu::Gpu {
            adapter: render.adapter.clone(),
            device: render.device.clone(),
            queue: render.queue.clone(),
        };
        cc.egui_ctx.set_fonts(begin.fonts);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        if begin.script.is_some() {
            // Points equal pixels.
            cc.egui_ctx.set_pixels_per_point(1.0);
        }
        let mut scanner = Scanner::new(begin.folders.clone(), cc.egui_ctx.clone());
        scanner.check(&begin.items);
        let packs = load_packs(begin.folders.clone(), cc.egui_ctx.clone());
        let opener = Arc::new(Opener::new(begin.folders));
        let renders = Renders::new(
            Arc::clone(&opener),
            Arc::clone(&packs),
            gpu.clone(),
            cc.egui_ctx.clone(),
            begin.script.is_some(),
        );
        let mut app = App {
            render,
            gpu,
            scenes_dir: begin.scenes_dir,
            kept: HashMap::new(),
            items: begin.items,
            pictures: Pictures::default(),
            scanner,
            wall: WallView::default(),
            screen: Screen::Wall,
            map: None,
            leaving: Vec::new(),
            leaving_previews: Vec::new(),
            packs,
            freed: Vec::new(),
            opener,
            renders,
            close: CloseAsk::default(),
            last_input: None,
            drawn: Vec::new(),
            frames: None,
            last_frame: None,
            script: begin.script.map(Script::new),
            outcome: begin.outcome,
            times: Times {
                start: begin.start,
                names: None,
                printed: false,
            },
            first_frame: true,
        };
        app.want_pictures(&cc.egui_ctx);
        if let Some(world) = begin.world {
            app.open(&cc.egui_ctx, Tile::Drop, world);
        }
        Ok(app)
    }

    fn want_pictures(&mut self, ctx: &egui::Context) {
        let wanted: Vec<_> = self
            .items
            .iter()
            .filter_map(|i| Some((i.world.picture.as_deref()?, i.picture_date)))
            .collect();
        self.pictures.want(&wanted, &self.render, &self.gpu, ctx);
    }

    /// Starts opening a world, unless one is opening already.
    fn open(&mut self, ctx: &egui::Context, tile: Tile, spec: String) {
        let Some(job) = self.screen.begin(tile) else {
            return;
        };
        opening::start(Arc::clone(&self.opener), spec, job, ctx.clone());
        let now = Instant::now();
        self.frames = Some(Frames {
            start: now,
            last: now,
            longest: Duration::ZERO,
            work: Duration::ZERO,
            count: 0,
        });
    }

    /// Times the frames of an opening; a script run prints the longest.
    fn time_frame(&mut self) {
        let Some(frames) = &mut self.frames else {
            return;
        };
        let now = Instant::now();
        frames.longest = frames.longest.max(now - frames.last);
        frames.last = now;
        frames.count += 1;
        if self.screen.is_opening() {
            return;
        }
        if self.script.is_some() {
            let _ = writeln!(
                std::io::stdout(),
                "opening: longest frame {} ms, longest work in a frame {} ms, {} frames in {} ms",
                frames.longest.as_millis(),
                frames.work.as_millis(),
                frames.count,
                (now - frames.start).as_millis()
            );
        }
        self.frames = None;
    }

    /// Takes over what the workers have read.
    fn take_over(&mut self, ctx: &egui::Context) {
        while let Some(found) = self.scanner.take() {
            match found {
                Found::List(items) if items != self.items => {
                    self.wall.relist(&self.items, &items);
                    self.items = items;
                    self.want_pictures(ctx);
                }
                Found::List(_) => {}
                Found::InGame(states) => {
                    for (path, open) in states {
                        if let Some(item) = self.items.iter_mut().find(|i| i.world.path == path) {
                            item.in_game = open;
                        }
                    }
                }
            }
        }
        self.screen.poll();
        if let (Screen::Opened { name, world }, None) = (&self.screen, &self.map) {
            self.map = Some(MapScreen::new(
                Arc::clone(world),
                name.clone(),
                self.scenes_dir.clone(),
                self.kept.remove(&world.key),
                Arc::clone(&self.packs),
                self.gpu.clone(),
                ctx.clone(),
            ));
        }
        if let Some(map) = &mut self.map {
            if let Some(samples) = self.script.as_ref().and_then(Script::samples) {
                map.set_samples(samples);
            }
            map.take_over(&self.render, &mut self.freed);
        }
        for id in self.freed.drain(..) {
            self.render.renderer.write().free_texture(&id);
        }
        self.pictures.take_over(&self.render, ctx.input(|i| i.time));
    }

    /// Acts on keys, clicks, held and dropped folders and the focus.
    fn input(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (escape, click, focused, dropped) = ctx.input(|i| {
            let focused = i
                .events
                .iter()
                .any(|e| matches!(e, Event::WindowFocused(true)));
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (
                i.key_pressed(Key::Escape),
                i.pointer.primary_clicked(),
                focused,
                dropped,
            )
        });
        if focused {
            self.scanner.read_list();
        }
        if matches!(self.screen, Screen::Opened { .. }) {
            // The map may have a use of its own for Escape.
            if escape && !self.map.as_mut().is_some_and(MapScreen::escape) {
                self.go_back();
            }
            return;
        }
        if escape {
            self.screen.back();
        }
        if click {
            self.screen.dismiss();
        }
        let busy = self.screen.is_opening();
        if let Some(index) = self.wall.input(&ctx, ui.max_rect(), &self.items, busy) {
            let path = self.items[index].world.path.clone();
            let spec = path.to_string_lossy().into_owned();
            self.open(&ctx, Tile::World(path), spec);
        }
        match dropped.as_slice() {
            [] => {}
            _ if busy => {}
            [one] => {
                let spec = one.to_string_lossy().into_owned();
                self.open(&ctx, Tile::Drop, spec);
            }
            _ => {
                self.screen = Screen::Failed {
                    tile: Tile::Drop,
                    message: ONE_AT_A_TIME.to_string(),
                };
            }
        }
    }

    /// Back to the wall; what the game has open may have changed meanwhile.
    fn go_back(&mut self) {
        self.screen.back();
        if let Some(map) = self.map.take() {
            let key = map.key().to_path_buf();
            let (worker, preview, textures, kept) = map.close();
            if let Some(kept) = kept {
                self.kept.insert(key, kept);
            }
            self.leaving.retain(|w| !w.ended());
            self.leaving.push(worker);
            self.leaving_previews.retain(|w| !w.ended());
            self.leaving_previews.extend(preview);
            self.freed.extend(textures);
        }
        self.scanner.check(&self.items);
    }

    /// Draws the screen in hand; true while something is still changing.
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        self.drawn.clear();
        if let Screen::Opened { name, .. } = &self.screen {
            let name = name.clone();
            let screen = world_screen(ui);
            if screen.back {
                self.go_back();
                ui.ctx().request_repaint();
                return true;
            }
            let changing = self.map.as_mut().is_some_and(|map| {
                map.ui(
                    ui,
                    screen.below,
                    screen.bar,
                    &self.packs,
                    &mut self.renders,
                    &mut self.drawn,
                )
            });
            // After the map, which says how much of the bar is left for the name.
            let end = self.map.as_ref().and_then(MapScreen::name_end);
            let end = end.unwrap_or(screen.bar.right() - 16.0);
            world_name(ui, screen.bar, &name, end, &mut self.drawn);
            return changing;
        }
        let mark = match &self.screen {
            Screen::Opening { tile, .. } => Mark::Opening(tile),
            Screen::Failed { tile, message } => Mark::Failed(tile, message),
            Screen::Wall | Screen::Opened { .. } => Mark::Free,
        };
        let changing = self
            .wall
            .draw(ui, &self.items, &self.pictures, mark, &mut self.drawn);
        let held: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !held.is_empty() && !self.screen.is_opening() {
            held_folders(ui, &held, &mut self.drawn);
        }
        changing
    }

    /// Prints, once, how long the names and the pictures took to be on screen.
    fn report_times(&mut self, changing: bool) {
        let spent = self.times.start.elapsed();
        let names = *self.times.names.get_or_insert(spent);
        if self.times.printed || self.pictures.pending() > 0 || changing {
            return;
        }
        self.times.printed = true;
        let _ = writeln!(
            std::io::stdout(),
            "first frame with all names: {} ms\nall pictures: {} ms",
            names.as_millis(),
            spent.as_millis()
        );
    }

    /// Tells the queue whether the window is in use, so that it keeps its GPU steps short.
    fn tell_in_use(&mut self, ctx: &egui::Context) {
        let since = self.last_input.map(|at| at.elapsed());
        let left = since.and_then(|since| IN_USE.checked_sub(since));
        if let Some(left) = left {
            // To tell when it is over.
            ctx.request_repaint_after(left);
        }
        // A held key or button sends nothing more, but still counts: the camera may be flying.
        let held = ctx.input(|i| !i.keys_down.is_empty() || i.pointer.any_down());
        let loading = self.map.as_ref().is_some_and(MapScreen::loading);
        self.renders.set_in_use(left.is_some() || held || loading);
    }

    /// Hides the window, goes on with the script and closes when it has ended.
    fn drive(&mut self, ctx: &egui::Context, changing: bool) {
        if self.script.is_none() {
            return;
        }
        self.report_times(changing);
        if std::mem::take(&mut self.first_frame) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        let Some(script) = &mut self.script else {
            return;
        };
        if let Some(path) = self.map.as_mut().and_then(MapScreen::take_saved) {
            let _ = writeln!(std::io::stdout(), "saved {}", path.display());
        }
        if let Some(pictures) = self.map.as_mut().and_then(MapScreen::take_pictures) {
            script.pictured(pictures);
        }
        let map = self.map.as_ref().and_then(|m| m.line(&self.renders));
        // A script waits for the queue too.
        let changing = changing || self.renders.unfinished();
        if let Some(ended) = script.advance(ctx, changing, &self.drawn, map.as_deref()) {
            if let Ok(mut outcome) = self.outcome.lock() {
                *outcome = Some(ended);
            }
            self.script = None;
            // A script's own end asks nothing.
            self.close.close(ctx);
        }
    }
}

impl Drop for App {
    /// The program waits for its preview workers, and for its map workers, which save their icon cache as they end.
    fn drop(&mut self) {
        if let Some(map) = self.map.take() {
            let (worker, preview, ..) = map.close();
            self.leaving.push(worker);
            self.leaving_previews.extend(preview);
        }
        for worker in self.leaving.drain(..) {
            worker.stop();
            worker.join();
        }
        for worker in self.leaving_previews.drain(..) {
            worker.stop();
            worker.join();
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.script.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        // Here and not in `ui`, which a minimized window skips.
        self.close.check(ctx, self.renders.unfinished());
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(script) = &mut self.script {
            script.feed(raw);
        }
        self.close.filter(raw);
        let used = raw.events.iter().any(|e| {
            matches!(
                e,
                Event::PointerMoved(_)
                    | Event::PointerButton { .. }
                    | Event::MouseWheel { .. }
                    | Event::Key { .. }
                    | Event::Text(_)
            )
        });
        if used {
            self.last_input = Some(Instant::now());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let begun = Instant::now();
        let ctx = ui.ctx().clone();
        // A screen too small for the first size gets the window over all of it.
        if self.script.is_none() && std::mem::take(&mut self.first_frame) {
            let monitor = ctx.input(|i| i.viewport().monitor_size);
            if monitor.is_some_and(|m| m.x <= crate::FIRST_SIZE[0] || m.y <= crate::FIRST_SIZE[1]) {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        self.time_frame();
        self.take_over(&ctx);
        if !self.close.asking() {
            self.input(ui);
        }
        let changing = self.draw(ui)
            || self.pictures.pending() > 0
            || self.scanner.busy()
            || self.screen.is_opening();
        self.close.show(&ctx, &mut self.drawn);
        self.tell_in_use(&ctx);
        if let Some(frames) = &mut self.frames {
            frames.work = frames.work.max(begun.elapsed());
        }
        if let (Some(script), Some(last)) = (&mut self.script, self.last_frame.replace(begun)) {
            script.timed(begun - last, begun.elapsed());
        }
        self.drive(&ctx, changing);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }
}
