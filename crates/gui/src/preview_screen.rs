//! The preview tab: the render box in 3D, flown through with keys and pointer.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, Key, Rect, Sense, TextureId, pos2, vec2,
};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use project::{JobState, SceneBox, SceneCamera};
use world::Dimension;

use crate::areas::{Areas, message};
use crate::box_settings::BoxSettings;
use crate::fly;
use crate::fonts::{regular, semibold};
use crate::map_screen::wheel_levels;
use crate::map_worker::SharedPacks;
use crate::opening::World;
use crate::preview_worker::{Message, PreviewWorker, Want};
use crate::theme;

/// Seconds after a drag movement in which the camera still counts as moving.
const DRAG_REST: f64 = 0.15;
/// Seconds the speed is shown after the wheel was turned.
const SPEED_SHOWN: f64 = 1.5;
/// Said when the worker ends without a word.
const STOPPED: &str = "The preview stopped.";
/// Said while the box loads.
const LOADING: &str = "Loading the box";
/// How to move, until a movement key was pressed once.
const HINT: &str = "Drag to look, W A S D to move, Space and Shift for up and down";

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
    /// Started when the tab is first opened.
    worker: Option<(PreviewWorker, Receiver<Message>)>,
    of: Option<BoxOf>,
    /// The job of the box asked for; cancelled to stop its loading.
    job: Arc<JobState>,
    shown: Option<Shown>,
    /// The last request sent and its number.
    sent: Option<Want>,
    serial: u64,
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
    /// Blocks per second.
    speed: Option<f64>,
    speed_until: f64,
    dragged_at: f64,
    wheel: f64,
    /// The picture's left, top, width and height in physical pixels.
    rect: [u32; 4],
    camera: Option<SceneCamera>,
}

impl PreviewScreen {
    /// A preview of `world` that has not been opened yet.
    pub fn new(world: Arc<World>, packs: SharedPacks, gpu: gpu::Gpu) -> PreviewScreen {
        PreviewScreen {
            world,
            packs,
            gpu,
            worker: None,
            of: None,
            job: Arc::default(),
            shown: None,
            sent: None,
            serial: 0,
            samples: 0,
            finished: None,
            error: None,
            freed: Vec::new(),
            goal: None,
            held: HashSet::new(),
            speed: None,
            speed_until: 0.0,
            dragged_at: f64::NEG_INFINITY,
            wheel: 0.0,
            rect: [0; 4],
            camera: None,
        }
    }

    /// Sets how many samples the preview goes to.
    pub fn set_samples(&mut self, samples: u32) {
        self.goal = Some(samples);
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
        self.speed_until = 0.0;
        self.dragged_at = f64::NEG_INFINITY;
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

    fn drop_picture(&mut self) {
        if let Some(shown) = self.shown.take() {
            self.freed.push(shown.texture);
        }
    }

    /// Takes over what the worker has made. Called before anything is drawn.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        while let Some((_, messages)) = &self.worker {
            match messages.try_recv() {
                Ok(Message::Picture {
                    job,
                    serial,
                    new,
                    samples,
                    done,
                }) if Arc::ptr_eq(&job, &self.job) && self.of.is_some() => {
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
                Ok(Message::Failed { job, error }) if Arc::ptr_eq(&job, &self.job) => {
                    self.drop_picture();
                    self.error = Some(error);
                }
                // Of a box that is no longer wanted.
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.drop_picture();
                    self.error = Some(STOPPED.to_string());
                    // The next box gets a new worker.
                    self.worker = None;
                }
            }
        }
        freed.append(&mut self.freed);
    }

    /// Moves the camera and draws the preview of the box `of` in `areas`, under the top bar
    /// `bar`; true while something is still changing.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        bar: Rect,
        of: BoxOf,
        settings: &mut BoxSettings,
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
            self.speed = None;
        }
        let speed = *self.speed.get_or_insert_with(|| fly::first_speed(of.1));

        // Whole physical pixels, one for each pixel of the image.
        let corner = [(area.left() * ppp).ceil(), (area.top() * ppp).ceil()];
        let room = [
            (area.right() * ppp - corner[0]).floor().max(0.0) as u32,
            (area.bottom() * ppp - corner[1]).floor().max(0.0) as u32,
        ];
        let size = fit(room, [scene.image.width, scene.image.height]);
        if size.contains(&0) {
            return false;
        }
        let place = |size: [u32; 2]| {
            let at = [0, 1].map(|i| corner[i] + (room[i].saturating_sub(size[i]) / 2) as f32);
            let min = pos2(at[0] / ppp, at[1] / ppp);
            Rect::from_min_size(min, vec2(size[0] as f32, size[1] as f32) / ppp)
        };
        let picture = place(size);
        self.rect = [
            (picture.left() * ppp).round() as u32,
            (picture.top() * ppp).round() as u32,
            size[0],
            size[1],
        ];

        let moving = self.input(ui, area, size, speed, &mut scene.camera, settings, now);
        // The status bar first: its button moves the camera.
        if self.status_ui(ui, areas.status, settings.camera.is_some(), &scene, drawn) {
            settings.camera = None;
            scene = settings.scene(&self.world.named, of.0, of.1);
            ctx.request_repaint();
        }
        self.camera = Some(scene.camera);

        let samples = self.goal.unwrap_or(scene.render.samples);
        let want = Want {
            scene,
            size,
            moving,
            samples,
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

        if let Some(error) = &self.error {
            message(ui, area, error, theme::TEXT);
            drawn.push(error.clone());
            return false;
        }
        if let Some(shown) = &self.shown {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let rect = place(shown.size);
            ui.painter()
                .with_clip_rect(area)
                .image(shown.texture, rect, uv, Color32::WHITE);
            self.plate(ui, picture, speed, now, drawn);
        } else {
            message(ui, area, LOADING, theme::QUIET);
            drawn.push(LOADING.to_string());
            let (done, total) = self.job.progress();
            if total > 0 {
                let share = (done as f32 / total as f32).min(1.0);
                let line = Rect::from_min_size(
                    bar.left_bottom() - vec2(0.0, theme::PROGRESS_HEIGHT),
                    vec2(bar.width() * share, theme::PROGRESS_HEIGHT),
                );
                ui.painter().rect_filled(line, 0.0, theme::ACCENT);
            }
            ctx.request_repaint_after_secs(0.05);
        }
        moving || self.shown.is_none() || self.finished != Some(self.serial)
    }

    /// Takes the keys, drags and the wheel; returns whether the camera counts as moving.
    #[allow(clippy::too_many_arguments)]
    fn input(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        size: [u32; 2],
        speed: f64,
        camera: &mut SceneCamera,
        settings: &mut BoxSettings,
        now: f64,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let response = ui.interact(area, egui::Id::unique("preview"), Sense::drag());
        let before = *camera;

        // The press frame's movement is from wherever the pointer was before.
        if (response.dragged() || response.drag_stopped()) && !response.drag_started() {
            let delta = ctx.input(|i| i.pointer.delta()) * ppp;
            if delta != egui::Vec2::ZERO {
                let degrees = fly::pixel_degrees(camera.lens, size);
                fly::look(camera, [delta.x, delta.y], degrees);
                self.dragged_at = now;
            }
        }
        if response.dragged() {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }

        let (shift, seconds) = ctx.input(|i| {
            for event in &i.events {
                match event {
                    Event::Key {
                        key,
                        physical_key,
                        pressed,
                        ..
                    } => {
                        let key = physical_key.unwrap_or(*key);
                        if !pressed {
                            self.held.remove(&key);
                        } else if fly::KEYS.contains(&key) {
                            self.held.insert(key);
                        }
                    }
                    Event::WindowFocused(false) => self.held.clear(),
                    _ => {}
                }
            }
            (i.focused && i.modifiers.shift, f64::from(i.stable_dt))
        });
        let keys = shift || !self.held.is_empty();
        if keys {
            ctx.data_mut(|d| d.insert_temp(flown(), true));
            let step = fly::travel(&self.held, shift, camera.yaw, speed, seconds);
            camera.eye = [0, 1, 2].map(|k| camera.eye[k] + step[k]);
            ctx.request_repaint();
        }

        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if pointer.is_some_and(|p| area.contains(p)) {
            let notches = ctx.input(|i| wheel_levels(&mut self.wheel, &i.events));
            if notches != 0 {
                self.speed = Some(fly::turn_speed(speed, notches));
                self.speed_until = now + SPEED_SHOWN;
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

    /// The speed after the wheel, or else how to move, at the bottom middle of the picture.
    fn plate(&self, ui: &egui::Ui, picture: Rect, speed: f64, now: f64, drawn: &mut Vec<String>) {
        let speed = self.speed.unwrap_or(speed);
        let text = if now < self.speed_until {
            ui.ctx()
                .request_repaint_after_secs((self.speed_until - now) as f32 + 0.01);
            speed_text(speed)
        } else if ui.ctx().data(|d| d.get_temp::<bool>(flown())).is_none() {
            HINT.to_string()
        } else {
            return;
        };
        let painter = ui.painter().with_clip_rect(picture);
        let galley = painter.layout_no_wrap(text.clone(), regular(14.0), theme::TEXT);
        let size = galley.size() + vec2(20.0, 12.0);
        let min = pos2(
            picture.center().x - size.x / 2.0,
            picture.bottom() - 12.0 - size.y,
        );
        let plate = Rect::from_min_size(min.round(), size);
        painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
        painter.galley(plate.min + vec2(10.0, 6.0), galley, theme::TEXT);
        drawn.push(text);
    }

    /// The samples, and the button that puts the first camera back; true when clicked.
    fn status_ui(
        &self,
        ui: &mut egui::Ui,
        bar: Rect,
        moved: bool,
        scene: &project::SceneFile,
        drawn: &mut Vec<String>,
    ) -> bool {
        let middle = bar.center().y;
        let painter = ui.painter();
        let goal = self.goal.unwrap_or(scene.render.samples);
        let value = format!("{} of {goal}", self.samples);
        let name = painter.text(
            pos2(bar.left() + 16.0, middle),
            Align2::LEFT_CENTER,
            "Samples",
            regular(14.0),
            theme::QUIET,
        );
        painter.text(
            pos2(name.right() + 8.0, middle),
            Align2::LEFT_CENTER,
            &value,
            semibold(14.0),
            theme::TEXT,
        );
        drawn.push(format!("Samples {value}"));
        if !moved {
            return false;
        }
        let text = "Show whole box";
        let galley = painter.layout_no_wrap(text.to_string(), regular(14.0), theme::TEXT);
        let size = vec2(galley.size().x.ceil() + 16.0, 28.0);
        let min = pos2(bar.right() - 8.0 - size.x, middle - size.y / 2.0);
        let rect = Rect::from_min_size(min.round(), size);
        let response = ui.interact(rect, egui::Id::unique("whole box"), Sense::click());
        let painter = ui.painter();
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            painter.rect_filled(rect, 3.0, theme::BUTTON);
        }
        let at = (rect.center() - galley.size() / 2.0).round();
        painter.galley(at, galley, theme::TEXT);
        drawn.push(text.to_string());
        response.clicked()
    }

    /// The lines a script prints for a screenshot.
    pub fn line(&self) -> Option<String> {
        let camera = self.camera?;
        let [left, top, width, height] = self.rect;
        let [x, y, z] = camera.eye;
        Some(format!(
            "preview {left} {top} {width} {height} samples {}\ncamera {x} {y} {z} yaw {} pitch {}",
            self.samples, camera.yaw, camera.pitch
        ))
    }
}

/// Where it is kept, for this run of the program, that a movement key was pressed.
fn flown() -> egui::Id {
    egui::Id::unique("flown")
}

/// The largest size with the shape of `shape` that goes into `room`.
fn fit(room: [u32; 2], shape: [u32; 2]) -> [u32; 2] {
    let [width, height] = room.map(u64::from);
    let [across, up] = shape.map(|n| u64::from(n.max(1)));
    let wide = width.min(height * across / up);
    let high = ((wide * up + across / 2) / across).min(height);
    [wide as u32, high as u32]
}

/// What the picture says after the wheel changed the speed.
fn speed_text(speed: f64) -> String {
    let speed = speed.round();
    let blocks = if speed == 1.0 { "block" } else { "blocks" };
    format!("Speed: {speed} {blocks} per second")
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

    #[test]
    fn says_the_speed() {
        assert_eq!(speed_text(40.0), "Speed: 40 blocks per second");
        assert_eq!(speed_text(1.2), "Speed: 1 block per second");
    }
}
