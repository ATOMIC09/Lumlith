//! The system's window for choosing a path, which the window's frames do not wait for.
//!
//! The window is made on the thread that draws, as macOS asks, and belongs to the program's own.
//! Its answer is waited for on a thread of its own that nothing joins, so the program can end
//! while it is open; its end takes that window with it.

use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use eframe::egui;

/// What a script answers a question with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// At once; `None` is a cancel.
    Now(Option<PathBuf>),
    /// With the reply that is set next, as a person who takes a while.
    Later,
}

/// What those made [`AskPath::beside`] each other share.
#[derive(Default)]
struct Shared {
    /// The script's reply for the question that comes next, to whoever asks first.
    next: Option<Reply>,
    /// The question a script has not answered yet.
    held: Option<Sender<Option<PathBuf>>>,
    /// Lives as long as the question that is open.
    open: Weak<()>,
}

/// The questions for a path: of all beside each other one is open at a time.
#[derive(Default)]
pub struct AskPath {
    /// A script runs: the system's window is never opened.
    scripted: bool,
    shared: Arc<Mutex<Shared>>,
    /// The answer on its way, and what says that the question is open.
    coming: Option<(Receiver<Option<PathBuf>>, Arc<()>)>,
}

/// What the "Save as" window shows.
pub struct SaveAs<'a> {
    /// The window's title.
    pub title: &'a str,
    /// The one type of file: its name and its ending.
    pub kind: (&'a str, &'a str),
    /// The name filled in.
    pub name: &'a str,
}

impl AskPath {
    /// Asks a person, or nobody where `scripted`.
    pub fn new(scripted: bool) -> AskPath {
        AskPath {
            scripted,
            ..AskPath::default()
        }
    }

    /// Another one for other questions, which shares the script's replies.
    pub fn beside(&self) -> AskPath {
        AskPath {
            scripted: self.scripted,
            shared: Arc::clone(&self.shared),
            coming: None,
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets what a script answers the question that is held, or else the next one.
    pub fn answer_next(&mut self, reply: Reply) {
        let mut shared = self.shared();
        match (shared.held.take(), reply) {
            (Some(held), Reply::Now(path)) => {
                let _ = held.send(path);
            }
            (held, reply) => (shared.held, shared.next) = (held, Some(reply)),
        }
    }

    /// Whether a window is open, of this one or of one beside it.
    pub fn open_somewhere(&self) -> bool {
        self.shared().open.upgrade().is_some()
    }

    /// Whether an answer is on its way: not so while a script holds its question back.
    pub fn asking(&self) -> bool {
        self.coming.is_some() && self.shared().held.is_none()
    }

    /// Asks for a folder, starting in `start` or the nearest folder above it that exists; does
    /// nothing while a question is open.
    pub fn folder(&mut self, frame: &eframe::Frame, start: Option<&Path>, ctx: &egui::Context) {
        if self.open_somewhere() {
            return;
        }
        if self.scripted {
            self.answer_by_script(ctx);
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_parent(frame)
            .set_can_create_directories(true);
        if let Some(there) = start.and_then(|s| s.ancestors().find(|a| a.is_dir())) {
            dialog = dialog.set_directory(there);
        }
        self.wait_for(dialog.pick_folder(), ctx);
    }

    /// Asks for a scene file, starting in `start` or the nearest folder above it that exists;
    /// does nothing while a question is open.
    pub fn scene_file(&mut self, frame: &eframe::Frame, start: Option<&Path>, ctx: &egui::Context) {
        if self.open_somewhere() {
            return;
        }
        if self.scripted {
            self.answer_by_script(ctx);
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_parent(frame)
            .add_filter("Scene file", &["json"]);
        if let Some(there) = start.and_then(|s| s.ancestors().find(|a| a.is_dir())) {
            dialog = dialog.set_directory(there);
        }
        self.wait_for(dialog.pick_file(), ctx);
    }

    /// Asks where to save a file, starting in `start` or the nearest folder above it that
    /// exists; does nothing while a question is open. A script's run prints what would show.
    pub fn save_file(
        &mut self,
        frame: &eframe::Frame,
        what: SaveAs<'_>,
        start: Option<&Path>,
        ctx: &egui::Context,
    ) {
        if self.open_somewhere() {
            return;
        }
        let there = start.and_then(|s| s.ancestors().find(|a| a.is_dir()));
        if self.scripted {
            let folder = there.map_or("-".to_string(), |d| d.display().to_string());
            let _ = writeln!(
                std::io::stdout(),
                "ask \"{}\" for \"{}\" in {folder}",
                what.title,
                what.name
            );
            self.answer_by_script(ctx);
            return;
        }
        let (kind, ending) = what.kind;
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_parent(frame)
            .set_title(what.title)
            .set_file_name(what.name)
            .add_filter(kind, &[ending])
            .set_can_create_directories(true);
        if let Some(there) = there {
            dialog = dialog.set_directory(there);
        }
        self.wait_for(dialog.save_file(), ctx);
    }

    /// The script's reply, a cancel where it set none.
    fn answer_by_script(&mut self, ctx: &egui::Context) {
        let reply = self.shared().next.take();
        match reply.unwrap_or(Reply::Now(None)) {
            Reply::Now(answer) => self.wait_for_path(async { answer }, ctx),
            Reply::Later => {
                let (send, receive) = channel();
                self.shared().held = Some(send);
                self.hold(receive);
            }
        }
    }

    /// Takes the question as open until its answer is taken from `receive`.
    fn hold(&mut self, receive: Receiver<Option<PathBuf>>) {
        let token = Arc::new(());
        self.shared().open = Arc::downgrade(&token);
        self.coming = Some((receive, token));
    }

    /// Waits for what the system's window gives.
    fn wait_for<F>(&mut self, chosen: F, ctx: &egui::Context)
    where
        F: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    {
        let path = async { chosen.await.map(|file| file.path().to_path_buf()) };
        self.wait_for_path(path, ctx);
    }

    fn wait_for_path<F>(&mut self, path: F, ctx: &egui::Context)
    where
        F: Future<Output = Option<PathBuf>> + Send + 'static,
    {
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(block_on(path));
            ctx.request_repaint();
        });
        self.hold(receive);
    }

    /// The answer, once: `None` while there is none, `Some(None)` after a cancel.
    pub fn outcome(&mut self) -> Option<Option<PathBuf>> {
        match self.coming.as_ref()?.0.try_recv() {
            Err(TryRecvError::Empty) => None,
            answer => {
                self.coming = None;
                Some(answer.ok().flatten())
            }
        }
    }

    /// The path chosen, once; `None` while there is none and after a cancel.
    pub fn answer(&mut self) -> Option<PathBuf> {
        self.outcome().flatten()
    }
}

/// Wakes the thread that waits.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` to its end on this thread.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait(ask: &mut AskPath) -> Option<PathBuf> {
        let until = Instant::now() + Duration::from_secs(10);
        while ask.coming.is_some() && Instant::now() < until {
            if let Some(path) = ask.answer() {
                return Some(path);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(ask.coming.is_none(), "no answer came");
        None
    }

    #[test]
    fn a_script_answers_once() {
        let ctx = egui::Context::default();
        let mut ask = AskPath::new(true);
        ask.answer_next(Reply::Now(Some(PathBuf::from("a"))));
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), Some(PathBuf::from("a")));
        // Used up, and a cancel: nothing comes.
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), None);
        ask.answer_next(Reply::Now(None));
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), None);
    }

    #[test]
    fn those_beside_each_other_share_the_answer() {
        let ctx = egui::Context::default();
        let mut folders = AskPath::new(true);
        let mut files = folders.beside();
        folders.answer_next(Reply::Now(Some(PathBuf::from("a.json"))));
        files.answer_by_script(&ctx);
        assert_eq!(wait(&mut files), Some(PathBuf::from("a.json")));
        folders.answer_by_script(&ctx);
        assert_eq!(wait(&mut folders), None);
    }

    #[test]
    fn one_question_at_a_time_and_a_script_may_take_a_while() {
        let ctx = egui::Context::default();
        let mut ask = AskPath::new(true);
        let other = ask.beside();
        ask.answer_next(Reply::Later);
        ask.answer_by_script(&ctx);
        assert!(other.open_somewhere() && !ask.asking());
        assert_eq!(ask.outcome(), None);
        ask.answer_next(Reply::Now(None));
        assert_eq!(ask.outcome(), Some(None), "a cancel is told apart");
        assert!(!other.open_somewhere());
    }

    #[test]
    fn waits_for_what_is_woken_later() {
        let (send, receive) = channel::<Waker>();
        let other = std::thread::spawn(move || receive.recv().unwrap().wake());
        let mut asked = false;
        let value = block_on(std::future::poll_fn(|context| {
            if asked {
                return Poll::Ready(7);
            }
            asked = true;
            send.send(context.waker().clone()).unwrap();
            Poll::Pending
        }));
        assert_eq!(value, 7);
        other.join().unwrap();
    }
}
