//! Trouble with the graphics card: errors that pass, a lost device, and when to give up.

use std::any::Any;
use std::collections::HashSet;
use std::io::Write as _;
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind, set_hook, take_hook};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu::SurfaceErrorAction;
use eframe::wgpu;

/// How long a lost device is waited for.
const POLL_LIMIT: Duration = Duration::from_secs(2);
/// The least time between two tries to set the window's surface up again.
const RETRY: Duration = Duration::from_millis(500);
/// The window opens again this often within [`WITHIN`]; a loss more, and the program ends.
const AGAIN: usize = 3;
const WITHIN: Duration = Duration::from_secs(60);

/// What is known of the graphics device of one window.
#[derive(Default)]
pub struct Card {
    lost: AtomicBool,
    /// When the loss was noticed.
    since: Mutex<Option<Instant>>,
    /// The window's device, to ask it for news.
    device: Mutex<Option<wgpu::Device>>,
    ctx: OnceLock<egui::Context>,
    /// A few bytes to try an upload with.
    probe: Mutex<Option<wgpu::Buffer>>,
    /// When the surface was last set up again.
    retried: Mutex<Option<Instant>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Card {
    /// Watches the device of a new window: no error of it ends the program.
    pub fn watch(self: &Arc<Card>, device: &wgpu::Device, ctx: &egui::Context) {
        // Weak: the card holds the device.
        let card: Weak<Card> = Arc::downgrade(self);
        let theirs = card.clone();
        device.on_uncaptured_error(Arc::new(move |error| {
            // What a lost device refuses says nothing more.
            if !theirs.upgrade().is_some_and(|card| card.lost()) {
                report(&error.to_string());
            }
        }));
        device.set_device_lost_callback(move |_, _| {
            if let Some(card) = card.upgrade() {
                card.set_lost();
            }
        });
        *lock(&self.probe) = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probe"),
            size: wgpu::COPY_BUFFER_ALIGNMENT,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        *lock(&self.device) = Some(device.clone());
        let _ = self.ctx.set(ctx.clone());
    }

    fn set_lost(&self) {
        lock(&self.since).get_or_insert_with(Instant::now);
        *lock(&LAST_LOSS) = Some(Instant::now());
        self.lost.store(true, Ordering::Release);
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }

    /// Whether the loss of the device has been noticed.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Like [`Card::lost`], after asking the device for news; waits for its work in hand.
    pub fn check(&self) -> bool {
        let device = lock(&self.device).clone();
        if let Some(device) = device.filter(|_| !self.lost()) {
            // Polling a lost device may panic.
            let _ = catch_unwind(AssertUnwindSafe(|| {
                device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(POLL_LIMIT),
                })
            }));
        }
        self.lost()
    }

    /// Whether the window's drawing can be uploaded now. The library that draws it ends the
    /// program when it cannot, so this is asked before it does.
    pub fn can_draw(&self, queue: &wgpu::Queue) -> bool {
        let probe = lock(&self.probe);
        let size = NonZeroU64::new(wgpu::COPY_BUFFER_ALIGNMENT);
        let (Some(probe), Some(size)) = (probe.as_ref(), size) else {
            return true;
        };
        queue.write_buffer_with(probe, 0, size).is_some()
    }

    /// When the loss was noticed.
    pub fn since(&self) -> Option<Instant> {
        *lock(&self.since)
    }

    /// Lets go of the device of a closed window.
    pub fn release(&self) {
        lock(&self.probe).take();
        lock(&self.device).take();
    }

    /// What to do about a frame the surface did not give.
    pub fn surface(&self, status: &wgpu::CurrentSurfaceTexture) -> SurfaceErrorAction {
        match status {
            wgpu::CurrentSurfaceTexture::Outdated => SurfaceErrorAction::Reconfigure,
            wgpu::CurrentSurfaceTexture::Lost => SurfaceErrorAction::RecreateSurface,
            wgpu::CurrentSurfaceTexture::Occluded => SurfaceErrorAction::SkipFrame,
            // Setting it up failed before, or the card is too busy to give a frame.
            _ => {
                let mut retried = lock(&self.retried);
                let setup = matches!(status, wgpu::CurrentSurfaceTexture::Validation);
                if setup && retried.is_none_or(|at| at.elapsed() >= RETRY) {
                    *retried = Some(Instant::now());
                    return SurfaceErrorAction::Reconfigure;
                }
                // Not at once: that would be a busy loop.
                if let Some(ctx) = self.ctx.get() {
                    ctx.request_repaint_after(RETRY);
                }
                SurfaceErrorAction::SkipFrame
            }
        }
    }
}

/// Prints an error of the graphics card, each text once.
fn report(text: &str) {
    static SEEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);
    if lock(&SEEN).insert(text.to_string()) {
        let _ = writeln!(std::io::stderr(), "graphics card error: {text}");
    }
}

/// How long after a loss the panics of threads still on the lost device are expected.
const DYING: Duration = Duration::from_secs(5);
/// When the last device was lost.
static LAST_LOSS: Mutex<Option<Instant>> = Mutex::new(None);

/// A panic that the trouble with the card explains is told in one line, any other as before.
pub fn quiet_panics() {
    let usual = take_hook();
    set_hook(Box::new(move |info| {
        let recent = lock(&LAST_LOSS).is_some_and(|at| at.elapsed() < DYING);
        if of_the_card(recent, info.payload()) {
            report("work on the lost or full card was given up");
        } else {
            usual(info);
        }
    }));
}

/// Whether a panic that ended a window came from the trouble with the card: the device is lost,
/// or the drawing of the window found no room for its data, which the library cannot pass over.
pub fn of_the_card(lost: bool, panic: &(dyn Any + Send)) -> bool {
    let text = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
    lost || text.is_some_and(|t| t.starts_with("Failed to create staging buffer"))
}

/// The losses of the last minute.
#[derive(Default)]
pub struct Losses(Vec<Instant>);

impl Losses {
    /// Takes a loss at `now`; false to give up.
    pub fn open_again(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < WITHIN);
        self.0.push(now);
        self.0.len() <= AGAIN
    }
}

/// How long after a loss a window is tried for, while none can be made.
const LONGEST_WAIT: Duration = Duration::from_secs(120);

/// The tries after a loss that find no device or make no window; they are not losses.
#[derive(Default)]
pub struct Waiting(Option<Instant>);

impl Waiting {
    /// Takes a failed try at `now`; false to give up.
    pub fn go_on(&mut self, now: Instant) -> bool {
        now.duration_since(*self.0.get_or_insert(now)) < LONGEST_WAIT
    }

    /// A window was made again.
    pub fn over(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_up_after_three_losses_within_a_minute() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut losses = Losses::default();
        assert!([0, 10, 20].into_iter().all(|s| losses.open_again(at(s))));
        assert!(!losses.open_again(at(30)));
        let mut spread = Losses::default();
        assert!((0..10).all(|i| spread.open_again(at(i * 31))));
    }

    #[test]
    fn waits_two_minutes_for_a_device() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut waiting = Waiting::default();
        assert!((0..120).all(|s| waiting.go_on(at(s))));
        assert!(!waiting.go_on(at(120)));
        // The next loss has its own two minutes.
        waiting.over();
        assert!(waiting.go_on(at(500)));
        assert!(waiting.go_on(at(619)));
        assert!(!waiting.go_on(at(620)));
    }

    #[test]
    fn only_trouble_with_the_card_opens_the_window_again() {
        let panic = |text: &str| -> Box<dyn Any + Send> { Box::new(text.to_string()) };
        assert!(of_the_card(true, panic("anything").as_ref()));
        let staging = panic("Failed to create staging buffer for vertex data. ...");
        assert!(of_the_card(false, staging.as_ref()));
        assert!(!of_the_card(false, panic("index out of bounds").as_ref()));
        assert!(!of_the_card(false, &7));
    }
}
