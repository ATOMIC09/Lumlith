//! The program's renders: the queue, how it is shown and what is done with its rows.

use std::path::Path;
use std::sync::{Arc, PoisonError};

use std::time::{Duration, Instant};

use eframe::egui;
use project::{
    Handover, OpenWorld, RenderId, RenderOrder, RenderQueue, RenderRow, RenderState, SceneFile,
    file_stem, numbered_name,
};

use crate::map_worker::SharedPacks;
use crate::open_file::{Shown, open_file, show, what_to_show};
use crate::queue_host::{CurrentPacks, Host};
use crate::queue_view::{Action, QueueView};

/// The queue and what the window knows about its rows.
pub struct Renders {
    queue: Arc<RenderQueue>,
    /// The packs the queue takes.
    packs: CurrentPacks,
    view: QueueView,
    /// A script runs: no other program is started.
    scripted: bool,
}

impl Renders {
    /// Starts the queue with the rows of the one before, if there was one; it sleeps while
    /// nothing waits.
    pub fn new(
        host: Host,
        gpu: gpu::Gpu,
        rows: Handover,
        view: QueueView,
        scripted: bool,
    ) -> Renders {
        Renders {
            packs: Arc::clone(&host.packs),
            queue: Arc::new(RenderQueue::resume(host, gpu, rows)),
            view,
            scripted,
        }
    }

    /// Has the renders still to come take these packs.
    pub fn set_packs(&self, packs: SharedPacks) {
        *self.packs.lock().unwrap_or_else(PoisonError::into_inner) = packs;
    }

    /// Ends the queue, whose thread is waited for no longer than `wait`, and gives its rows and
    /// how they were shown.
    pub fn hand_over(&mut self, wait: Duration) -> (Handover, QueueView) {
        let mut view = std::mem::take(&mut self.view);
        // They belong to the old window.
        view.forget_textures();
        (self.queue.hand_over(wait), view)
    }

    /// Says whether the window is in use.
    pub fn set_in_use(&self, in_use: bool) {
        self.queue.set_in_use(in_use);
    }

    /// Ends the queue as the program ends: see [`RenderQueue::close`].
    pub fn close(&self, until: Instant) {
        self.queue.close(until);
    }

    /// Whether a render is running or waiting.
    pub fn unfinished(&self) -> bool {
        self.queue.busy() || self.queue.rows().iter().any(|row| unfinished(&row.state))
    }

    /// Adds the view `scene`, with "Remove noise" as given, of `world`, named `world_name`, to be
    /// written into `folder`; the PNG is named after the scene's file, `scene_name`, else after
    /// the world. The render reads the world as it is held now, whatever happens to it meanwhile.
    /// Returns the queue, to give the row its picture later.
    pub fn add(
        &self,
        (scene, remove_noise): (SceneFile, bool),
        world_name: &str,
        scene_name: Option<&str>,
        folder: &Path,
        world: Arc<OpenWorld>,
    ) -> (RenderId, Arc<RenderQueue>) {
        let after = file_stem(scene_name.unwrap_or(world_name));
        let name = numbered_name(folder, &after, "png", &self.queue.names_taken(folder));
        let stem = name.strip_suffix(".png").unwrap_or(&name).to_string();
        let id = self.queue.add(RenderOrder {
            scene,
            name: world_name.to_string(),
            folder: folder.to_path_buf(),
            stem,
            remove_noise,
            picture: None,
            world: Some(world),
        });
        (id, Arc::clone(&self.queue))
    }

    /// The rows in `list`, and what a click on one of them does.
    pub fn ui(&mut self, ui: &mut egui::Ui, list: egui::Rect, drawn: &mut Vec<String>) {
        let rows = self.queue.rows();
        // Only the loading's share changes without a word from the queue.
        if rows
            .iter()
            .any(|r| matches!(r.state, RenderState::Loading(_)))
        {
            ui.ctx().request_repaint_after_secs(0.1);
        }
        let Some(action) = self.view.ui(ui, list, &rows, drawn) else {
            return;
        };
        match action {
            Action::Up(id) => self.queue.move_up(id),
            Action::Down(id) => self.queue.move_down(id),
            Action::Remove(id) => {
                self.queue.cancel(id);
                self.view.forget(id);
            }
            Action::Open(id) => self.open(id, &rows),
            Action::Reveal(id) => self.reveal(id, &rows),
        }
        ui.ctx().request_repaint();
    }

    /// Opens the picture of a finished render in the system's own program.
    fn open(&mut self, id: RenderId, rows: &[RenderRow]) {
        let Some(png) = finished(id, rows) else {
            return;
        };
        if self.scripted {
            use std::io::Write as _;
            let _ = writeln!(std::io::stdout(), "open {}", png.display());
        } else if let Err(e) = open_file(png) {
            self.view
                .failed(id, format!("The picture could not be opened. {e}"));
        }
    }

    /// Shows the file of a finished render in its folder, or the folder where it is gone.
    fn reveal(&mut self, id: RenderId, rows: &[RenderRow]) {
        let Some(png) = finished(id, rows) else {
            return;
        };
        let shown = what_to_show(png);
        let done = match &shown {
            Shown::Gone(e) => Err(e.to_string()),
            shown if self.scripted => {
                use std::io::Write as _;
                let _ = match shown {
                    Shown::Folder(folder) => {
                        writeln!(std::io::stdout(), "open {}", folder.display())
                    }
                    _ => writeln!(std::io::stdout(), "show {}", png.display()),
                };
                Ok(())
            }
            shown => show(shown).map_err(|e| e.to_string()),
        };
        if let Err(e) = done {
            self.view
                .failed(id, format!("The picture could not be opened. {e}"));
        }
    }

    /// The lines a script prints, one for each row.
    pub fn lines(&self) -> String {
        self.queue.rows().iter().map(line).collect()
    }
}

/// The picture of the row `id`, if its render is finished.
fn finished(id: RenderId, rows: &[RenderRow]) -> Option<&Path> {
    match &rows.iter().find(|r| r.id == id)?.state {
        RenderState::Done { png, .. } => Some(png),
        _ => None,
    }
}

/// Whether a render still has work to do.
fn unfinished(state: &RenderState) -> bool {
    !matches!(state, RenderState::Done { .. } | RenderState::Failed(_))
}

/// `render <id> <state> <done>/<samples> <path or ->`, after a line break.
fn line(row: &RenderRow) -> String {
    // The id shows its number only in its debug form, `RenderId(3)`.
    let id: String = format!("{:?}", row.id)
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let (state, done, path) = match &row.state {
        RenderState::Waiting => ("waiting", 0, None),
        RenderState::Loading(_) => ("loading", 0, None),
        RenderState::Rendering { done, .. } => ("rendering", *done, None),
        RenderState::Writing => ("writing", row.samples, None),
        RenderState::Done { png, .. } => ("done", row.samples, Some(png)),
        RenderState::Failed(_) => ("failed", 0, None),
    };
    let path = path.map_or("-".to_string(), |p| p.display().to_string());
    format!("\nrender {id} {state} {done}/{} {path}", row.samples)
}
