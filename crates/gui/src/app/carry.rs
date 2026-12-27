//! What outlives a window whose graphics device is lost, and how the next window takes it on.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, FontDefinitions, Id, LayerId, Order, Pos2, Rect, Vec2,
};
use project::{Handover, Places};

use super::{App, Begin, Outcome};
use crate::file_list::{FileList, Listed};
use crate::fonts::regular;
use crate::light::{self, Light};
use crate::map_screen::Kept;
use crate::map_worker::SharedPacks;
use crate::opened::Tab;
use crate::opening::{Opener, Screen, World};
use crate::preview_parts::flown;
use crate::queue_view::QueueView;
use crate::switch;
use crate::theme;
use crate::wall::WallView;

/// How long the workers of a lost device are waited for.
const WAIT: Duration = Duration::from_secs(2);
/// How long the new window says what happened.
const NOTICE: Duration = Duration::from_secs(8);
/// What it says, and what it adds when a render was running.
const RESET: &str = "The graphics card was reset.";
const AGAIN: &str = " A running render starts again.";

/// What a window is started with.
pub struct Carried {
    /// What every window starts with.
    pub begin: Begin,
    /// What the window before left; `None` for the first.
    pub old: Option<Old>,
}

/// Where the next window finds what it is started with.
pub type Slot = Arc<Mutex<Option<Carried>>>;

/// What the slot holds, taken out.
pub fn take(slot: &Slot) -> Option<Carried> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// The place and size of the window, in the units a new window is made with.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// The size of what is inside the frame.
    pub size: Vec2,
    /// The top left corner of the frame.
    pub place: Option<Pos2>,
    /// The window fills the screen.
    pub maximized: bool,
}

/// What a lost window leaves.
pub struct Old {
    opener: Arc<Opener>,
    packs: SharedPacks,
    kept: HashMap<PathBuf, Kept>,
    /// The world left last.
    left: Option<PathBuf>,
    screen: Screen<Arc<World>>,
    file: Option<FileList>,
    listing: Option<Receiver<Listed>>,
    wall: WallView,
    tab: Option<Tab>,
    queue: Handover,
    view: QueueView,
    interrupted: bool,
    /// A movement key was pressed once.
    flown: bool,
    /// The switch of 3D that shows path tracing is on.
    path_tracing: bool,
    /// The isometric view's path tracing switch is on.
    iso_path_tracing: bool,
    /// The light of the map.
    light: Light,
    /// The shading switch is on.
    shading: bool,
    /// The chunk grid switch is on.
    chunk_grid: bool,
    /// The places switch is on.
    places: bool,
    /// How long the program took to show the names, and whether a script was told.
    times: (Option<Duration>, bool),
    /// Where the window was.
    pub window: Option<Geometry>,
    /// When the device was lost.
    since: Instant,
}

/// The parts of the first window's start that the next one needs again.
pub(super) struct Lasting {
    pub(super) places: Places,
    pub(super) fonts: FontDefinitions,
    pub(super) scripted: bool,
    pub(super) outcome: Outcome,
}

/// What a window has to do about the loss before it.
#[derive(Default)]
pub(super) struct Back {
    /// The tab to show once the map is there.
    pub(super) tab: Option<Tab>,
    /// When the device was lost, until the new window has drawn.
    since: Option<Instant>,
    drawn: bool,
    /// The sentences on screen and until when.
    notice: Option<(Instant, String)>,
}

impl Old {
    /// The opener and the packs, which live as long as the program.
    pub(super) fn shared(&self) -> (Arc<Opener>, SharedPacks) {
        (Arc::clone(&self.opener), Arc::clone(&self.packs))
    }

    /// The queue's rows and how they were shown, taken out; whether one was running stays.
    pub(super) fn take_renders(&mut self) -> (Handover, QueueView) {
        self.interrupted = self.queue.interrupted();
        (
            std::mem::take(&mut self.queue),
            std::mem::take(&mut self.view),
        )
    }
}

impl App {
    /// Takes on what the window before left.
    pub(super) fn take_on(&mut self, ctx: &egui::Context, old: Old) {
        self.opener = old.opener;
        self.packs = old.packs;
        self.kept = old.kept;
        self.left = old.left;
        self.screen = old.screen;
        self.file = old.file;
        self.listing = old.listing;
        self.wall = old.wall;
        (self.times.names, self.times.printed) = old.times;
        if old.flown {
            ctx.data_mut(|d| d.insert_temp(flown(), true));
        }
        switch::set_path_tracing(ctx, old.path_tracing);
        switch::set_iso_path_tracing(ctx, old.iso_path_tracing);
        light::set(ctx, old.light);
        switch::set_shading(ctx, old.shading);
        switch::set_chunk_grid(ctx, old.chunk_grid);
        switch::set_places(ctx, old.places);
        let mut notice = RESET.to_string();
        if old.interrupted {
            notice.push_str(AGAIN);
        }
        self.back = Back {
            tab: old.tab,
            since: Some(old.since),
            drawn: false,
            notice: Some((Instant::now() + NOTICE, notice)),
        };
    }

    /// Ends what uses the lost device and leaves the rest for the next window.
    pub(super) fn carry_out(&mut self) {
        let since = self.card.since().unwrap_or_else(Instant::now);
        let deadline = Instant::now() + WAIT;
        let mut tab = self.back.tab;
        // It draws on the lost device.
        self.saving.map.end();
        if let Some(map) = self.map.take() {
            tab = Some(map.tab());
            let key = map.key().to_path_buf();
            self.left = Some(key.clone());
            let (worker, preview, iso, _, kept) = map.close();
            if let Some(kept) = kept {
                self.kept.insert(key, kept);
            }
            self.leaving.push(worker);
            self.leaving_previews.extend(preview);
            self.leaving_isos.extend(iso);
        }
        self.leaving_isos.iter().for_each(|w| w.stop());
        self.leaving.iter().for_each(|w| w.stop());
        self.leaving_previews.iter().for_each(|w| w.stop());
        self.pictures.abandon();
        let (queue, view) = self.renders.hand_over(WAIT);
        while Instant::now() < deadline
            && !(self.leaving.iter().all(|w| w.ended())
                && self.leaving_isos.iter().all(|w| w.ended())
                && self.leaving_previews.iter().all(|w| w.ended()))
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Those that hang are left to themselves.
        self.leaving
            .drain(..)
            .filter(|w| w.ended())
            .for_each(|w| w.join());
        let isos = self.leaving_isos.drain(..);
        isos.filter(|w| w.ended()).for_each(|w| w.join());
        let previews = self.leaving_previews.drain(..);
        previews.filter(|w| w.ended()).for_each(|w| w.join());

        let begin = Begin {
            places: self.lasting.places.clone(),
            saving: std::mem::take(&mut self.saving),
            newer: std::mem::take(&mut self.newer),
            update: std::mem::take(&mut self.update),
            notes: std::mem::take(&mut self.about.notes),
            items: std::mem::take(&mut self.items),
            world: None,
            fonts: self.lasting.fonts.clone(),
            script: self.script.take().map(|mut script| {
                script.restart();
                script
            }),
            scripted: self.lasting.scripted,
            outcome: Arc::clone(&self.lasting.outcome),
            start: self.times.start,
        };
        let old = Old {
            opener: Arc::clone(&self.opener),
            packs: Arc::clone(&self.packs),
            kept: std::mem::take(&mut self.kept),
            left: self.left.take(),
            screen: std::mem::replace(&mut self.screen, Screen::Wall),
            file: self.file.take(),
            listing: self.listing.take(),
            wall: std::mem::take(&mut self.wall),
            tab,
            queue,
            view,
            interrupted: false,
            flown: self.flown,
            path_tracing: self.path_tracing,
            iso_path_tracing: self.iso_path_tracing,
            light: self.light,
            shading: self.shading,
            chunk_grid: self.chunk_grid,
            places: self.places,
            times: (self.times.names, self.times.printed),
            window: self.window,
            since,
        };
        let carried = Carried {
            begin,
            old: Some(old),
        };
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(carried);
    }

    /// Remembers where the window is, for the next one.
    pub(super) fn remember_window(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        let (inner, outer, maximized, native, minimized) = ctx.input(|i| {
            let v = i.viewport();
            let maximized = v.maximized == Some(true);
            let minimized = v.minimized == Some(true);
            (
                v.inner_rect,
                v.outer_rect,
                maximized,
                v.native_pixels_per_point,
                minimized,
            )
        });
        self.flown = ctx.data(|d| d.get_temp::<bool>(flown())).is_some();
        self.path_tracing = switch::path_tracing(ctx);
        self.iso_path_tracing = switch::iso_path_tracing(ctx);
        self.light = light::current(ctx);
        self.shading = switch::shading(ctx);
        self.chunk_grid = switch::chunk_grid(ctx);
        self.places = switch::places(ctx);
        let Some(inner) = inner.filter(|_| !minimized) else {
            return;
        };
        // A new window starts without the zoom a script sets.
        let scale = ppp / native.unwrap_or(ppp);
        self.window = Some(Geometry {
            size: inner.size() * scale,
            place: outer.map(|r| (r.min.to_vec2() * scale).to_pos2()),
            maximized,
        });
    }

    /// After a loss: prints how long the window was away and says what happened.
    pub(super) fn say_reset(&mut self, ctx: &egui::Context) {
        if let Some(since) = self.back.since {
            // The first frame is on screen when the second begins.
            if std::mem::replace(&mut self.back.drawn, true) {
                let _ = writeln!(
                    std::io::stderr(),
                    "the graphics card was reset; the window was back after {} ms",
                    since.elapsed().as_millis()
                );
                self.back.since = None;
            }
            ctx.request_repaint();
        }
        let Some((until, text)) = &self.back.notice else {
            return;
        };
        let now = Instant::now();
        if now >= *until {
            self.back.notice = None;
            ctx.request_repaint();
            return;
        }
        ctx.request_repaint_after(*until - now);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("reset")));
        let galley = painter.layout_no_wrap(text.clone(), regular(14.0), theme::TEXT);
        let size = galley.size() + Vec2::new(20.0, 12.0);
        let bottom = ctx.content_rect().center_bottom() - Vec2::new(0.0, 12.0);
        let plate: Rect = Align2::CENTER_BOTTOM.anchor_size(bottom.round(), size);
        painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
        let middle = Pos2::new(plate.min.x + 10.0, plate.center().y);
        crate::text::galley(&painter, middle, Align::Min, galley, theme::TEXT);
        self.drawn.push(text.clone());
    }
}
