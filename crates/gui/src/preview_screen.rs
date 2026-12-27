//! The preview tab: the render box in 3D, flown through with keys and pointer.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, Event, Key, Pos2, Rect, Sense, TextureId, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use project::{JobState, Lens, SceneBox, SceneCamera, Sun};
use world::Dimension;

use crate::areas::{Areas, message};
use crate::box_settings::{BoxSettings, has_time};
use crate::fly;
use crate::look_hold;
use crate::map_screen::wheel_levels;
use crate::map_worker::SharedPacks;
use crate::opening::World;
use crate::output_fields::OutputFields;
use crate::preview_column::{self, Aside};
use crate::preview_parts::{Plate, flown, status};
use crate::preview_worker::{Message, PreviewWorker, Want};
use crate::save_picture::Take;
use crate::slider::{
    BRIGHTNESS, CLOUDS, FIELD_OF_VIEW, cloud_height, cloud_place, fog_blocks, fog_in, fog_place,
};
use crate::switch;
use crate::time_strip;
use crate::view_keys;
use crate::{pixels, theme};

/// Height of the clock's line.
const CLOCK: f32 = 22.0;
/// Under the heading's row where the clock stands in it, and between the two words.
const BELOW_HEAD: f32 = 6.0;
const BESIDE: f32 = 12.0;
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
    /// The block the camera turns around.
    around: Option<[i32; 3]>,
    /// The picks asked so far.
    picks: u64,
    /// The pick not yet answered and where the right click was.
    asked: Option<(u64, Pos2)>,
    /// A right click with its block, for the menu.
    clicked: Option<(Pos2, [i32; 3])>,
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
            around: None,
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

    /// The place and block of a right click answered since the last call.
    pub fn take_click(&mut self) -> Option<(Pos2, [i32; 3])> {
        self.clicked.take()
    }

    /// Stops the keys from flying, or lets them again.
    pub fn stop_keys(&mut self, off: bool) {
        self.keys_off = off;
    }

    /// Whether a field of the column is being edited.
    pub fn editing(&self) -> bool {
        self.fields.editing()
    }

    /// Ends the editing of a field and keeps what was typed.
    pub fn finish_fields(&mut self, settings: &mut BoxSettings) {
        self.fields.finish(settings);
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
                }) if Arc::ptr_eq(&job, &self.job) && self.of.is_some() => {
                    self.rate = rate.or(self.rate);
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
                Ok(Message::Picked { job, id, picked }) if Arc::ptr_eq(&job, &self.job) => {
                    if let Some((_, at)) = self.asked.take_if(|asked| asked.0 == id) {
                        self.clicked = picked.map(|p| (at, p.block));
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
        aside: Aside<'_>,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        let area = areas.main;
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
            self.around = None;
            self.asked = None;
            self.clicked = None;
        }

        // A low window has the rows closer.
        let space = preview_column::spacing(areas.side.height());
        let left = areas.side.left() + theme::SIDE_PADDING;
        let width = areas.side.width() - 2.0 * theme::SIDE_PADDING;

        // What is under "Scene" goes into the scene file.
        let head = Rect::from_min_size(
            pos2(left, areas.side.top() + space.top),
            vec2(width, space.head),
        );
        let y = head.center().y;
        let named = preview_column::heading(ui, left, y, "Scene", drawn);
        // Without a time of day the rows close up under the heading.
        let mut time_bottom = head.bottom();
        let mut time_held = false;
        if has_time(of.0) {
            let (clock, strip_top) = match space.clock_gap {
                Some(gap) => {
                    let middle = head.bottom() + gap + CLOCK / 2.0;
                    (
                        pos2(left, middle),
                        middle + CLOCK / 2.0 + time_strip::BELOW_CLOCK,
                    )
                }
                None => (pos2(left + named + BESIDE, y), head.bottom() + BELOW_HEAD),
            };
            // Before the picture is asked for, so that it has the time under the pointer.
            let top = strip_top.round();
            let strip = time_strip::placed(ui, areas.side, clock, top, &scene, drawn);
            if let Some(ticks) = strip.picked {
                settings.time = Some(ticks);
                scene.render.sun = Sun::Time(ticks);
            }
            (time_bottom, time_held) = (strip.bottom, strip.held);
        }

        let high = space.row;
        let mut row = Rect::from_min_size(
            pos2(left, (time_bottom + space.above).round()),
            vec2(width, high),
        );
        if of.0 == Dimension::Overworld {
            let place = if settings.no_clouds {
                0.0
            } else {
                cloud_place(scene.render.cloud_height)
            };
            let new = CLOUDS.ui(ui, row, place, drawn);
            if new != place {
                settings.no_clouds = new < 1.0;
                settings.cloud_height = cloud_height(new);
                self.dragged_at = now;
            }
            row = row.translate(vec2(0.0, high));
        } else if switch::sky_row(ui, row, of.0, &mut settings.no_clouds, drawn) {
            row = row.translate(vec2(0.0, high));
        }
        settings.exposure = BRIGHTNESS.ui(ui, row, settings.exposure, drawn);
        row = row.translate(vec2(0.0, high));
        let fov = match scene.camera.lens {
            Lens::Perspective { fov, .. } => fov as f32,
            // The window makes no such scene.
            Lens::Orthographic { .. } => 50.0,
        };
        let new = FIELD_OF_VIEW.ui(ui, row, fov, drawn);
        if new != fov {
            settings.set_fov(f64::from(new), scene.camera);
            // Like a moving camera: quick light until the slider rests.
            self.dragged_at = now;
        }
        row = row.translate(vec2(0.0, high));
        let place = fog_place(scene.render.fog);
        let new = fog_in(of.0).ui(ui, row, place, drawn);
        if new != place {
            settings.fog = fog_blocks(new);
            self.dragged_at = now;
        }
        let bottom = self.fields.ui(
            ui,
            [left, row.bottom() + space.field_gap],
            [space.field, space.field_gap],
            settings,
            [scene.image.width, scene.image.height],
            scene.render.samples,
            drawn,
        );
        // Just typed numbers count at once.
        scene = settings.scene(&self.world.named, of.0, of.1);

        // The line between the scene and the settings.
        let thick = pixels::width(ppp, 1.0);
        let line = Rect::from_min_size(
            pos2(
                areas.side.left(),
                pixels::edge(ppp, bottom + space.over_line),
            ),
            vec2(areas.side.width(), thick),
        );
        ui.painter().rect_filled(line, 0.0, theme::LINE);
        preview_column::heading(ui, left, line.top() + space.heading, "Settings", drawn);
        let column = preview_column::upper(
            ui,
            areas.side,
            line.top() + space.under_line,
            space,
            aside.saving,
            [scene.image.width, scene.image.height],
            scene.render.samples,
            self.rate,
            drawn,
        );
        let path = column.path;

        let (picture, size) = placed(area, ppp, [scene.image.width, scene.image.height]);
        if size.contains(&0) {
            preview_column::lower(
                ui,
                areas.side,
                column.list_top,
                space,
                &mut { aside },
                drawn,
            );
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
            self.input(ui, area, &mut scene.camera, settings, now)
        };
        // The status bar first: its button moves the camera.
        let samples = self
            .goal
            .unwrap_or_else(|| scene.render.samples.min(MOST_SAMPLES));
        let paused = aside.renders.unfinished();
        let moved = settings.camera.is_some();
        if !large
            && status(
                ui,
                areas.status,
                scene.camera.eye,
                path.then_some([self.samples, samples]),
                paused,
                moved,
                drawn,
            )
        {
            settings.camera = None;
            self.around = None;
            scene = settings.scene(&self.world.named, of.0, of.1);
            ctx.request_repaint();
        }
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
        let want = Want {
            scene,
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
        let mut aside = aside;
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
        moving || self.shown.is_none() || self.finished != Some(self.serial) || self.asked.is_some()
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
        {
            self.picks += 1;
            worker.pick(self.picks, [x as u32, y as u32]);
            self.asked = Some((self.picks, at));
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
            && !self.fields.editing()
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
            if by != egui::Vec2::ZERO {
                match self.around {
                    Some(block) => fly::turn_around(camera, fly::middle(block), [by.x, by.y]),
                    None => fly::look(camera, [by.x, by.y]),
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
        let stopped = self.fields.editing() || self.keys_off;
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
                [camera.yaw, camera.pitch],
                self.speed,
                seconds,
            );
            camera.eye = [0, 1, 2].map(|k| camera.eye[k] + step[k]);
            ctx.request_repaint();
        }

        let pointer = ctx.input(|i| i.pointer.latest_pos());
        // A held pointer is not where it seems to be.
        if holding || pointer.is_some_and(|p| area.contains(p)) {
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
    fn the_picture_keeps_its_shape() {
        let shape = [1920, 1080];
        assert_eq!(fit([1279, 914], shape), [1279, 719]);
        assert_eq!(fit([1920, 600], shape), [1066, 600]);
        assert_eq!(fit([479, 414], shape), [479, 269]);
        assert_eq!(fit([0, 100], shape), [0, 0]);
    }
}
