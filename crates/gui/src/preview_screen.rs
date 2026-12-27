//! The preview tab: the render box in 3D, flown through with keys and pointer.

mod saved;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, Event, Key, Pos2, Rect, Sense, TextureId, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use project::{JobState, Lens, Picture, SceneBox, SceneCamera, SceneFile, Sun};
use world::Dimension;

use crate::areas::{Areas, message};
use crate::box_settings::BoxSettings;
use crate::fly;
use crate::look_hold;
use crate::look_row::Look;
use crate::map_screen::wheel_levels;
use crate::map_worker::SharedPacks;
use crate::opening::World;
use crate::output_fields::{OutputFields, estimate};
use crate::preview_column::{self, Aside};
use crate::preview_parts::{Bar, Plate, flown, status};
use crate::preview_tabs::{self, View};
use crate::preview_worker::{Message, PreviewWorker, Want};
use crate::save_picture::Take;
use crate::switch;
use crate::view_keys;
use crate::views_box::ViewsBox;
use crate::{focus, pixels, theme};
use saved::{Glide, rename};

/// The most samples the preview itself goes to.
const MOST_SAMPLES: u32 = 1024;
/// Seconds after a drag movement in which the camera or the time still counts as moving.
const DRAG_REST: f64 = 0.15;
/// Seconds the speed is shown after the wheel was turned.
const SPEED_SHOWN: f64 = 1.5;
/// Said when the worker ends without a word.
const STOPPED: &str = "The 3D view stopped.";
/// Said while the box loads.
const LOADING: &str = "Loading the box";

/// The eye and unit direction of a ray.
type Ray = ([f64; 3], [f64; 3]);

/// The box a preview was asked for.
type BoxOf = (Dimension, SceneBox);

/// The picture the window holds.
struct Shown {
    texture: TextureId,
    /// Its size in pixels.
    size: [u32; 2],
}

/// The preview of the box of the world on screen.
pub struct PreviewScreen {
    world: Arc<World>,
    packs: SharedPacks,
    gpu: gpu::Gpu,
    /// The blocks without files of the boxes loaded, not yet taken.
    missing: Vec<(String, u64)>,
    /// Started when the tab is first opened.
    worker: Option<(PreviewWorker, Receiver<Message>)>,
    of: Option<BoxOf>,
    /// The job of the box asked for; cancelled to stop its loading.
    job: Arc<JobState>,
    shown: Option<Shown>,
    /// The last request sent and its number.
    sent: Option<Want>,
    serial: u64,
    /// The pictures the worker finished since they were last asked for.
    pictures: u32,
    /// The samples of the last picture.
    samples: u32,
    /// The request the last picture finished.
    finished: Option<u64>,
    error: Option<String>,
    freed: Vec<TextureId>,
    /// The samples a script asked for in place of the scene's.
    goal: Option<u32>,
    /// The movement keys held down, by their place on the keyboard.
    held: HashSet<Key>,
    /// The panel under "?" is open: no key flies.
    keys_off: bool,
    /// Blocks per second.
    speed: f64,
    speed_until: f64,
    dragged_at: f64,
    /// When the sun was last changed.
    sun_at: f64,
    wheel: f64,
    /// The picture's left, top, width and height in physical pixels.
    rect: [u32; 4],
    camera: Option<SceneCamera>,
    /// The time of day drawn, in game ticks.
    time: Option<f64>,
    /// The resolution and samples fields.
    fields: OutputFields,
    /// The large view of a render was drawn in the last frame.
    large_shown: bool,
    /// The large view covers the picture.
    large_over: bool,
    /// A screenshot of the large view, to be handed to it.
    large_take: Option<Take>,
    /// A copy that waited in the large view went to the clipboard.
    copied: bool,
    /// The camera of a render added since it was last asked for.
    rendered: Option<SceneCamera>,
    /// Samples of a pixel per second the resting preview reached.
    rate: Option<f64>,
    /// Rays of a pixel per second the view's last quick picture took.
    quick_rate: Option<f64>,
    /// The block the camera turns around.
    around: Option<[i32; 3]>,
    /// The box of the saved views.
    views: ViewsBox,
    /// Small pictures the worker has drawn, for the box.
    arrived: Vec<(SceneFile, Option<Arc<Picture>>)>,
    glide: Option<Glide>,
    /// The picks asked so far.
    picks: u64,
    /// The pick not yet answered, where the right click was and its ray.
    asked: Option<(u64, Pos2, Ray)>,
    /// A right click with its block and the point clicked, for the menu.
    clicked: Option<(Pos2, [i32; 3], [f64; 3])>,
}

impl PreviewScreen {
    /// A preview of `world` that has not been opened yet.
    pub fn new(world: Arc<World>, packs: SharedPacks, gpu: gpu::Gpu) -> PreviewScreen {
        PreviewScreen {
            world,
            packs,
            missing: Vec::new(),
            gpu,
            worker: None,
            of: None,
            job: Arc::default(),
            shown: None,
            sent: None,
            serial: 0,
            pictures: 0,
            samples: 0,
            finished: None,
            error: None,
            freed: Vec::new(),
            goal: None,
            held: HashSet::new(),
            keys_off: false,
            speed: fly::FIRST_SPEED,
            speed_until: 0.0,
            dragged_at: f64::NEG_INFINITY,
            sun_at: f64::NEG_INFINITY,
            wheel: 0.0,
            rect: [0; 4],
            camera: None,
            time: None,
            fields: OutputFields::default(),
            large_shown: false,
            large_over: false,
            large_take: None,
            copied: false,
            rendered: None,
            rate: None,
            quick_rate: None,
            around: None,
            views: ViewsBox::default(),
            arrived: Vec::new(),
            glide: None,
            picks: 0,
            asked: None,
            clicked: None,
        }
    }

    /// Whether the large view of a render was drawn since the last call.
    pub fn take_large_shown(&mut self) -> bool {
        std::mem::take(&mut self.large_shown)
    }

    /// Whether the large view copied its picture since the last call.
    pub fn take_copied(&mut self) -> bool {
        std::mem::take(&mut self.copied)
    }

    /// The camera of a render added since the last call.
    pub fn take_rendered(&mut self) -> Option<SceneCamera> {
        self.rendered.take()
    }

    /// The size of the picture on screen, once there is one.
    pub fn picture_size(&self) -> Option<[u32; 2]> {
        self.shown.as_ref().map(|s| s.size)
    }

    /// Hands the picture on screen, with its samples so far, to `take`; under a large view
    /// that is the render's.
    pub fn save_picture(&mut self, take: Take) {
        if self.large_over {
            self.large_take = Some(take);
        } else if let Some((worker, _)) = &self.worker {
            worker.picture(take);
        }
    }

    /// Sets how many samples the preview goes to.
    pub fn set_samples(&mut self, samples: u32) {
        self.goal = Some(samples);
    }

    /// Turns the camera around a block from now on, or looks around freely again.
    pub fn turn_around(&mut self, block: Option<[i32; 3]>) {
        self.around = block;
    }

    /// The block the camera turns around.
    pub fn turning(&self) -> Option<[i32; 3]> {
        self.around
    }

    /// The place, block and point of a right click answered since the last call.
    pub fn take_click(&mut self) -> Option<(Pos2, [i32; 3], [f64; 3])> {
        self.clicked.take()
    }

    /// Stops the keys from flying, or lets them again.
    pub fn stop_keys(&mut self, off: bool) {
        self.keys_off = off;
    }

    /// Whether a field of the column or a view's name is being edited.
    pub fn editing(&self) -> bool {
        self.fields.editing() || self.views.editing()
    }

    /// Takes what closes the box of the views out of a frame's input; `covered` says that
    /// something else has opened over the screen, which closes it too.
    pub fn views_filter(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, covered: bool) {
        self.views.filter(raw, focus::by_keys(ctx));
        if covered && !self.views.editing() {
            self.views.close();
        }
    }

    /// Ends the editing of a field and keeps what was typed.
    pub fn finish_fields(&mut self, settings: &mut BoxSettings) {
        self.fields.finish(settings);
        if let Some((n, name)) = self.views.close() {
            rename(settings, n, name);
        }
    }

    /// Leaves the screen: a box still loading is given up, a loaded one stays.
    pub fn rest(&mut self) {
        // Without a picture the box has not finished loading.
        if self.shown.is_none() {
            self.job.cancel();
            self.of = None;
        }
        self.error = None;
        self.sent = None;
        self.held.clear();
        self.asked = None;
        self.clicked = None;
        self.glide = None;
        // A name typed is kept by `finish_fields`, which comes before.
        self.views.close();
        self.views.give_up();
        self.speed_until = 0.0;
        self.dragged_at = f64::NEG_INFINITY;
        self.sun_at = f64::NEG_INFINITY;
        if let Some((worker, _)) = &self.worker {
            worker.rest();
        }
    }

    /// Ends the preview; returns the worker, which goes on for a moment, and the textures.
    pub fn close(mut self) -> (Option<PreviewWorker>, Vec<TextureId>) {
        self.job.cancel();
        self.drop_picture();
        let worker = self.worker.map(|(worker, _)| {
            worker.stop();
            worker
        });
        (worker, self.freed)
    }

    /// The blocks without files of the boxes loaded since the last call.
    pub fn take_missing(&mut self) -> Vec<(String, u64)> {
        std::mem::take(&mut self.missing)
    }

    /// The pictures the worker finished since the last call.
    pub fn take_pictures(&mut self) -> u32 {
        std::mem::take(&mut self.pictures)
    }

    fn drop_picture(&mut self) {
        if let Some(shown) = self.shown.take() {
            self.freed.push(shown.texture);
        }
    }

    /// Takes over what the worker has made. Called before anything is drawn.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        while let Some((_, messages)) = &self.worker {
            let message = messages.try_recv();
            if matches!(message, Ok(Message::Picture { .. })) {
                self.pictures += 1;
            }
            match message {
                Ok(Message::Picture {
                    job,
                    serial,
                    new,
                    samples,
                    done,
                    rate,
                    quick_rate,
                }) if Arc::ptr_eq(&job, &self.job) && self.of.is_some() => {
                    self.rate = rate.or(self.rate);
                    self.quick_rate = quick_rate.or(self.quick_rate);
                    if let Some((view, size)) = new {
                        self.drop_picture();
                        let texture = render.renderer.write().register_native_texture(
                            &render.device,
                            &view,
                            wgpu::FilterMode::Nearest,
                        );
                        self.shown = Some(Shown { texture, size });
                    }
                    self.samples = samples;
                    self.finished = done.then_some(serial);
                }
                Ok(Message::Rate { job, serial, rate })
                    if Arc::ptr_eq(&job, &self.job) && self.of.is_some() =>
                {
                    self.rate = rate.or(self.rate);
                    self.finished = Some(serial);
                }
                Ok(Message::Small {
                    job,
                    scene,
                    picture,
                }) if Arc::ptr_eq(&job, &self.job) => {
                    self.arrived.push((*scene, picture));
                }
                Ok(Message::Picked { job, id, picked }) if Arc::ptr_eq(&job, &self.job) => {
                    if let Some((_, at, (eye, dir))) = self.asked.take_if(|asked| asked.0 == id) {
                        self.clicked = picked.map(|p| {
                            let far = f64::from(p.distance);
                            (at, p.block, [0, 1, 2].map(|k| eye[k] + dir[k] * far))
                        });
                    }
                }
                Ok(Message::Failed { job, error }) if Arc::ptr_eq(&job, &self.job) => {
                    self.drop_picture();
                    self.error = Some(error);
                }
                // Also of a box that is no longer wanted: its blocks are in the world.
                Ok(Message::Missing(found)) => self.missing.extend(found),
                // Of a box that is no longer wanted.
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.drop_picture();
                    self.error = Some(STOPPED.to_string());
                    // The next box gets a new worker.
                    self.worker = None;
                    self.asked = None;
                    self.views.give_up();
                }
            }
        }
        freed.append(&mut self.freed);
    }

    /// Moves the camera and draws the preview of the box `of` in `areas`, under the top bar
    /// `bar`; true while something is still changing.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        bar: Rect,
        of: BoxOf,
        settings: &mut BoxSettings,
        mut aside: Aside<'_>,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        let area = areas.main;
        for (of, picture) in self.arrived.drain(..) {
            self.views.take(&ctx, of, picture);
        }
        let mut scene = settings.scene(&self.world.named, of.0, of.1);

        if self.of != Some(of) {
            self.job.cancel();
            self.job = Arc::default();
            self.drop_picture();
            self.of = Some(of);
            self.sent = None;
            self.samples = 0;
            self.finished = None;
            self.error = None;
            self.speed = fly::FIRST_SPEED;
            self.rate = None;
            self.quick_rate = None;
            self.around = None;
            self.asked = None;
            self.clicked = None;
            self.glide = None;
            self.views.close();
            self.views.forget();
        }

        // A low window has the rows closer.
        let space = preview_column::spacing(areas.side.height());
        let view = View {
            side: areas.side,
            space,
            dim: of.0,
            scene: &scene,
            folder: aside.saving.folder(),
        };
        let rows = preview_tabs::ui(ui, &view, settings, &mut self.fields, drawn);
        if rows.moved {
            self.dragged_at = now;
        }
        if rows.folder_wanted {
            aside.saving.want_folder();
        }
        // Before the picture is asked for, so that it has what was just set.
        scene = settings.scene(&self.world.named, of.0, of.1);
        let column = preview_column::below(
            ui,
            areas.side,
            rows.bottom,
            space,
            {
                let (rate, samples) = match settings.look {
                    Look::Preview | Look::Fancy => (self.quick_rate, quick_rays(&scene)),
                    Look::PathTracing | Look::Vibrant => (self.rate, scene.render.samples),
                };
                let size = [scene.image.width, scene.image.height];
                rate.map(|rate| estimate(rate, size, samples))
            },
            rows.hint,
            drawn,
        );
        let path = settings.look.traced() && switch::path_tracing(&ctx);
        let time_held = rows.time_held;

        let (picture, size) = placed(area, ppp, [scene.image.width, scene.image.height]);
        if size.contains(&0) {
            preview_column::lower(ui, areas.side, column.list_top, space, &mut aside, drawn);
            return false;
        }
        self.rect = [
            (picture.left() * ppp).round() as u32,
            (picture.top() * ppp).round() as u32,
            size[0],
            size[1],
        ];

        // Under a render shown large the camera stays where it is.
        let large = aside.renders.large_open();
        let moving = if large {
            self.held.clear();
            false
        } else {
            if self.glide_on(settings, now) {
                scene = settings.scene(&self.world.named, of.0, of.1);
                ctx.request_repaint();
            }
            self.input(ui, area, &mut scene.camera, settings, now)
        };
        // The user takes the camera over.
        if moving {
            self.glide = None;
        }
        // The status bar first: its button moves the camera.
        let samples = self
            .goal
            .unwrap_or_else(|| scene.render.samples.min(MOST_SAMPLES));
        let paused = aside.renders.unfinished();
        if large {
            self.views.close();
        } else {
            let words = match settings.views.len() {
                0 => "Views".to_string(),
                count => format!("Views {count}"),
            };
            let told = Bar {
                camera: scene.camera.eye,
                path: path.then_some([self.samples, samples]),
                paused,
                moved: settings.camera.is_some(),
                views: Some(&words),
            };
            let bar_drawn = status(ui, areas.status, told, drawn);
            if bar_drawn.whole {
                settings.camera = None;
                self.around = None;
                self.glide = None;
                scene = settings.scene(&self.world.named, of.0, of.1);
                ctx.request_repaint();
            }
            match bar_drawn.views {
                Some(rect) => self.views.button(ui, rect, &words, drawn),
                None => {
                    self.views.close();
                }
            }
            let marked = self.marked(settings, &scene, of);
            let rects = (area, areas.status);
            if let Some(asked) = self.views.ui(&ctx, rects, &scene, marked, drawn) {
                self.act(&ctx, asked, settings, &scene, of, &aside);
                scene = settings.scene(&self.world.named, of.0, of.1);
                ctx.request_repaint();
            }
            // Drawn beside the picture's worker, once the box is loaded.
            if self.shown.is_some()
                && self.error.is_none()
                && let Some((small, size)) = self.views.wanted(&scene, ppp)
                && let Some((worker, _)) = &self.worker
            {
                worker.small(small, size);
            }
        }
        let gliding = self.glide.is_some();
        self.camera = Some(scene.camera);
        self.time = match scene.render.sun {
            Sun::Time(ticks) => Some(ticks),
            Sun::Angles { .. } => None,
        };

        let sun_changed = self
            .sent
            .as_ref()
            .is_some_and(|sent| sent.scene.render.sun != scene.render.sun);
        if sun_changed {
            self.sun_at = now;
        }
        // A strip held still counts as resting, like a drag of the picture.
        let since = now - self.sun_at;
        let dragging = time_held && since < DRAG_REST;
        if dragging {
            ctx.request_repaint_after_secs((DRAG_REST - since) as f32 + 0.01);
        }
        let remove_noise = switch::remove_noise(&ctx);
        if column.add
            && let Some((id, queue)) =
                preview_column::add(&scene, (remove_noise, switch::render_file(&ctx)), &aside)
        {
            self.rendered = Some(scene.camera);
            // The row's picture follows once the worker has read the present one.
            if let (Some(_), Some((worker, _))) = (&self.shown, &self.worker) {
                worker.snapshot(Box::new(move |picture| queue.set_picture(id, picture)));
            }
            ctx.request_repaint();
        }
        let mut wanted = scene;
        let moving = moving || gliding;
        // A moving picture has one ray and no blur: the sharp plane need not be looked for.
        if moving || dragging {
            wanted.camera.blur = 0.0;
        }
        let want = Want {
            scene: wanted,
            size,
            path,
            // Without path tracing every picture is the quick light: nothing to draw anew when
            // the camera comes to rest.
            quick: path && (moving || dragging),
            samples,
            paused,
            remove_noise,
        };
        if self.error.is_none() && self.sent.as_ref() != Some(&want) {
            self.serial += 1;
            let (worker, _) = self.worker.get_or_insert_with(|| {
                let world = Arc::clone(&self.world);
                let packs = Arc::clone(&self.packs);
                PreviewWorker::start(world, packs, self.gpu.clone(), ctx.clone())
            });
            worker.want(want.clone(), self.serial, Arc::clone(&self.job));
            self.sent = Some(want);
        }

        let over = (aside.scene, of.0, of.1);
        preview_column::lower(ui, areas.side, column.list_top, space, &mut aside, drawn);

        self.large_over = false;
        // The render's own shape, which the fields may no longer have.
        if aside.renders.large_open()
            && let Some(shape) = aside.renders.large_size()
            && let Some(copied) =
                aside
                    .renders
                    .large_ui(ui, placed(area, ppp, shape), area, over, drawn)
        {
            self.large_shown = true;
            self.large_over = aside.renders.large_open();
            self.copied |= copied;
            if let Some(take) = self.large_take.take() {
                aside.renders.large_pixels(take);
            }
            return moving || self.shown.is_none() || aside.renders.large_busy();
        }

        if let Some(error) = &self.error {
            message(ui, area, error, theme::TEXT);
            drawn.push(error.clone());
            return false;
        }
        if let Some(shown) = &self.shown {
            let (corner, room) = pixel_room(area, ppp);
            let place = |size: [u32; 2]| centred(corner, room, size, ppp);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let rect = place(shown.size);
            ui.painter()
                .with_clip_rect(area)
                .image(shown.texture, rect, uv, Color32::WHITE);
            let plate = Plate {
                speed: self.speed,
                until: self.speed_until,
                now,
                around: self.around,
            };
            plate.paint(ui, picture, drawn);
        } else {
            message(ui, area, LOADING, theme::QUIET);
            drawn.push(LOADING.to_string());
            let share = self.job.share();
            if share > 0.0 {
                let high = pixels::width(ppp, theme::PROGRESS_HEIGHT);
                let line = Rect::from_min_size(
                    bar.left_bottom() - vec2(0.0, high),
                    vec2(bar.width() * share, high),
                );
                ui.painter().rect_filled(line, 0.0, theme::ACCENT);
            }
            ctx.request_repaint_after_secs(0.05);
        }
        let waiting = self.asked.is_some() || self.views.waiting();
        moving || self.shown.is_none() || self.finished != Some(self.serial) || waiting
    }

    /// Asks which block the picture shows at the window's point `at`.
    fn pick(&mut self, at: Pos2, ppp: f32) {
        let [left, top, width, height] = self.rect;
        let x = (at.x * ppp).floor() - left as f32;
        let y = (at.y * ppp).floor() - top as f32;
        let inside = x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32;
        let shown = self.shown.as_ref();
        // A picture of another size is about to be replaced.
        let current = shown.is_some_and(|s| s.size == [width, height]);
        if let Some((worker, _)) = &self.worker
            && inside
            && current
            && let Some(sent) = &self.sent
        {
            self.picks += 1;
            worker.pick(self.picks, [x as u32, y as u32]);
            let mut camera = sent.scene.camera();
            (camera.width, camera.height) = (width, height);
            let ray = camera.ray(f64::from(x.floor()) + 0.5, f64::from(y.floor()) + 0.5);
            self.asked = Some((self.picks, at, (camera.eye, ray)));
        }
    }

    /// Takes the keys, drags and the wheel; returns whether the camera counts as moving.
    fn input(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        camera: &mut SceneCamera,
        settings: &mut BoxSettings,
        now: f64,
    ) -> bool {
        let ctx = ui.ctx().clone();
        // Not in the order of Tab.
        let response = ui.interact(area, egui::Id::unique("preview"), Sense::DRAG);
        let before = *camera;
        // A press on the picture takes the focus off a control; fields end as they always did.
        if response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.any_pressed())
            && !self.editing()
            && let Some(held) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(held));
        }

        // Nothing turns while the press may still be a click. The press frame's movement is from
        // wherever the pointer was before.
        let decided = ctx.input(|i| {
            let p = &i.pointer;
            p.is_decidedly_dragging() || (p.any_released() && !p.any_click())
        });
        if (response.dragged() || response.drag_stopped()) && !response.drag_started() && decided {
            let by = look_hold::movement(&ctx);
            // The 360 picture is level: a drag up or down would turn nothing that is seen.
            let round = camera.lens == Lens::Panorama;
            if by != egui::Vec2::ZERO {
                match self.around {
                    Some(block) => fly::turn_around(camera, fly::middle(block), [by.x, by.y]),
                    None => fly::look(camera, [by.x, if round { 0.0 } else { by.y }]),
                }
                self.dragged_at = now;
            }
        }
        let (clicked, at) = ctx.input(|i| (i.pointer.secondary_clicked(), i.pointer.latest_pos()));
        if let Some(at) = at.filter(|_| clicked && response.contains_pointer()) {
            self.pick(at, ctx.pixels_per_point());
        }
        // Held for as long as this is called each frame; a mere click is not a drag.
        let holding = response.dragged() && look_hold::keep(&ctx);

        // While a field is edited the keys belong to it, and none flies under the panel of "?".
        let stopped = self.editing() || self.keys_off;
        // Space and Shift belong to a focused control; W A S D, E and Q still move.
        let focused = ctx.memory(|m| m.focused()).is_some();
        if focused {
            self.held.remove(&Key::Space);
        }
        let (shift, ctrl, seconds) = ctx.input(|i| {
            for event in &i.events {
                match event {
                    Event::Key {
                        key,
                        physical_key,
                        pressed,
                        ..
                    } => {
                        let key = view_keys::place(*key, *physical_key);
                        if !pressed {
                            self.held.remove(&key);
                        } else if fly::KEYS.contains(&key)
                            && !stopped
                            && !(focused && key == Key::Space)
                        {
                            self.held.insert(key);
                        }
                    }
                    Event::WindowFocused(false) => self.held.clear(),
                    _ => {}
                }
            }
            if stopped {
                self.held.clear();
            }
            (
                i.focused && i.modifiers.shift && !stopped && !focused,
                i.focused && i.modifiers.ctrl && !stopped,
                f64::from(i.stable_dt),
            )
        });
        let keys = shift || !self.held.is_empty();
        if keys {
            self.around = None;
            ctx.data_mut(|d| d.insert_temp(flown(), true));
            let step = fly::travel(
                &self.held,
                [shift, ctrl],
                [
                    camera.yaw,
                    if camera.lens == Lens::Panorama {
                        0.0
                    } else {
                        camera.pitch
                    },
                ],
                self.speed,
                seconds,
            );
            camera.eye = [0, 1, 2].map(|k| camera.eye[k] + step[k]);
            ctx.request_repaint();
        }

        let pointer = ctx.input(|i| i.pointer.latest_pos());
        // A held pointer is not where it seems to be.
        let on_picture =
            |p| area.contains(p) && !self.views.covers().is_some_and(|b| b.contains(p));
        if holding || pointer.is_some_and(on_picture) {
            let notches = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if notches != 0 {
                if let Some(block) = self.around {
                    fly::approach(camera, fly::middle(block), notches);
                    self.dragged_at = now;
                } else {
                    self.speed = fly::turn_speed(self.speed, notches);
                    self.speed_until = now + SPEED_SHOWN;
                }
                ctx.request_repaint();
            }
        }

        if *camera != before {
            settings.camera = Some(*camera);
        }
        let since = now - self.dragged_at;
        if since < DRAG_REST {
            ctx.request_repaint_after_secs((DRAG_REST - since) as f32 + 0.01);
        }
        keys || since < DRAG_REST
    }

    /// The lines a script prints for a screenshot.
    pub fn line(&self, path: bool) -> Option<String> {
        let camera = self.camera?;
        let [left, top, width, height] = self.rect;
        let [x, y, z] = camera.eye;
        let time = self
            .time
            .map_or(String::new(), |ticks| format!("\ntime {ticks}"));
        let path = if path { "on" } else { "off" };
        Some(format!(
            "preview {left} {top} {width} {height} samples {} pathtrace {path}\ncamera {x} {y} {z} yaw {} pitch {}{time}",
            self.samples, camera.yaw, camera.pitch
        ))
    }
}

/// The rays per pixel of the quick light of `scene` at rest.
fn quick_rays(scene: &SceneFile) -> u32 {
    let mut camera = scene.camera();
    // Where the sharp plane lies changes nothing of the number.
    camera.sharp = 1.0;
    gpu::quick_rays(&gpu::CameraParams::new(&camera, [0; 3]))
}

/// The first whole physical pixel of `area`, and how many it has.
fn pixel_room(area: Rect, ppp: f32) -> ([f32; 2], [u32; 2]) {
    let corner = [(area.left() * ppp).ceil(), (area.top() * ppp).ceil()];
    let room = [
        (area.right() * ppp - corner[0]).floor().max(0.0) as u32,
        (area.bottom() * ppp - corner[1]).floor().max(0.0) as u32,
    ];
    (corner, room)
}

/// The rectangle of `size` pixels in the middle of the room.
fn centred(corner: [f32; 2], room: [u32; 2], size: [u32; 2], ppp: f32) -> Rect {
    let at = [0, 1].map(|i| corner[i] + (room[i].saturating_sub(size[i]) / 2) as f32);
    let min = pos2(at[0] / ppp, at[1] / ppp);
    Rect::from_min_size(min, vec2(size[0] as f32, size[1] as f32) / ppp)
}

/// Where a picture with the shape of `shape` goes in `area`, one pixel of the screen for each
/// of the image, and its size in pixels.
fn placed(area: Rect, ppp: f32, shape: [u32; 2]) -> (Rect, [u32; 2]) {
    let (corner, room) = pixel_room(area, ppp);
    let size = fit(room, shape);
    (centred(corner, room, size, ppp), size)
}

/// The largest size with the shape of `shape` that goes into `room`.
fn fit(room: [u32; 2], shape: [u32; 2]) -> [u32; 2] {
    let [width, height] = room.map(u64::from);
    let [across, up] = shape.map(|n| u64::from(n.max(1)));
    let wide = width.min(height * across / up);
    let high = ((wide * up + across / 2) / across).min(height);
    [wide as u32, high as u32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_estimate_counts_more_rays_with_blur() {
        let mut scene = crate::iso_worker::scene_at(9000.0);
        assert_eq!(quick_rays(&scene), 16);
        scene.camera.blur = 0.4;
        assert_eq!(quick_rays(&scene), 256);
        scene.camera.lens = Lens::Panorama;
        assert_eq!(quick_rays(&scene), 16);
    }

    #[test]
    fn the_picture_keeps_its_shape() {
        let shape = [1920, 1080];
        assert_eq!(fit([1279, 914], shape), [1279, 719]);
        assert_eq!(fit([1920, 600], shape), [1066, 600]);
        assert_eq!(fit([479, 414], shape), [479, 269]);
        assert_eq!(fit([0, 100], shape), [0, 0]);
    }
}
