//! The thread that loads the render box and draws its pictures.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::wgpu;
use project::{JobState, Picture, Preview, SceneCamera, SceneFile, SceneMode, Sun};

use crate::map_worker::{MapPacks, SharedPacks};
use crate::opening::World;
use crate::save_picture::{Pixels, Take};
use crate::script;

/// The samples every pixel has before the path traced picture takes the quick light's place.
const SAMPLES_TO_SHOW: u32 = 4;
/// How long a view without path tracing rests before its picture gets more rays per pixel.
const BEFORE_REFINING: Duration = Duration::from_millis(150);
/// While a render runs, a step of refining starts no sooner than this many times the card's time
/// of the one before after it: the render keeps about nine tenths of the card.
const SPREAD_BESIDE_A_RENDER: u32 = 10;
/// The least time between two pictures without noise while samples come in: the filter takes
/// about as long as a batch of samples.
const BETWEEN_CLEANED: Duration = Duration::from_millis(100);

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
    /// Path traced pictures have their noise taken out.
    pub remove_noise: bool,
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
        /// Rays of a pixel per second a quick picture of the view took, when one was drawn.
        quick_rate: Option<f64>,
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
    /// The blocks without files in a box just loaded, with their cells.
    Missing(Vec<(String, u64)>),
    /// A small picture asked for with [`PreviewWorker::small`].
    Small {
        /// The job of the box.
        job: Arc<JobState>,
        /// The scene it shows.
        scene: Box<SceneFile>,
        /// `None` when it could not be drawn.
        picture: Option<Arc<Picture>>,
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
    /// The small picture asked for: its scene and size.
    small: Option<(Box<SceneFile>, [u32; 2])>,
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
    Small(Box<SceneFile>, [u32; 2]),
    /// More samples for the order in hand.
    More,
    /// Work a view without path tracing gets once it rests.
    Rest(Rest),
}

/// The work a view without path tracing gets once it rests.
#[derive(Clone, Copy)]
enum Rest {
    /// A step towards the picture of all rays.
    Refine,
    /// The speed of path tracing is to be measured.
    Measure,
}

impl Shared {
    /// True when something else is asked for, so that work for a resting view is to stop.
    fn interrupted(&self) -> bool {
        let request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        request.next.is_some()
            || request.pick.is_some()
            || !request.snapshots.is_empty()
            || request.stop
            || request.resting
    }

    fn change(&self, change: impl FnOnce(&mut Request)) {
        change(&mut self.request.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// Sleeps until there is something to do; `busy` says whether samples are lacking, `later`
    /// what a resting view gets when, if nothing else comes first.
    fn next(&self, busy: bool, later: Option<(Instant, Rest)>) -> Next {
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
            // Small and quick to draw: it goes between two batches of the resting picture.
            if let Some((scene, size)) = request.small.take() {
                return Next::Small(scene, size);
            }
            if busy && !request.resting {
                return Next::More;
            }
            if let Some((at, rest)) = later.filter(|_| !request.resting) {
                let left = at.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Next::Rest(rest);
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

    /// Asks for a small picture of `scene`, a scene of the box loaded.
    pub fn small(&self, scene: SceneFile, size: [u32; 2]) {
        self.shared
            .change(|r| r.small = Some((Box::new(scene), size)));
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
            r.small = None;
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
    /// The blocks without files of a box loaded and not yet told.
    found: Option<Vec<(String, u64)>>,
    /// The job and image size whose texture the window has.
    sent: Option<(Arc<JobState>, [u32; 2])>,
    /// The image was last drawn from samples, not from the quick light.
    path_shown: bool,
    /// The seconds resting batches took since the order came, and the samples then.
    timed: (f64, u32),
    /// The view whose speed was measured last.
    measured: Option<ViewOf>,
    /// The view whose quick light the image holds, when it was drawn without path tracing.
    quick_of: Option<QuickOf>,
    /// That quick light has all its rays.
    refined: bool,
    /// The seconds the steps towards all its rays have taken so far.
    refine_seconds: f64,
    /// When the next step towards all its rays may start beside a render.
    next_step: Option<Instant>,
    /// The view of the last quick picture timed, and the fastest it was drawn.
    fastest: Option<(ViewOf, f64)>,
    /// When the samples were last drawn into the image.
    drawn_at: Option<Instant>,
}

/// What a quick light picture shows; a request that differs in nothing of this keeps it.
#[derive(PartialEq)]
struct QuickOf {
    /// The box's job, by its address.
    job: *const JobState,
    /// The scene, but for the samples, which quick light does not read.
    scene: SceneFile,
    size: [u32; 2],
}

impl QuickOf {
    fn new(order: &Order) -> QuickOf {
        let mut scene = order.want.scene.clone();
        scene.render.samples = 1;
        QuickOf {
            job: Arc::as_ptr(&order.job),
            scene,
            size: order.want.size,
        }
    }
}

/// What the measured speed belongs to: the box's job, the camera, the sun, the size and the
/// look.
type ViewOf = (Arc<JobState>, SceneCamera, Sun, [u32; 2], SceneMode);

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
            self.quick_of = None;
            self.preview = Preview::load(
                &world.open,
                &packs.packs,
                &packs.tints,
                scene,
                gpu,
                &order.job,
            )
            .map_err(|e| e.to_string())?;
            let found = self.preview.as_ref().map(|p| p.missing_blocks().to_vec());
            self.found = found.filter(|f| !f.is_empty());
        }
        let Some(preview) = &mut self.preview else {
            return Ok(false);
        };
        preview
            .set_view(scene, order.want.size)
            .map_err(|e| e.to_string())?;
        preview.set_remove_noise(order.want.remove_noise);
        self.timed = (0.0, preview.samples());
        Ok(true)
    }

    /// Whether the speed of path tracing is still to be measured for this order's view: only
    /// without path tracing, at rest, while no render runs, and when there are no samples that
    /// have told it already. Never for a look that takes no samples.
    fn wants_measure(&self, order: &Order) -> bool {
        let want = &order.want;
        let done = self
            .measured
            .as_ref()
            .is_some_and(|view| same_view(view, &view_of(order)));
        !want.path
            && !matches!(
                want.scene.render.mode,
                SceneMode::Preview | SceneMode::Fancy
            )
            && !want.paused
            && !done
            && self.preview.as_ref().is_some_and(|p| p.samples() == 0)
    }

    /// Measures the speed for the order's view; the samples it takes are not shown.
    fn measure(&mut self, order: &Order, shared: &Shared) -> Result<Option<Message>, String> {
        let Some(preview) = &mut self.preview else {
            return Ok(None);
        };
        let rate = preview
            .measure(|| shared.interrupted())
            .map_err(|e| e.to_string())?;
        // Given up for something else: it is measured when the view rests again.
        if rate.is_none() {
            return Ok(None);
        }
        self.measured = Some(view_of(order));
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
        let mut quick_rate = None;
        let done = if !want.path {
            // Drawn anew only when it would differ: a refined picture stays as it is.
            let of = QuickOf::new(order);
            if self.path_shown || self.quick_of.as_ref() != Some(&of) {
                let seconds = preview.draw_quick().map_err(|e| e.to_string())?;
                let rate = rays_per_second(preview.image().size(), 1, seconds);
                quick_rate = rate.map(|rate| fastest(&mut self.fastest, view_of(order), rate));
                self.quick_of = Some(of);
                self.refined = false;
                self.refine_seconds = 0.0;
            }
            preview.release_cleaner();
            self.path_shown = false;
            true
        } else if want.quick || rested {
            self.quick_of = None;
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
            self.quick_of = None;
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
            let soon = want.remove_noise
                && self.path_shown
                && !new
                && added
                && samples < want.samples
                && self
                    .drawn_at
                    .is_some_and(|at| at.elapsed() < BETWEEN_CLEANED);
            if (samples >= enough || lit) && !soon {
                preview.draw_path().map_err(|e| e.to_string())?;
                self.path_shown = true;
                self.drawn_at = Some(Instant::now());
            }
            samples >= want.samples || !added
        };
        // A picture still to be refined, or a speed still to be measured, keeps the request open,
        // for a script's `wait`.
        let done = done && self.settled(order);
        let message = self.picture(order, done, (rate, quick_rate));
        // The quick light is one picture for each request, and while a render runs nothing
        // follows it.
        let more = want.path && !want.quick && !done && !want.paused;
        Ok(message.map(|message| (message, more)))
    }

    /// Nothing is left for a resting view: no rays and no measurement.
    fn settled(&self, order: &Order) -> bool {
        self.rest_work(order).is_none()
    }

    /// What the order's view still gets once it rests.
    fn rest_work(&self, order: &Order) -> Option<Rest> {
        if !order.want.path && self.quick_of.is_some() && !self.refined {
            Some(Rest::Refine)
        } else if self.wants_measure(order) {
            Some(Rest::Measure)
        } else {
            None
        }
    }

    /// The message that the picture has been drawn.
    fn picture(
        &mut self,
        order: &Order,
        done: bool,
        (rate, quick_rate): (Option<f64>, Option<f64>),
    ) -> Option<Message> {
        let preview = self.preview.as_ref()?;
        let size = preview.image().size();
        let has = self
            .sent
            .as_ref()
            .is_some_and(|(job, had)| Arc::ptr_eq(job, &order.job) && *had == size);
        let new = (!has).then(|| (preview.image().view().clone(), size));
        self.sent = Some((Arc::clone(&order.job), size));
        // The samples a picture without path tracing may have are not shown.
        let samples = if order.want.path {
            preview.samples()
        } else {
            0
        };
        Some(Message::Picture {
            job: Arc::clone(&order.job),
            serial: order.serial,
            new,
            samples,
            done,
            rate,
            quick_rate,
        })
    }

    /// One step of refining the resting picture; a message when the picture changed.
    fn refine(&mut self, order: &Order) -> Result<Option<Message>, String> {
        let Some(preview) = &mut self.preview else {
            return Ok(None);
        };
        let began = Instant::now();
        let step = preview.refine().map_err(|e| e.to_string())?;
        self.refine_seconds += began.elapsed().as_secs_f64();
        let rays = preview.quick_rays();
        self.refined = step.rays >= rays;
        self.next_step = Some(began + step.took * SPREAD_BESIDE_A_RENDER);
        if !step.shown {
            return Ok(None);
        }
        // All rays say more of the speed than the one of the first picture.
        let rate = self
            .preview
            .as_ref()
            .filter(|_| self.refined)
            .and_then(|p| rays_per_second(p.image().size(), rays, self.refine_seconds));
        let quick_rate = rate.map(|rate| fastest(&mut self.fastest, view_of(order), rate));
        let done = self.settled(order);
        Ok(self.picture(order, done, (None, quick_rate)))
    }
}

/// What a speed measured for this order belongs to.
fn view_of(order: &Order) -> ViewOf {
    let want = &order.want;
    let job = Arc::clone(&order.job);
    let render = &want.scene.render;
    (job, want.scene.camera, render.sun, want.size, render.mode)
}

/// Whether two speeds were measured for one view.
fn same_view(a: &ViewOf, b: &ViewOf) -> bool {
    Arc::ptr_eq(&a.0, &b.0) && (a.1, a.2, a.3, a.4) == (b.1, b.2, b.3, b.4)
}

/// The fastest speed `view` was drawn at, `rate` among them. A card that rested is slow for a
/// while, and whatever else uses it only slows a picture down.
fn fastest(kept: &mut Option<(ViewOf, f64)>, view: ViewOf, rate: f64) -> f64 {
    let before = kept.as_ref().filter(|(of, _)| same_view(of, &view));
    let best = before.map_or(rate, |(_, best)| best.max(rate));
    *kept = Some((view, best));
    best
}

/// Rays of a pixel per second of a picture of `size` with `rays` per pixel that took `seconds`.
fn rays_per_second([width, height]: [u32; 2], rays: u32, seconds: f64) -> Option<f64> {
    let work = f64::from(width) * f64::from(height) * f64::from(rays);
    (seconds > 0.0).then(|| work / seconds)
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
    let mut later: Option<(Instant, Rest)> = None;
    loop {
        let next = shared.next(busy, later);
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
                    take(pixels.unwrap_or_else(|| Err("The 3D view stopped.".to_string())));
                }
                continue;
            }
            Next::New(next) => {
                order = Some(next);
                true
            }
            Next::More => false,
            Next::Rest(rest) => {
                later = None;
                if let Some(order) = &order {
                    let message = match rest {
                        Rest::Refine => drawer.refine(order),
                        Rest::Measure => drawer.measure(order, shared),
                    };
                    let message = match message {
                        // The next step follows at once, unless something else came.
                        Ok(message) => {
                            let at = drawer
                                .next_step
                                .filter(|_| order.want.paused)
                                .unwrap_or_else(Instant::now);
                            later = drawer.rest_work(order).map(|rest| (at, rest));
                            message
                        }
                        Err(error) => {
                            drawer = Drawer::default();
                            let job = Arc::clone(&order.job);
                            Some(Message::Failed { job, error })
                        }
                    };
                    if let Some(message) = message {
                        if send.send(message).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
                continue;
            }
            Next::Small(scene, size) => {
                if let Some(order) = &order {
                    let preview = drawer.preview.as_ref().filter(|p| p.fits(&scene));
                    let picture =
                        preview.and_then(|p| p.small_picture(&scene, size).ok().map(Arc::new));
                    let job = Arc::clone(&order.job);
                    let message = Message::Small {
                        job,
                        scene,
                        picture,
                    };
                    if send.send(message).is_err() {
                        return;
                    }
                    ctx.request_repaint();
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
        if let Some(found) = drawer.found.take()
            && send.send(Message::Missing(found)).is_err()
        {
            return;
        }
        // A new request starts the rest anew.
        later = drawer
            .rest_work(order)
            .filter(|_| drawn.is_ok())
            .map(|rest| (Instant::now() + BEFORE_REFINING, rest));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output_fields::estimate;

    #[test]
    fn a_larger_render_takes_longer_at_the_speed_of_the_quick_picture() {
        // A picture of 1000 x 1000 with one ray in a tenth of a second.
        let rate = rays_per_second([1000, 1000], 1, 0.1).unwrap();
        let said = |size| estimate(rate, size, gpu::QUICK_RAYS);
        assert_eq!(said([160, 90]), "About 1 s to render");
        assert_eq!(said([1920, 1080]), "About 3 s to render");
        assert_eq!(said([7680, 4320]), "About 53 s to render");
        assert_eq!(rays_per_second([1000, 1000], 1, 0.0), None);
    }

    #[test]
    fn a_slow_picture_of_the_same_view_does_not_slow_the_estimate() {
        let scene = crate::iso_worker::scene_at(9000.0);
        let job: Arc<JobState> = Arc::default();
        let (camera, sun, mode) = (scene.camera, scene.render.sun, scene.render.mode);
        let of = |size| (Arc::clone(&job), camera, sun, size, mode);
        let mut kept = None;
        assert_eq!(fastest(&mut kept, of([8, 8]), 5.0), 5.0);
        assert_eq!(fastest(&mut kept, of([8, 8]), 2.0), 5.0);
        assert_eq!(fastest(&mut kept, of([8, 8]), 7.0), 7.0);
        assert_eq!(fastest(&mut kept, of([9, 8]), 2.0), 2.0);
    }
}
