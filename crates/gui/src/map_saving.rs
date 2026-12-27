//! The map being saved, as the program holds it: the one job, which outlives the screen of its
//! world, and what became of it.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;

use crate::map_save::{MapSave, Request};
use crate::saving::Write;

/// The job, if there is one, and the note of the last that ended.
pub struct MapSaving {
    /// The maps whose place has been chosen.
    chosen: (Sender<Request>, Receiver<Request>),
    job: Option<MapSave>,
    /// The user has stopped the job, which is still ending.
    stopped: bool,
    /// The file written, or why none was.
    note: Option<Result<PathBuf, String>>,
    /// The note has come since it was last asked for.
    fresh: bool,
}

impl Default for MapSaving {
    fn default() -> MapSaving {
        MapSaving {
            chosen: channel(),
            job: None,
            stopped: false,
            note: None,
            fresh: false,
        }
    }
}

impl MapSaving {
    /// What starts `request` once the user has said where the file goes.
    pub fn write(&self, request: Request) -> Write {
        let send = self.chosen.0.clone();
        Box::new(move |path| {
            let _ = send.send(Request { path, ..request });
        })
    }

    /// Starts a job whose place is chosen and takes over one that has ended.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(request) = self.chosen.1.try_recv() {
            // The menu offers nothing while there is a job.
            if self.job.is_none() {
                self.forget_note();
                self.stopped = false;
                self.job = Some(MapSave::start(request, ctx.clone()));
                ctx.request_repaint();
            }
        }
        let Some(saved) = self.job.as_mut().and_then(MapSave::done) else {
            return;
        };
        self.job = None;
        // Stopped by the user: no note, also where the file was done just before.
        if !self.stopped
            && let Some(note) = saved.transpose()
        {
            (self.note, self.fresh) = (Some(note), true);
        }
        ctx.request_repaint();
    }

    /// Whether there is a job, also one that is still ending: no other can begin.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// How far the job is, from 0 to 1, while there is one that the user has not stopped.
    pub fn share(&self) -> Option<f32> {
        let job = self.job.as_ref().filter(|_| !self.stopped)?;
        Some(job.share())
    }

    /// The seconds the job still takes, where it can tell them.
    pub fn left(&self) -> Option<f64> {
        self.job.as_ref().filter(|_| !self.stopped)?.left()
    }

    /// Whether a map would be lost if the program ended now.
    pub fn running(&self) -> bool {
        self.share().is_some()
    }

    /// Stops the job without waiting for it.
    pub fn stop(&mut self) {
        if let Some(job) = &self.job {
            job.cancel();
            self.stopped = true;
        }
    }

    /// Cancels and waits until nothing half done is left: before the program or its window ends,
    /// whose quick exit drops nothing.
    pub fn end(&mut self) {
        while self.chosen.1.try_recv().is_ok() {}
        self.job = None;
    }

    /// The file written by the last job, or why none was.
    pub fn note(&self) -> Option<&Result<PathBuf, String>> {
        self.note.as_ref()
    }

    /// The note, the first time it is asked for.
    pub fn take_fresh(&mut self) -> Option<&Result<PathBuf, String>> {
        std::mem::take(&mut self.fresh).then_some(())?;
        self.note.as_ref()
    }

    /// Takes the note away: something else is saved, or the world is left.
    pub fn forget_note(&mut self) {
        (self.note, self.fresh) = (None, false);
    }
}
