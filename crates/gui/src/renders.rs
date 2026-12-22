//! The program's renders: the queue, how it is shown and what is done with its rows.

use std::path::Path;
use std::sync::Arc;

use eframe::egui;
use project::{
    RenderId, RenderOrder, RenderQueue, RenderRow, RenderState, SceneFile, scene_file_name,
};

use crate::dates::file_time_now;
use crate::map_worker::SharedPacks;
use crate::open_file::open_file;
use crate::opening::Opener;
use crate::queue_host::Host;
use crate::queue_view::{Action, QueueView};

/// The queue and what the window knows about its rows.
pub struct Renders {
    queue: Arc<RenderQueue>,
    view: QueueView,
    /// A script runs: no other program is started.
    scripted: bool,
}

impl Renders {
    /// Starts the queue, which sleeps until a render is added.
    pub fn new(
        opener: Arc<Opener>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
        scripted: bool,
    ) -> Renders {
        let host = Host { opener, packs, ctx };
        Renders {
            queue: Arc::new(RenderQueue::start(host, gpu)),
            view: QueueView::default(),
            scripted,
        }
    }

    /// Says whether the window is in use.
    pub fn set_in_use(&self, _in_use: bool) {
        // The queue has no use for it yet.
    }

    /// Whether a render is running or waiting.
    pub fn unfinished(&self) -> bool {
        self.queue.busy() || self.queue.rows().iter().any(|row| unfinished(&row.state))
    }

    /// Adds the view `scene` of the world named `world_name`, to be written into `folder`;
    /// returns the queue, to give the row its picture later.
    pub fn add(
        &self,
        scene: SceneFile,
        world_name: &str,
        folder: &Path,
    ) -> (RenderId, Arc<RenderQueue>) {
        let name = scene_file_name(world_name, &file_time_now());
        let stem = name.strip_suffix(".json").unwrap_or(&name).to_string();
        let id = self.queue.add(RenderOrder {
            scene,
            name: world_name.to_string(),
            folder: folder.to_path_buf(),
            stem,
            picture: None,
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
        }
        ui.ctx().request_repaint();
    }

    /// Opens the picture of a finished render in the system's own program.
    fn open(&mut self, id: RenderId, rows: &[RenderRow]) {
        let Some(RenderState::Done { png, .. }) =
            rows.iter().find(|r| r.id == id).map(|r| &r.state)
        else {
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

    /// The lines a script prints, one for each row.
    pub fn lines(&self) -> String {
        self.queue.rows().iter().map(line).collect()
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
