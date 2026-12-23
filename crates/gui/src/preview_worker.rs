//! The thread that loads the render box and draws its pictures.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::wgpu;
use project::{JobState, Picture, Preview, SceneCamera, SceneFile, Sun};

use crate::map_worker::{MapPacks, SharedPacks};
use crate::opening::World;
use crate::save_picture::{Pixels, Take};
use crate::script;

/// The samples every pixel has before the path traced picture takes the quick light's place.
const SAMPLES_TO_SHOW: u32 = 4;
/// How long a view without path tracing rests before the speed of path tracing is measured.
const BEFORE_MEASURING: Duration = Duration::from_millis(500);
/// The most seconds of samples the measurement takes.
const MEASURING: f64 = 0.1;

/// What the window wants to see.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// The box, the camera and how to render.
    pub scene: SceneFile,
    /// The picture's size in physical pixels.
    pub size: [u32; 2],
    /// Path tracing is on; without it the quick light is the only picture.
    pub path: bool,
    /// The camera moves or the time of day is dragged: only the quick light is drawn.
    pub quick: bool,
    /// The samples a resting picture goes to.
    pub samples: u32,
    /// A render is running: a resting picture gets no samples.
    pub paused: bool,
}

/// What the worker tells. `job` is that of the request it answers.
pub enum Message {
    /// The picture has been drawn.
    Picture {
        /// The job of the box.
        job: Arc<JobState>,
        /// The number of the request.
        serial: u64,
        /// The image and its size, when the window does not have it yet.
        new: Option<(wgpu::TextureView, [u32; 2])>,
        /// The samples every pixel has.
        samples: u32,
        /// Nothing more will be drawn for this request.
        done: bool,
        /// Samples of a pixel per second the resting picture reached, once it is measured.
        rate: Option<f64>,
    },
    /// The speed of path tracing has been measured for a view that is not path traced.
    Rate {
        /// The job of the box.
        job: Arc<JobState>,
        /// The number of the request.
        serial: u64,
        /// Samples of a pixel per second; `None` when nothing could be told.
        rate: Option<f64>,
    },
    /// The box could not be loaded or drawn.
    Failed {
        /// The job of the box.
        job: Arc<JobState>,
        /// What to tell.
        error: String,
    },
    /// The answer to a pick.
    Picked {
        /// The job of the box.
        job: Arc<JobState>,
        /// The number of the pick.
        id: u64,
        /// What the pixel shows; `None` for the sky.
        picked: Option<gpu::Picked>,
    },
}

/// Takes the present picture, scaled down.
pub type Snapshot = Box<dyn FnOnce(Arc<Picture>) + Send>;

/// A request with its number and the job that loads its box.
struct Order {
    want: Want,
    serial: u64,
    job: Arc<JobState>,
}

#[derive(Default)]
struct Request {
    /// The newest order not yet taken.
    next: Option<Order>,
    /// Who waits for the present picture.
    snapshots: Vec<Snapshot>,
    /// Who waits for the picture in its own size.
    takes: Vec<Take>,
    /// The newest pick not yet answered: its number and pixel.
    pick: Option<(u64, [u32; 2])>,
    /// The preview is not on screen.
    resting: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Request>,
    changed: Condvar,
}

/// What the thread does next.
enum Next {
    Stop,
    Snapshot(Vec<Snapshot>),
    Take(Vec<Take>),
    New(Box<Order>),
    Pick(u64, [u32; 2]),
    /// More samples for the order in hand.
    More,
    /// The view has rested: the speed of path tracing is to be measured.
    Measure,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut Request)) {
        change(&mut self.request.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// Sleeps until there is something to do; `busy` says whether samples are lacking, `measure`
    /// when the speed is to be measured if nothing else comes first.
    fn next(&self, busy: bool, measure: Option<Instant>) -> Next {
        let mut request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            // Before all else: they ask for the picture as it is now.
            if !request.snapshots.is_empty() {
                return Next::Snapshot(std::mem::take(&mut request.snapshots));
            }
            if !request.takes.is_empty() {
                return Next::Take(std::mem::take(&mut request.takes));
            }
            if request.stop {
                return Next::Stop;
            }
            if let Some(order) = request.next.take() {
                return Next::New(Box::new(order));
            }
            // After a new order, so that it asks about that view; before more samples.
            if let Some((id, pixel)) = request.pick.take() {
                return Next::Pick(id, pixel);
            }
            if busy && !request.resting {
                return Next::More;
            }
            if let Some(at) = measure.filter(|_| !request.resting) {
                let left = at.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Next::Measure;
                }
                let (woken, _) = self
                    .changed
                    .wait_timeout(request, left)
                    .unwrap_or_else(PoisonError::into_inner);
                request = woken;
                continue;
            }
            request = self
                .changed
                .wait(request)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The window's end of the worker.
pub struct PreviewWorker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

impl PreviewWorker {
    /// Starts a worker; its messages arrive on the receiver and `ctx` is woken for each.
    pub fn start(
        world: Arc<World>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
    ) -> (PreviewWorker, Receiver<Message>) {
        let shared = Arc::new(Shared::default());
        let (send, receive) = channel();
        let held = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            // Dropped in reverse order: the channel closes, then the window is woken.
            let _wake = Wake(ctx.clone());
            let send = send;
            // Without packs the window says so itself.
            if let Ok(packs) = packs.wait() {
                work(&held, &world, packs, &gpu, &send, &ctx);
            }
        });
        (PreviewWorker { shared, thread }, receive)
    }

    /// Asks for a picture; only the newest request counts.
    pub fn want(&self, want: Want, serial: u64, job: Arc<JobState>) {
        self.shared.change(|r| {
            r.next = Some(Order { want, serial, job });
            r.resting = false;
        });
    }

    /// Asks what a pixel of the picture shows; only the newest question counts.
    pub fn pick(&self, id: u64, pixel: [u32; 2]) {
        self.shared.change(|r| r.pick = Some((id, pixel)));
    }

    /// Hands the present picture to `take`, on the worker's thread.
    pub fn snapshot(&self, take: Snapshot) {
        self.shared.change(|r| r.snapshots.push(take));
    }

    /// Hands the present picture in its own size to `take`, on the worker's thread.
    pub fn picture(&self, take: Take) {
        self.shared.change(|r| r.takes.push(take));
    }

    /// Stops drawing until the next request; the loaded box stays.
    pub fn rest(&self) {
        self.shared.change(|r| {
            r.next = None;
            r.pick = None;
            r.resting = true;
        });
    }

    /// Tells the worker to end, without waiting for it.
    pub fn stop(&self) {
        self.shared.change(|r| r.stop = true);
    }

    /// True once the thread has ended.
    pub fn ended(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits for the thread.
    pub fn join(self) {
        let _ = self.thread.join();
    }
}

/// Wakes the window when dropped.
struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// What the thread holds between two steps.
#[derive(Default)]
struct Drawer {
    preview: Option<Preview>,
    /// The job and image size whose texture the window has.
    sent: Option<(Arc<JobState>, [u32; 2])>,
    /// The image was last drawn from samples, not from the quick light.
    path_shown: bool,
    /// The seconds resting batches took since the order came, and the samples then.
    timed: (f64, u32),
    /// The view whose speed was measured last.
    measured: Option<ViewOf>,
}

/// What the measured speed belongs to: the box's job, the camera, the sun and the size.
type ViewOf = (Arc<JobState>, SceneCamera, Sun, [u32; 2]);

impl Drawer {
    /// Makes the preview fit the order; false if its loading was cancelled.
    fn prepare(
        &mut self,
        order: &Order,
        world: &World,
        packs: &MapPacks,
        gpu: &gpu::Gpu,
    ) -> Result<bool, String> {
        let scene = &order.want.scene;
        if self.preview.as_ref().is_none_or(|p| !p.fits(scene)) {
            // Dropped before the new box loads: it may hold a gigabyte of graphics memory.
            self.preview = None;
            self.sent = None;
            self.preview = Preview::load(
                &world.open,
                &packs.packs,
                &packs.tints,
                scene,
                gpu,
                &order.job,
            )
            .map_err(|e| e.to_string())?;
        }
        let Some(preview) = &mut self.preview else {
            return Ok(false);
        };
        preview
            .set_view(scene, order.want.size)
            .map_err(|e| e.to_string())?;
        self.timed = (0.0, preview.samples());
        Ok(true)
    }

    /// Whether the speed of path tracing is still to be measured for this order's view: only
    /// without path tracing, at rest, while no render runs, and when there are no samples that
    /// have told it already.
    fn wants_measure(&self, order: &Order) -> bool {
        let want = &order.want;
        let done = self
            .measured
            .as_ref()
            .is_some_and(|(job, camera, sun, size)| {
                Arc::ptr_eq(job, &order.job)
                    && (*camera, *sun, *size)
                        == (want.scene.camera, want.scene.render.sun, want.size)
            });
        !want.path
            && !want.paused
            && !done
            && self.preview.as_ref().is_some_and(|p| p.samples() == 0)
    }

    /// Measures the speed for the order's view; the samples it takes are not shown.
    fn measure(&mut self, order: &Order) -> Result<Option<Message>, String> {
        let Some(preview) = &mut self.preview else {
            return Ok(None);
        };
        let rate = preview.measure(MEASURING).map_err(|e| e.to_string())?;
        let want = &order.want;
        let job = Arc::clone(&order.job);
        self.measured = Some((job, want.scene.camera, want.scene.render.sun, want.size));
        Ok(Some(Message::Rate {
            job: Arc::clone(&order.job),
            serial: order.serial,
            rate,
        }))
    }

    /// Draws once for the order; returns the message and whether more samples are lacking.
    fn draw(&mut self, order: &Order, new: bool) -> Result<Option<(Message, bool)>, String> {
        let Some(preview) = &mut self.preview else {
            return Ok(None);
        };
        let want = &order.want;
        let enough = SAMPLES_TO_SHOW.min(want.samples);
        // The picture already shows the samples of this view: it is not taken back to the quick
        // light.
        let lit = self.path_shown && preview.samples() > 0;
        let rested = new && preview.samples() < enough && !lit;
        // While a render runs a resting picture stays as it is.
        let paused = want.paused && !want.quick;
        let mut rate = None;
        let done = if !want.path {
            preview.draw_quick().map_err(|e| e.to_string())?;
            self.path_shown = false;
            true
        } else if want.quick || rested {
            preview.draw_quick().map_err(|e| e.to_string())?;
            self.path_shown = false;
            paused
        } else if paused {
            // A change of the brightness still shows: it needs no new samples.
            if new && self.path_shown {
                preview.draw_path().map_err(|e| e.to_string())?;
            }
            true
        } else {
            let began = Instant::now();
            let added = preview.samples() < want.samples
                && preview
                    .add(gpu::WINDOW_TARGET_SECONDS, want.samples)
                    .map_err(|e| e.to_string())?;
            let samples = preview.samples();
            if added {
                self.timed.0 += began.elapsed().as_secs_f64();
                let (seconds, from) = self.timed;
                // Too short a time or too few samples say little.
                if seconds > 0.05 && samples > from {
                    let [width, height] = preview.image().size();
                    let pixels = f64::from(width) * f64::from(height);
                    rate = Some(f64::from(samples - from) * pixels / seconds);
                }
            }
            if samples >= enough || lit {
                preview.draw_path().map_err(|e| e.to_string())?;
                self.path_shown = true;
            }
            samples >= want.samples || !added
        };
        let size = preview.image().size();
        let has = self
            .sent
            .as_ref()
            .is_some_and(|(job, had)| Arc::ptr_eq(job, &order.job) && *had == size);
        let new = (!has).then(|| (preview.image().view().clone(), size));
        self.sent = Some((Arc::clone(&order.job), size));
        // The samples a picture without path tracing may have are not shown.
        let samples = if want.path { preview.samples() } else { 0 };
        // A speed still to be measured keeps the request open, for a script's `wait`.
        let done = done && !self.wants_measure(order);
        let message = Message::Picture {
            job: Arc::clone(&order.job),
            serial: order.serial,
            new,
            samples,
            done,
            rate,
        };
        // The quick light is one picture for each request, and while a render runs nothing
        // follows it.
        let more = want.path && !want.quick && !done && !want.paused;
        Ok(Some((message, more)))
    }
}

/// One request after the other, until told to stop.
fn work(
    shared: &Shared,
    world: &World,
    packs: &MapPacks,
    gpu: &gpu::Gpu,
    send: &Sender<Message>,
    ctx: &egui::Context,
) {
    let mut drawer = Drawer::default();
    let mut order: Option<Box<Order>> = None;
    let mut busy = false;
    let mut measure: Option<Instant> = None;
    loop {
        let next = shared.next(busy, measure);
        if !matches!(next, Next::Stop) {
            script::gpu_round();
        }
        let new = match next {
            Next::Stop => return,
            Next::Snapshot(takers) => {
                // Without a picture the rows stay without one.
                if let Some(picture) = drawer.preview.as_ref().and_then(|p| p.picture().ok()) {
                    let picture = Arc::new(picture);
                    takers
                        .into_iter()
                        .for_each(|take| take(Arc::clone(&picture)));
                }
                continue;
            }
            Next::Take(takes) => {
                for take in takes {
                    let pixels = drawer.preview.as_ref().map(|p| {
                        let image = p.image();
                        let rgba = image.read()?;
                        let rgb = rgba
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .flat_map(|p| [p[0], p[1], p[2]]);
                        Ok(Pixels {
                            size: image.size(),
                            rgb: rgb.collect(),
                        })
                    });
                    take(pixels.unwrap_or_else(|| Err("The preview stopped.".to_string())));
                }
                continue;
            }
            Next::New(next) => {
                order = Some(next);
                true
            }
            Next::More => false,
            Next::Measure => {
                measure = None;
                if let Some(order) = &order {
                    let message = drawer.measure(order).unwrap_or_else(|error| {
                        drawer = Drawer::default();
                        let job = Arc::clone(&order.job);
                        Some(Message::Failed { job, error })
                    });
                    if let Some(message) = message {
                        if send.send(message).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
                continue;
            }
            Next::Pick(id, pixel) => {
                if let Some(order) = &order {
                    // A pick that fails opens no menu; drawing says what is wrong.
                    let preview = drawer.preview.as_mut();
                    let picked = preview.and_then(|p| p.pick(pixel).ok().flatten());
                    let job = Arc::clone(&order.job);
                    if send.send(Message::Picked { job, id, picked }).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                continue;
            }
        };
        let Some(order) = &order else {
            continue;
        };
        let drawn = (|| {
            if new && !drawer.prepare(order, world, packs, gpu)? {
                return Ok(None);
            }
            drawer.draw(order, new)
        })();
        // A new request starts the rest anew.
        measure = (drawn.is_ok() && drawer.wants_measure(order))
            .then(|| Instant::now() + BEFORE_MEASURING);
        let message = match drawn {
            Ok(Some((message, more))) => {
                busy = more;
                message
            }
            Ok(None) => {
                busy = false;
                continue;
            }
            Err(error) => {
                busy = false;
                drawer = Drawer::default();
                let job = Arc::clone(&order.job);
                Message::Failed { job, error }
            }
        };
        if send.send(message).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
