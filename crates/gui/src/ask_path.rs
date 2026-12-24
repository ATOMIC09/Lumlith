//! The system's window for choosing a path, which the window's frames do not wait for.
//!
//! The window is made on the thread that draws, as macOS asks, and belongs to the program's own.
//! Its answer is waited for on a thread of its own that nothing joins, so the program can end
//! while it is open; its end takes that window with it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use eframe::egui;

/// The questions for a path: one is open at a time.
#[derive(Default)]
pub struct AskPath {
    /// A script runs: the system's window is never opened.
    scripted: bool,
    /// What the script answers the next time, to whoever of those made [`AskPath::beside`]
    /// each other asks first; `None` within is a cancel.
    next: Arc<Mutex<Option<Option<PathBuf>>>>,
    /// The answer on its way.
    coming: Option<Receiver<Option<PathBuf>>>,
}

impl AskPath {
    /// Asks a person, or nobody where `scripted`.
    pub fn new(scripted: bool) -> AskPath {
        AskPath {
            scripted,
            ..AskPath::default()
        }
    }

    /// Another one for other questions, which shares the script's answers.
    pub fn beside(&self) -> AskPath {
        AskPath {
            scripted: self.scripted,
            next: Arc::clone(&self.next),
            coming: None,
        }
    }

    /// Sets what a script answers the next time.
    pub fn answer_next(&mut self, answer: Option<PathBuf>) {
        *self.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
    }

    /// Whether a question has not been answered yet.
    pub fn asking(&self) -> bool {
        self.coming.is_some()
    }

    /// Asks for a folder, starting in `start` or the nearest folder above it that exists; does
    /// nothing while a question is open.
    pub fn folder(&mut self, frame: &eframe::Frame, start: Option<&Path>, ctx: &egui::Context) {
        if self.coming.is_some() {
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
        if self.coming.is_some() {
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

    /// The script's answer, a cancel where it gave none.
    fn answer_by_script(&mut self, ctx: &egui::Context) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = next.take().flatten();
        drop(next);
        self.wait_for_path(async { answer }, ctx);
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
        self.coming = Some(receive);
    }

    /// The path chosen, once; `None` while there is none and after a cancel.
    pub fn answer(&mut self) -> Option<PathBuf> {
        match self.coming.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => None,
            answer => {
                self.coming = None;
                answer.ok().flatten()
            }
        }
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
        ask.answer_next(Some(PathBuf::from("a")));
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), Some(PathBuf::from("a")));
        // Used up, and a cancel: nothing comes.
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), None);
        ask.answer_next(None);
        ask.answer_by_script(&ctx);
        assert_eq!(wait(&mut ask), None);
    }

    #[test]
    fn those_beside_each_other_share_the_answer() {
        let ctx = egui::Context::default();
        let mut folders = AskPath::new(true);
        let mut files = folders.beside();
        folders.answer_next(Some(PathBuf::from("a.json")));
        files.answer_by_script(&ctx);
        assert_eq!(wait(&mut files), Some(PathBuf::from("a.json")));
        folders.answer_by_script(&ctx);
        assert_eq!(wait(&mut folders), None);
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
