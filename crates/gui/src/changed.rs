//! A world that has changed on the disk since it was read: the watch on its folder, the plate
//! that offers to read it again and the line while it is read.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, CursorIcon, Event, Rect, Sense, pos2, vec2};
use project::OpenWorld;

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::opening::{Answer, World};
use crate::{text, theme, wall};

/// How often the folder is looked at while the window has the focus.
const EVERY: Duration = Duration::from_secs(5);
/// What the plate says.
const CHANGED: &str = "This world has changed.";
/// What its button says.
const READ_AGAIN: &str = "Read again";
/// Said when the worker ends without an answer.
const NO_ANSWER: &str = "The world could not be opened.";

/// What the window tells the thread that looks.
#[derive(Default)]
struct Told {
    world: Weak<OpenWorld>,
    focused: bool,
    /// Look now: the focus has just come back.
    now: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    told: Mutex<Told>,
    woken: Condvar,
    /// The last look found the world changed.
    found: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The thread that looks. It wakes the window only when what it finds changes.
fn look(shared: &Shared, ctx: &egui::Context) {
    let mut due = Instant::now() + EVERY;
    let mut told = shared.lock();
    while !told.stop {
        let there = told.world.strong_count() > 0;
        if there && (told.now || (told.focused && Instant::now() >= due)) {
            told.now = false;
            let world = told.world.clone();
            drop(told);
            let changed = world.upgrade().is_some_and(|w| w.changed_on_disk());
            due = Instant::now() + EVERY;
            told = shared.lock();
            // The answer for a world that is no longer on screen is thrown away.
            if told.world.ptr_eq(&world) && shared.found.swap(changed, Ordering::Relaxed) != changed
            {
                ctx.request_repaint();
            }
            continue;
        }
        told = if there && told.focused {
            let left = due.saturating_duration_since(Instant::now());
            let woken = shared.woken.wait_timeout(told, left);
            woken.unwrap_or_else(PoisonError::into_inner).0
        } else {
            let woken = shared.woken.wait(told);
            woken.unwrap_or_else(PoisonError::into_inner)
        };
    }
}

/// The window's side of the watch and of reading again.
pub struct Changed {
    shared: Arc<Shared>,
    /// Where the world read again arrives.
    answer: Option<Receiver<Answer<Arc<World>>>>,
    /// Why reading again failed.
    failed: Option<String>,
}

impl Changed {
    /// Starts the thread; it sleeps while no world is watched.
    pub fn new(ctx: &egui::Context) -> Changed {
        let shared = Arc::new(Shared::default());
        let theirs = Arc::clone(&shared);
        let ctx = ctx.clone();
        std::thread::spawn(move || look(&theirs, &ctx));
        Changed {
            shared,
            answer: None,
            failed: None,
        }
    }

    /// Says which world is on screen and whether the window has the focus. Called each frame.
    pub fn watch(&mut self, ctx: &egui::Context, world: Option<&Arc<OpenWorld>>) {
        let (focused, back) = ctx.input(|i| {
            let back = |e: &Event| matches!(e, Event::WindowFocused(true));
            (i.focused, i.events.iter().any(back))
        });
        let world = world.map_or_else(Weak::new, Arc::downgrade);
        let mut told = self.shared.lock();
        let other = !told.world.ptr_eq(&world);
        if other {
            self.shared.found.store(false, Ordering::Relaxed);
        }
        if other || back || told.focused != focused {
            told.world = world;
            told.focused = focused;
            told.now |= back;
            self.shared.woken.notify_all();
        }
    }

    /// Forgets a reading under way and why one failed: the world was left.
    pub fn forget(&mut self) {
        self.answer = None;
        self.failed = None;
    }

    /// Waits for the world from `answer`.
    pub fn reading(&mut self, answer: Receiver<Answer<Arc<World>>>) {
        self.answer = Some(answer);
        self.failed = None;
    }

    /// Whether the world is being read again.
    pub fn busy(&self) -> bool {
        self.answer.is_some()
    }

    /// The name and world, once they have been read; a failure is kept for the plate.
    pub fn poll(&mut self) -> Option<(String, Arc<World>)> {
        let arrived = match self.answer.as_ref()?.try_recv() {
            Ok(arrived) => arrived,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(NO_ANSWER.to_string()),
        };
        self.answer = None;
        arrived.map_err(|why| self.failed = Some(why)).ok()
    }

    /// Draws the plate at the top of `area`, or the line under `bar` while the world is read;
    /// true when "Read again" was clicked.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        area: Rect,
        drawn: &mut Vec<String>,
    ) -> bool {
        if self.busy() {
            wall::progress(ui.painter(), bar, ui.input(|i| i.time));
            ui.ctx().request_repaint();
            return false;
        }
        if self.failed.is_none() && !self.shared.found.load(Ordering::Relaxed) {
            return false;
        }
        let words = self.failed.as_deref().unwrap_or(CHANGED);
        clicked(ui, area, words, drawn)
    }
}

impl Drop for Changed {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.woken.notify_all();
    }
}

/// The plate with `words` and the button; true when that is clicked.
fn clicked(ui: &mut egui::Ui, area: Rect, words: &str, drawn: &mut Vec<String>) -> bool {
    let painter = ui.painter().with_clip_rect(area);
    let button = painter.layout_no_wrap(READ_AGAIN.to_string(), regular(14.0), theme::TEXT);
    let button_size = vec2(button.size().x.ceil() + 16.0, 28.0);
    // Room for the plate's padding, the space between and the margin to the sides.
    let most = (area.width() - button_size.x - 56.0).max(0.0);
    let galley = painter.layout(words.to_string(), regular(14.0), theme::TEXT, most);
    let size = vec2(
        galley.size().x.ceil() + 12.0 + button_size.x + 20.0,
        galley.size().y.ceil().max(button_size.y) + 12.0,
    );
    let min = pos2(area.center().x - size.x / 2.0, area.top() + 12.0);
    let plate = Rect::from_min_size(min.round(), size);
    // Nothing on the plate reaches the picture under it.
    ui.interact(
        plate,
        egui::Id::unique("changed plate"),
        Sense::click_and_drag(),
    );
    painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
    let middle = plate.center().y;
    let left = pos2(plate.left() + 10.0, middle);
    text::galley(&painter, left, Align::Min, galley, theme::TEXT);
    let corner = pos2(
        plate.right() - 10.0 - button_size.x,
        middle - button_size.y / 2.0,
    );
    let rect = Rect::from_min_size(corner.round(), button_size);
    let response = ui.interact(rect, egui::Id::unique("read again"), Sense::click());
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if response.hovered() {
        theme::CHOSEN
    } else {
        theme::BUTTON
    };
    painter.rect_filled(rect, 3.0, fill);
    text::galley(&painter, rect.center(), Align::Center, button, theme::TEXT);
    drawn.push(words.to_string());
    drawn.push(READ_AGAIN.to_string());
    response.clicked()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_failed_reading_keeps_why_until_the_world_is_left() {
        let mut changed = Changed::new(&egui::Context::default());
        let (send, answer) = channel();
        changed.reading(answer);
        assert!(changed.busy() && changed.poll().is_none() && changed.busy());
        send.send(Err("why".to_string())).unwrap();
        assert!(changed.poll().is_none());
        assert!(!changed.busy());
        assert_eq!(changed.failed.as_deref(), Some("why"));
        changed.forget();
        assert_eq!(changed.failed, None);
    }
}
