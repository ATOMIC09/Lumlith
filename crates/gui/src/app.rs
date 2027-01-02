//! The program behind the window.

mod asking;
mod carry;
mod drive;
mod file_screen;
mod updating;
mod wall_screen;

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, FontDefinitions, Key, ViewportCommand};
use eframe::egui_wgpu::RenderState;
use project::{Edition, Places};

use carry::Old;
pub use carry::{Carried, Geometry, Slot};

use crate::about::{About, Notes};
use crate::areas::Areas;
use crate::card::Card;
use crate::changed::Changed;
use crate::choose::{self, Change, Choose};
use crate::close_ask::{CloseAsk, Lost, only_answers};
use crate::file_list::{FileList, Listed, is_world_file};
use crate::focus::Keys;
use crate::iso_worker::IsoWorker;
use crate::light::{self, Light};
use crate::look_hold;
use crate::look_row::{self, Look};
use crate::map_screen::{Kept, MapScreen};
use crate::map_worker::{MapWorker, SharedPacks, load_packs};
use crate::newer::{self, Newer};
use crate::opened::{held_folders, world_name, world_screen};
use crate::opening::{self, Opener, Screen, Tile, World};
use crate::pictures::Pictures;
use crate::preview_worker::PreviewWorker;
use crate::queue_host::Host;
use crate::renders::Renders;
use crate::save_picture;
use crate::saving::{Saving, Switches};
use crate::scan::{Found, Item, Scanner};
use crate::scene_ask::{SceneAsk, Then};
use crate::scene_open::{Scenes, Source, is_scene_file};
use crate::script::Script;
use crate::self_update::{self, SelfUpdate};
use crate::switch;
use crate::theme;
use crate::update_box::UpdateBox;
use crate::wall::WallView;

/// A path supplied by a script or a desktop that winit does not handle.
pub fn dropped_file(path: PathBuf) -> egui::DroppedFileHandle {
    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    Arc::new(Dropped(path))
}

/// How a script run ended.
pub type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

/// What the window starts with.
pub struct Begin {
    /// Where worlds are, and the folders the user chose.
    pub places: Places,
    /// Where files are saved, and whether a render writes its scene file.
    pub saving: Saving,
    /// What is known of the newest release.
    pub newer: Newer,
    /// The program's update of itself.
    pub update: SelfUpdate,
    /// The changes of releases read so far.
    pub notes: Notes,
    /// The worlds read before the window opened.
    pub items: Vec<Item>,
    /// A world to open at once.
    pub world: Option<String>,
    /// The interface fonts.
    pub fonts: FontDefinitions,
    /// A script run.
    pub script: Option<Script>,
    /// The program runs a script, which the window's end has to have finished.
    pub scripted: bool,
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

/// How long the end of the program waits for the workers that write nothing that must be kept.
const LEAVE_WAIT: Duration = Duration::from_millis(500);
/// How long after the last input the window still counts as in use.
const IN_USE: Duration = Duration::from_secs(1);

/// The window's state.
pub struct App {
    #[cfg(target_os = "linux")]
    wayland_drop: Option<crate::wayland_drop::FileDrops>,
    render: RenderState,
    gpu: gpu::Gpu,
    saving: Saving,
    /// The choosing of the game's and the worlds' folders.
    choose: Choose,
    /// What is known of the newest release.
    newer: Newer,
    /// The program's update of itself.
    update: SelfUpdate,
    /// What the box of a download remembers.
    update_box: UpdateBox,
    /// The scene files being opened.
    scenes: Scenes,
    /// How the worlds closed in this run were left.
    kept: HashMap<PathBuf, Kept>,
    items: Vec<Item>,
    /// Whether there is a Java game; `None` until it has been looked for.
    java_found: Option<bool>,
    pictures: Pictures,
    scanner: Scanner,
    wall: WallView,
    /// The name in the first screen's bar and its panel.
    about: About,
    screen: Screen<Arc<World>>,
    /// The worlds of a file, while their list or a world from it is on screen.
    file: Option<FileList>,
    /// A file whose worlds are being read.
    listing: Option<Receiver<Listed>>,
    /// The map of the opened world.
    map: Option<MapScreen>,
    /// Workers of closed maps that may still be saving.
    leaving: Vec<MapWorker>,
    /// Workers of closed previews that may still be ending.
    leaving_previews: Vec<PreviewWorker>,
    /// Workers of closed isometric views that may still be saving.
    leaving_isos: Vec<IsoWorker>,
    packs: SharedPacks,
    /// Textures to free before the next frame is drawn.
    freed: Vec<egui::TextureId>,
    /// Opens all worlds, the wall's and the queue's.
    opener: Arc<Opener>,
    renders: Renders,
    close: CloseAsk,
    /// What the question before an update is about.
    update_lost: Lost,
    /// The question before a scene is lost.
    ask: SceneAsk,
    /// The world left last, whose kept scene alone may have something unsaved.
    left: Option<PathBuf>,
    /// The window was closed and nothing holds that back.
    closing: bool,
    keys: Keys,
    /// A control had the focus before this frame's input.
    had_focus: bool,
    /// When the last pointer, key or wheel event came.
    last_input: Option<Instant>,
    /// The texts of the last frame, for scripts.
    drawn: Vec<String>,
    frames: Option<Frames>,
    /// Watches the opened world's folder and reads it again.
    changed: Changed,
    /// The next map is of a world that was read again.
    reread: bool,
    /// When the frame before was begun, for a script's frame times.
    last_frame: Option<Instant>,
    script: Option<Script>,
    outcome: Outcome,
    times: Times,
    first_frame: bool,
    /// What is known of the window's graphics device.
    card: Arc<Card>,
    /// Where what outlives a lost window goes.
    slot: Slot,
    lasting: carry::Lasting,
    back: carry::Back,
    window: Option<Geometry>,
    flown: bool,
    /// Path tracing is on, for the next window.
    path_tracing: bool,
    /// The isometric view's look, for the next window.
    iso_look: Look,
    /// The light of the map, as last seen, for the next window.
    light: Light,
    /// Shading is on, for the next window.
    shading: bool,
    /// The chunk grid is on, for the next window.
    chunk_grid: bool,
    /// "Places" is on, for the next window.
    places: bool,
}

impl App {
    /// Sets up fonts and the device, and starts reading the pictures.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        slot: Slot,
        card: Arc<Card>,
    ) -> Result<App, String> {
        let render = cc
            .wgpu_render_state
            .clone()
            .ok_or("the window has no GPU device")?;
        card.watch(&render.device, &cc.egui_ctx);
        // Only now, so that a window that fails to start leaves it for the next.
        let Carried { begin, old } = carry::take(&slot).ok_or("nothing to start with")?;
        // Kept for the jobs that read pictures.
        let gpu = gpu::Gpu {
            adapter: render.adapter.clone(),
            device: render.device.clone(),
            queue: render.queue.clone(),
        };
        cc.egui_ctx.set_fonts(begin.fonts.clone());
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        if let Some(script) = &begin.script {
            look_hold::never(&cc.egui_ctx);
            // Whatever the screen's scale: the script's, or points equal pixels.
            cc.egui_ctx.set_pixels_per_point(script.scale());
        }
        let mut scanner = Scanner::new(begin.places.clone(), cc.egui_ctx.clone());
        scanner.check(&begin.items);
        scanner.find_java();
        // In the background: nothing here waits for the answer.
        let mut newer = begin.newer;
        let scripted = begin.scripted && !self_update::SCRIPTS_COUNT;
        if newer::asks(old.is_none(), scripted, begin.saving.updates())
            && let Some(url) = self_update::latest_url()
        {
            newer = Newer::ask(url, cc.egui_ctx.clone());
        }
        let mut old = old;
        // What was read and opened before stays.
        let (opener, packs) = old.as_ref().map_or_else(
            || {
                let packs = load_packs(begin.places.clone(), cc.egui_ctx.clone());
                (Arc::new(Opener::new(begin.places.clone())), packs)
            },
            |old| old.shared(),
        );
        let (queue, view) = old.as_mut().map(Old::take_renders).unwrap_or_default();
        let host = Host {
            opener: Arc::clone(&opener),
            packs: Arc::new(Mutex::new(Arc::clone(&packs))),
            ctx: cc.egui_ctx.clone(),
            card: Arc::clone(&card),
        };
        let renders = Renders::new(host, gpu.clone(), queue, view, begin.script.is_some());
        let mut about = About::new(begin.places.folders.map_cache_root(), begin.scripted);
        about.notes = begin.notes;
        let lasting = carry::Lasting {
            places: begin.places,
            fonts: begin.fonts,
            scripted: begin.scripted,
            outcome: Arc::clone(&begin.outcome),
        };
        let mut app = App {
            #[cfg(target_os = "linux")]
            wayland_drop: if begin.script.is_none() {
                crate::wayland_drop::FileDrops::new(cc)
            } else {
                None
            },
            render,
            gpu,
            scenes: Scenes::new(begin.saving.ask_beside()),
            choose: Choose::new(lasting.places.clone(), begin.saving.ask_beside()),
            saving: begin.saving,
            newer,
            update: begin.update,
            update_box: UpdateBox::default(),
            kept: HashMap::new(),
            items: begin.items,
            java_found: None,
            pictures: Pictures::default(),
            scanner,
            wall: WallView::new(
                cfg!(any(windows, target_os = "linux"))
                    && lasting.places.folders.worlds_dir.is_none(),
            ),
            about,
            screen: Screen::Wall,
            file: None,
            listing: None,
            map: None,
            leaving: Vec::new(),
            leaving_previews: Vec::new(),
            leaving_isos: Vec::new(),
            packs,
            freed: Vec::new(),
            opener,
            renders,
            close: CloseAsk::default(),
            update_lost: Lost::default(),
            ask: SceneAsk::default(),
            left: None,
            closing: false,
            keys: Keys::default(),
            had_focus: false,
            last_input: None,
            drawn: Vec::new(),
            frames: None,
            changed: Changed::new(&cc.egui_ctx),
            reread: false,
            last_frame: None,
            script: begin.script,
            outcome: begin.outcome,
            times: Times {
                start: begin.start,
                names: None,
                printed: false,
            },
            first_frame: true,
            card,
            slot,
            lasting,
            back: carry::Back::default(),
            window: None,
            flown: false,
            path_tracing: false,
            iso_look: Look::Preview,
            light: Light::default(),
            shading: true,
            chunk_grid: false,
            places: true,
        };
        // The window before, if there was one, has them as they were left.
        app.recall_switches(&cc.egui_ctx);
        if let Some(old) = old {
            // The window was made where the old one was.
            app.first_frame = app.script.is_some();
            app.take_on(&cc.egui_ctx, old);
        }
        app.want_pictures(&cc.egui_ctx);
        if let Some(world) = begin.world {
            if is_world_file(Path::new(&world)) {
                app.list_file(&cc.egui_ctx, Path::new(&world));
            } else {
                app.open(&cc.egui_ctx, Tile::Drop, world);
            }
        }
        Ok(app)
    }

    fn want_pictures(&mut self, ctx: &egui::Context) {
        let listed = self.file.iter().flat_map(|list| &list.items);
        let wanted: Vec<_> = self
            .items
            .iter()
            .chain(listed)
            .filter_map(|i| Some((i.world.picture.as_deref()?, i.picture_date)))
            .collect();
        self.pictures.want(&wanted, &self.render, &self.gpu, ctx);
    }

    /// Starts opening a world, unless one is opening already.
    fn open(&mut self, ctx: &egui::Context, tile: Tile, spec: String) {
        let Some(job) = self.begin(tile) else {
            return;
        };
        self.scenes.forget();
        opening::start(Arc::clone(&self.opener), spec, job, ctx.clone());
    }

    /// Starts opening a scene, or a world for one that waits.
    fn open_scene(&mut self, ctx: &egui::Context, tile: Tile, source: Source) {
        let Some(job) = self.begin(tile) else {
            return;
        };
        let opener = Arc::clone(&self.opener);
        self.scenes.start(opener, source, job, ctx.clone());
    }

    /// Makes ready to open from `tile`; `None` while a world is opening or open.
    fn begin(&mut self, tile: Tile) -> Option<opening::Job<Arc<World>>> {
        self.about.close();
        let job = self.screen.begin(tile)?;
        let now = Instant::now();
        self.frames = Some(Frames {
            start: now,
            last: now,
            longest: Duration::ZERO,
            work: Duration::ZERO,
            count: 0,
        });
        Some(job)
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

    /// Sets the switches as remembered.
    fn recall_switches(&mut self, ctx: &egui::Context) {
        let kept = self.saving.switches();
        let light = Light {
            shading: kept.shading,
            water: kept.water_depth,
            ..Light::default()
        };
        light::set(ctx, light);
        switch::set_path_tracing(ctx, kept.path_tracing);
        look_row::set_iso_look(ctx, Look::of_iso(kept.iso_look));
        switch::set_shading(ctx, kept.iso_shading);
        switch::set_chunk_grid(ctx, kept.chunk_grid);
        switch::set_places(ctx, kept.places);
        switch::set_remove_noise(ctx, kept.remove_noise);
        switch::set_render_file(ctx, kept.file);
    }

    /// Has the switches the user turned remembered.
    fn remember_switches(&mut self, ctx: &egui::Context) {
        let light = light::current(ctx);
        self.saving.remember_switches(Switches {
            shading: light.shading,
            water_depth: light.water,
            chunk_grid: switch::chunk_grid(ctx),
            places: switch::places(ctx),
            iso_shading: switch::shading(ctx),
            path_tracing: switch::path_tracing(ctx),
            iso_look: look_row::iso_look(ctx).iso(),
            remove_noise: switch::remove_noise(ctx),
            file: switch::render_file(ctx),
        });
    }

    /// Acts on a folder the user chose.
    fn chosen(&mut self, ctx: &egui::Context) {
        match self.choose.poll(&mut self.saving) {
            Some(Change::Game) => self.read_packs(ctx),
            Some(Change::Worlds) => self.scanner.read_list(),
            // As a dropped folder, which a waiting scene goes with.
            Some(Change::World(folder)) => self.want(ctx, Then::Drop(folder)),
            None => {}
        }
    }

    /// Has the first screen say which game it misses.
    fn tell_missing(&mut self) {
        let has = |edition| self.items.iter().any(|i| i.world.edition == edition);
        (self.choose.game_missing, self.choose.java_missing) = choose::missing(
            self.packs.get().map(Result::is_ok),
            self.java_found,
            has(Edition::Bedrock),
            has(Edition::Java),
        );
    }

    /// Reads the packs anew; an open world shows its map with them.
    fn read_packs(&mut self, ctx: &egui::Context) {
        self.packs = load_packs(self.lasting.places.clone(), ctx.clone());
        self.renders.set_packs(Arc::clone(&self.packs));
        // A Java world has game files of its own.
        let windows = matches!(&self.screen, Screen::Opened { world, .. } if world.own.is_none());
        if windows && self.map.is_some() {
            self.back.tab = self.map.as_ref().map(MapScreen::tab);
            // Its workers have the old packs; a new one is made in `take_over`.
            self.close_map();
            // Other files may have the blocks.
            self.forget_missing();
        }
    }

    /// Takes over what the workers have read.
    fn take_over(&mut self, ctx: &egui::Context) {
        while let Some(found) = self.scanner.take() {
            match found {
                Found::List(items) if items != self.items => {
                    self.relist(&items);
                    self.items = items;
                    self.want_pictures(ctx);
                }
                Found::List(_) => {}
                Found::Java(found) => self.java_found = Some(found),
                Found::InGame(states) => {
                    for (path, open) in states {
                        if let Some(item) = self.items.iter_mut().find(|i| i.world.path == path) {
                            item.in_game = open;
                        }
                    }
                }
            }
        }
        if let Some(file) = self.scenes.chosen() {
            // Asked for in an opened world too, which is then left for the scene's.
            if matches!(self.screen, Screen::Opened { .. }) {
                self.go_back();
            }
            self.leave_list(ctx);
            self.open_scene(ctx, Tile::Drop, Source::File(file));
        }
        self.take_listing(ctx);
        self.screen.poll();
        if matches!(self.screen, Screen::Failed { .. }) {
            self.scenes.keep_missing();
        }
        if matches!(self.screen, Screen::Opened { .. }) {
            self.about.close();
            if let Some(list) = &mut self.file {
                list.agreed = false;
            }
        }
        if let Some((name, world)) = self.changed.poll() {
            self.replace(name, world);
        }
        if let (Screen::Opened { name, world }, None) = (&self.screen, &self.map) {
            // Another world takes over: the question was answered, so the scene goes.
            if let Some(left) = self.left.take()
                && left != world.key
                && let Some(kept) = self.kept.get_mut(&left)
                && kept.unsaved()
            {
                kept.drop_scene();
            }
            self.map = Some(MapScreen::new(
                Arc::clone(world),
                name.clone(),
                self.kept.remove(&world.key),
                world.packs(&self.packs),
                self.gpu.clone(),
                ctx.clone(),
                self.saving.places_file(),
            ));
            if std::mem::take(&mut self.reread)
                && let Some(map) = &mut self.map
            {
                map.fit_boxes();
            }
            if let Some(opened) = self.scenes.take_scene()
                && let Some(map) = &mut self.map
            {
                let (scene, file) = *opened;
                map.show_scene(&scene, file);
            }
        }
        if let Some(map) = &mut self.map {
            if let Some(samples) = self.script.as_ref().and_then(Script::samples) {
                map.set_samples(samples);
            }
            if let Some(degrees) = self.script.as_ref().and_then(Script::sun_turn) {
                map.set_sun_turn(degrees);
            }
            map.take_over(&self.render, &mut self.freed);
            if let Some(tab) = self.back.tab.take() {
                map.show_tab(tab);
            }
        }
        for id in self.freed.drain(..) {
            self.render.renderer.write().free_texture(&id);
        }
        self.pictures.take_over(&self.render, ctx.input(|i| i.time));
    }

    /// Acts on keys, clicks, held and dropped folders and the focus.
    fn input(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (escape, focused, dropped) = ctx.input(|i| {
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
            (i.key_pressed(Key::Escape), focused, dropped)
        });
        if focused {
            self.scanner.read_list();
        }
        if matches!(self.screen, Screen::Opened { .. }) {
            // Escape first takes the focus away, which egui has done; a field has its own use
            // for it. Then the map may have one.
            let editing = self.map.as_ref().is_some_and(MapScreen::editing);
            let taken = self.had_focus && !editing;
            // The large view goes first, whatever has the focus.
            let back = escape && !editing && self.renders.close_large();
            if escape && !back && !taken && !self.map.as_mut().is_some_and(MapScreen::escape) {
                self.go_back();
            }
            // A world, a file of worlds or a scene file opens as on the first page; anything else is
            // left alone, so that a slip does not end the work.
            if let [one] = dropped.as_slice()
                && (project::is_world(one) || is_scene_file(one) || is_world_file(one))
            {
                self.want(&ctx, Then::Drop(one.clone()));
            }
            return;
        }
        if self.file.is_some() {
            self.file_input(ui, &dropped, escape);
        } else {
            self.wall_input(ui, &dropped);
        }
    }

    /// Opens a world or scene file at `path`, or the world dropped for a waiting scene.
    fn open_path(&mut self, ctx: &egui::Context, path: &Path) {
        match self.scenes.dropped(path) {
            Source::Plain(spec) => self.open(ctx, Tile::Drop, spec),
            source => self.open_scene(ctx, Tile::Drop, source),
        }
    }

    /// Back to the wall; what the game has open may have changed meanwhile.
    fn go_back(&mut self) {
        self.screen.back();
        self.close_map();
        self.forget_missing();
        self.forget_info();
        // The note of a saved map stays until the world is left.
        self.saving.map.forget_note();
        self.changed.forget();
        self.scanner.check(&self.items);
    }

    /// What was found missing in the world just left is found anew.
    fn forget_missing(&mut self) {
        let left = self.left.as_ref().and_then(|left| self.kept.get_mut(left));
        if let Some(kept) = left {
            kept.forget_missing();
        }
    }

    /// Ends the screen of the opened world, keeping how it was left.
    fn close_map(&mut self) {
        let Some(map) = self.map.take() else {
            return;
        };
        let key = map.key().to_path_buf();
        self.left = Some(key.clone());
        let (worker, preview, iso, textures, kept) = map.close();
        if let Some(kept) = kept {
            self.kept.insert(key, kept);
        }
        self.leaving.retain(|w| !w.ended());
        self.leaving.push(worker);
        self.leaving_previews.retain(|w| !w.ended());
        self.leaving_previews.extend(preview);
        self.leaving_isos.retain(|w| !w.ended());
        self.leaving_isos.extend(iso);
        self.freed.extend(textures);
    }

    /// Puts the world read again in the place of the one on screen, on the same tab.
    fn replace(&mut self, name: String, world: Arc<World>) {
        if !matches!(self.screen, Screen::Opened { .. }) {
            return;
        }
        self.back.tab = self.map.as_ref().map(MapScreen::tab);
        self.close_map();
        self.screen = Screen::Opened { name, world };
        self.reread = true;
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
                    &mut self.renders,
                    &mut self.saving,
                    &mut self.choose,
                    &mut self.drawn,
                )
            });
            // The map has the name in its bar, unless it could not be shown at all.
            if !self.map.as_ref().is_some_and(MapScreen::bar_drawn) {
                let end = screen.bar.right() - 16.0;
                world_name(ui, screen.bar, &name, end, &mut self.drawn);
            }
            if self.map.as_mut().is_some_and(MapScreen::take_open_scene) {
                self.want(ui.ctx(), Then::ChooseScene);
            }
            if let Some(new) = self.map.as_mut().and_then(MapScreen::take_wants_box) {
                self.want(ui.ctx(), Then::NewBox(new));
            }
            let area = Areas::of(screen.below, ui.ctx().pixels_per_point()).main;
            if self.changed.ui(ui, screen.bar, area, &mut self.drawn)
                && let Screen::Opened { world, .. } = &self.screen
            {
                let spec = world.named.clone();
                let opener = Arc::clone(&self.opener);
                let answer = opening::again(opener, spec, ui.ctx().clone());
                self.changed.reading(answer);
            }
            self.held(ui);
            return changing || self.changed.busy();
        }
        if self.file.is_some() {
            self.draw_file(ui)
        } else {
            self.draw_wall(ui)
        }
    }

    /// Says over the window what dropping what is held over it would do.
    fn held(&mut self, ui: &egui::Ui) {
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
    }

    /// Draws the right click's menu and puts what it copied on the clipboard. A script run
    /// prints that instead: the machine's clipboard is not the script's.
    fn menu(&mut self, ctx: &egui::Context) {
        let blocked = self.close.asking() || self.ask.asking() || self.update_blocks();
        let Some(map) = &mut self.map else {
            return;
        };
        if blocked {
            map.close_menu();
        }
        map.paint_menu(ctx, &mut self.drawn);
        if let Some(address) = map.take_report() {
            self.about.visit(address);
        }
        match map.take_copy() {
            Some(text) if self.script.is_some() => {
                let _ = writeln!(std::io::stdout(), "copied: {text}");
            }
            Some(text) => ctx.copy_text(text),
            None => {}
        }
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
}

impl App {
    /// Waits for what must be kept, and for nothing else: the map workers' icons and region
    /// files, a saved map's leaving nothing half done, and the pictures and render files being
    /// written. The other workers get
    /// [`LEAVE_WAIT`]: one that the graphics driver holds longer, building a pipeline, ends with
    /// the program.
    fn write_what_is_kept(&mut self) {
        // Cancelled here, as the quick exit drops nothing.
        self.saving.map.end();
        if let Some(map) = self.map.take() {
            let (worker, preview, iso, ..) = map.close();
            self.leaving.push(worker);
            self.leaving_previews.extend(preview);
            self.leaving_isos.extend(iso);
        }
        // All are told first, so that none goes on while another is waited for.
        self.leaving.iter().for_each(MapWorker::stop);
        self.leaving_isos.iter().for_each(IsoWorker::stop);
        self.leaving_previews.iter().for_each(PreviewWorker::stop);
        let until = Instant::now() + LEAVE_WAIT;
        let pause = Duration::from_millis(5);
        // For the files only: letting go of what a map worker holds can take many seconds.
        while !self.leaving.iter().all(MapWorker::saved) {
            std::thread::sleep(pause);
        }
        self.renders.close(until);
        for worker in self.leaving_previews.drain(..) {
            // One that still has a picture to hand over is waited for.
            while !worker.ended() && (Instant::now() < until || save_picture::unwritten()) {
                std::thread::sleep(pause);
            }
            if worker.ended() {
                worker.join();
            }
        }
        for worker in self.leaving_isos.drain(..) {
            while !worker.ended() && Instant::now() < until {
                std::thread::sleep(pause);
            }
            if worker.ended() {
                worker.join();
            }
        }
        while save_picture::unwritten() {
            std::thread::sleep(pause);
        }
    }
}

impl Drop for App {
    /// A window that ends without having been closed still writes what must be kept.
    /// A window whose device is lost, or ends in a panic, leaves the rest to the next one.
    fn drop(&mut self) {
        if self.card.lost() || std::thread::panicking() {
            self.carry_out();
            return;
        }
        self.write_what_is_kept();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.script.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        // Here and not in `ui`, which a minimized window skips.
        if self.card.lost() || ctx.input(|i| i.viewport().close_requested()) {
            look_hold::release(ctx);
        }
        if self.card.lost() {
            self.close.close(ctx);
            return;
        }
        // A minimized window skips `ui`, and the question below needs to know.
        self.saving.map.poll(ctx);
        self.follow_update(ctx);
        let requested = ctx.input(|i| i.viewport().close_requested());
        // Renders first, then the scene. While the scene's question is open, the window stays.
        if requested && self.ask.asking() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        } else {
            let lost = Lost::of(self.renders.unfinished(), self.saving.map.running());
            self.close.check(ctx, lost);
            if requested && !self.close.asking() && !self.close.sure() {
                if let Some(map) = &mut self.map {
                    map.finish_typing();
                }
                if self.scene_at_stake() {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    self.want(ctx, Then::Close);
                }
            }
        }
        // The window goes at once; the workers end, and what is left is saved, with it hidden.
        if requested && !self.close.asking() && !self.ask.asking() {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.closing = true;
        }
    }

    /// The window was closed: once the files are written the program ends here, before the
    /// graphics device and all that was loaded are taken apart. The system takes the memory back
    /// in one go. eframe has nothing left to do that is used: without its `persistence` feature
    /// it saves neither the window's place nor anything else.
    fn on_exit(&mut self) {
        // Not after an error of the window, and not on the way to a new window.
        if !self.closing || self.card.lost() || std::thread::panicking() {
            return;
        }
        self.write_what_is_kept();
        // The world on screen is never dropped, so its copy is deleted here.
        project::delete_held_before_exit();
        crate::end(self.lasting.scripted, &self.outcome);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(target_os = "linux")]
        if let Some(drops) = &mut self.wayland_drop {
            drops.feed(raw);
        }
        if let Some(script) = &mut self.script {
            script.feed(raw);
        }
        self.had_focus = ctx.memory(|m| m.focused()).is_some();
        // Here too: a window that lost the focus may not be drawn again soon.
        if raw
            .events
            .iter()
            .any(|e| matches!(e, Event::WindowFocused(false)))
        {
            look_hold::focus_lost(ctx);
        }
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
        // Tab is ours on every screen: egui would go through the controls as they are drawn.
        self.keys.take(ctx, raw, true);
        // After Tab is taken: the question's filter would drop it.
        self.close.filter(raw);
        if self.ask.asking() {
            only_answers(raw);
            raw.hovered_files.clear();
        }
        self.filter_for_update(raw);
        let blocked = self.close.asking() || self.ask.asking() || self.update_blocks();
        if let Some(map) = &mut self.map {
            if blocked {
                map.close_menu();
            }
            map.menu_filter(ctx, raw);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let begun = Instant::now();
        let ctx = ui.ctx().clone();
        // Nothing more is done with a lost device; the window closes.
        if self.card.lost() {
            self.hold_back(&ctx);
            return;
        }
        self.remember_window(&ctx);
        // A screen too small for the first size gets the window over all of it.
        if self.script.is_none() && std::mem::take(&mut self.first_frame) {
            let monitor = ctx.input(|i| i.viewport().monitor_size);
            if monitor.is_some_and(|m| m.x <= crate::FIRST_SIZE[0] || m.y <= crate::FIRST_SIZE[1]) {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        self.time_frame();
        self.saving.poll();
        self.saving.map.poll(&ctx);
        self.chosen(&ctx);
        self.take_over(&ctx);
        self.tell_missing();
        let world = match &self.screen {
            Screen::Opened { world, .. } => Some(&world.open),
            _ => None,
        };
        self.changed.watch(&ctx, world);
        if !self.close.asking() && !self.update_blocks() && !self.ask.asking() {
            self.input(ui);
        }
        let changing = self.draw(ui)
            || self.pictures.pending() > 0
            || self.scanner.busy()
            || self.screen.is_opening()
            || self.scenes.asking()
            || self.saving.asking()
            || self.saving.map.busy()
            || self.choose.asking()
            || (self.map.is_some() && self.packs.get().is_none());
        let large = self.map.as_mut().is_some_and(MapScreen::take_large_shown);
        self.renders.end_frame(large);
        self.remember_switches(&ctx);
        // Before the system's windows open: "Save" may want one.
        self.show_scene_ask(&ctx);
        self.saving.open(frame, &ctx);
        self.choose.ask(frame, &ctx);
        self.scenes.ask(frame, self.saving.scene_folder(), &ctx);
        self.menu(&ctx);
        // Whatever took the preview off the screen, or the pointer's button up.
        look_hold::sweep(&ctx);
        if self.close.asking() || self.ask.asking() {
            look_hold::release(&ctx);
        }
        self.close.show(&ctx, &mut self.drawn);
        if !self.close.asking() {
            self.show_update(&ctx);
        }
        self.say_reset(&ctx);
        self.keys.finish(
            &ctx,
            self.close.asking() || self.update_blocks() || self.ask.asking(),
        );
        self.tell_in_use(&ctx);
        if let Some(frames) = &mut self.frames {
            frames.work = frames.work.max(begun.elapsed());
        }
        if let (Some(script), Some(last)) = (&mut self.script, self.last_frame.replace(begun)) {
            script.timed(begun - last, begun.elapsed());
        }
        self.drive(&ctx, changing);
        if self.card.lost() || !self.card.can_draw(&self.render.queue) {
            self.hold_back(&ctx);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }
}

#[cfg(test)]
mod tests {
    /// Without the feature "Copy" silently reaches nothing outside of a script.
    #[test]
    fn the_window_is_built_with_the_clipboard() {
        let manifest = include_str!("../Cargo.toml");
        let eframe = manifest.lines().find(|l| l.starts_with("eframe = "));
        assert!(eframe.is_some_and(|l| l.contains("\"clipboard\"")));
    }
}
