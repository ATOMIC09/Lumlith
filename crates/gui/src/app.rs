//! The program behind the window.

use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, FontDefinitions, ViewportCommand};
use eframe::egui_wgpu::RenderState;
use project::WorldEntry;

use crate::pictures::Pictures;
use crate::script::{Script, Step};
use crate::theme;
use crate::wall::WallView;

/// How a script run ended.
pub type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

/// The times a script run prints.
struct Times {
    start: Instant,
    names: Option<Duration>,
    printed: bool,
}

/// The window's state.
pub struct App {
    render: RenderState,
    worlds: Vec<WorldEntry>,
    pictures: Pictures,
    wall: WallView,
    script: Option<Script>,
    outcome: Outcome,
    times: Times,
    first_frame: bool,
}

impl App {
    /// Sets up fonts and the device, and starts reading the pictures.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        worlds: Vec<WorldEntry>,
        fonts: FontDefinitions,
        script: Option<Vec<(usize, Step)>>,
        outcome: Outcome,
        start: Instant,
    ) -> Result<App, String> {
        let render = cc
            .wgpu_render_state
            .clone()
            .ok_or("the window has no GPU device")?;
        // Kept for the jobs that open worlds.
        let gpu = gpu::Gpu {
            adapter: render.adapter.clone(),
            device: render.device.clone(),
            queue: render.queue.clone(),
        };
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        if script.is_some() {
            // Points equal pixels.
            cc.egui_ctx.set_pixels_per_point(1.0);
        }
        let paths = worlds.iter().map(|w| w.picture.clone()).collect();
        Ok(App {
            pictures: Pictures::start(paths, &gpu, &cc.egui_ctx),
            render,
            worlds,
            wall: WallView::default(),
            script: script.map(Script::new),
            outcome,
            times: Times {
                start,
                names: None,
                printed: false,
            },
            first_frame: true,
        })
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
        if let Some(ended) = script.advance(ctx, changing) {
            if let Ok(mut outcome) = self.outcome.lock() {
                *outcome = Some(ended);
            }
            self.script = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.script.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(script) = &mut self.script {
            script.feed(raw);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // A screen too small for the first size gets the window over all of it.
        if self.script.is_none() && std::mem::take(&mut self.first_frame) {
            let monitor = ctx.input(|i| i.viewport().monitor_size);
            if monitor.is_some_and(|m| m.x <= crate::FIRST_SIZE[0] || m.y <= crate::FIRST_SIZE[1]) {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        self.pictures.take_over(&self.render, ctx.input(|i| i.time));
        let changing = self.wall.show(ui, &self.worlds, &self.pictures);
        let changing = changing || self.pictures.pending() > 0;
        self.drive(&ctx, changing);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }
}
