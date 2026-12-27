//! The program's renders: the queue, how it is shown and what is done with its rows.

use std::path::Path;
use std::sync::{Arc, PoisonError};

use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, Rect};
use project::{
    Handover, OpenWorld, RenderFile, RenderId, RenderOrder, RenderQueue, RenderRow, RenderState,
    SceneFile, Watching, file_stem, render_stem,
};

use crate::copy_picture;
use crate::large_view::{Asked, LargeView, Over};
use crate::map_worker::SharedPacks;
use crate::open_file::{Shown, open_file, show, what_to_show};
use crate::queue_host::{CurrentPacks, Host};
use crate::queue_view::{Action, QueueView};
use crate::save_picture::Take;

/// The queue and what the window knows about its rows.
pub struct Renders {
    queue: Arc<RenderQueue>,
    /// The packs the queue takes.
    packs: CurrentPacks,
    view: QueueView,
    /// A script runs: no other program is started.
    scripted: bool,
    /// The running render shown in place of the 3D picture.
    large: Option<LargeView>,
    /// The size in pixels the large view was drawn at in this frame.
    large_drawn: Option<[u32; 2]>,
    /// The running row was drawn in this frame.
    row_seen: bool,
    /// What the queue was last asked to show.
    watched: Watching,
}

/// What the queue is to show: a large picture while the large view shows a render under way,
/// else the small one while its row is on screen.
fn watching(large: Option<[u32; 2]>, row_seen: bool) -> Watching {
    match large {
        Some(size) => Watching::Large(size),
        None if row_seen => Watching::Small,
        None => Watching::None,
    }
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
            large: None,
            large_drawn: None,
            row_seen: false,
            watched: Watching::None,
        }
    }

    /// Whether a script runs.
    pub fn scripted(&self) -> bool {
        self.scripted
    }

    /// Whether the large view is open.
    pub fn large_open(&self) -> bool {
        self.large.is_some()
    }

    /// Goes back to the 3D picture; false if it was not open.
    pub fn close_large(&mut self) -> bool {
        self.large.take().is_some()
    }

    /// Whether the large view waits for the finished file.
    pub fn large_busy(&self) -> bool {
        self.large.as_ref().is_some_and(LargeView::busy)
    }

    /// Width and height of the render shown large.
    pub fn large_size(&self) -> Option<[u32; 2]> {
        let id = self.large.as_ref()?.id;
        let rows = self.queue.rows();
        Some(rows.iter().find(|r| r.id == id).map_or([16, 9], |r| r.size))
    }

    /// Copies the large view's picture; true if it went to the clipboard now.
    pub fn copy_large(&mut self, ctx: &egui::Context) -> bool {
        let image = self.large.as_mut().and_then(LargeView::copy);
        self.copy(ctx, image)
    }

    /// Hands the large view's picture to `take`, once its finished file is read.
    pub fn large_pixels(&mut self, take: Take) {
        if let Some(large) = &mut self.large {
            large.want_pixels(take);
        }
    }

    fn copy(&self, ctx: &egui::Context, image: Option<ColorImage>) -> bool {
        let Some(image) = image else {
            return false;
        };
        copy_picture::copy(ctx, image, self.scripted);
        true
    }

    /// Draws the large view in `picture`, within `area`, over the scene and box `over`;
    /// returns whether a copy that was waiting went to the clipboard, or `None` once it has
    /// closed. `size` is the picture's in pixels.
    pub fn large_ui(
        &mut self,
        ui: &mut egui::Ui,
        (picture, size): (Rect, [u32; 2]),
        area: Rect,
        over: Over,
        drawn: &mut Vec<String>,
    ) -> Option<bool> {
        let rows = self.queue.rows();
        let large = self.large.as_mut()?;
        let row = rows.iter().find(|r| r.id == large.id);
        let row = row.filter(|r| !matches!(r.state, RenderState::Failed(_)));
        let (true, Some(row)) = (large.still_over(over), row) else {
            self.large = None;
            return None;
        };
        large.take(self.queue.large_picture(), row);
        if let RenderState::Done { file, .. } = &row.state {
            large.read_file(ui.ctx(), file, size);
        } else {
            self.large_drawn = Some(size);
        }
        large.give_pixels();
        large.paint(ui, picture);
        let asked = LargeView::plate(ui, picture, area, row, drawn);
        let waited = large.waiting_copy();
        let copied = self.copy(ui.ctx(), waited);
        match asked {
            Some(Asked::Finish) => self.queue.finish(row.id),
            Some(Asked::Open) => self.open(row.id, &rows),
            Some(Asked::Back) => self.large = None,
            None => return Some(copied),
        }
        ui.ctx().request_repaint();
        Some(copied)
    }

    /// Ends a frame: the large view is closed if it was not drawn, and the queue is told what
    /// is on screen.
    pub fn end_frame(&mut self, large_shown: bool) {
        if !large_shown {
            self.large = None;
        }
        let want = watching(
            self.large_drawn.take().filter(|_| self.large.is_some()),
            std::mem::take(&mut self.row_seen),
        );
        if want != self.watched {
            self.queue.watch(want);
            self.watched = want;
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
        (scene, remove_noise, file): (SceneFile, bool, RenderFile),
        world_name: &str,
        scene_name: Option<&str>,
        folder: &Path,
        world: Arc<OpenWorld>,
    ) -> (RenderId, Arc<RenderQueue>) {
        let after = file_stem(scene_name.unwrap_or(world_name));
        let stem = render_stem(folder, &after, &self.queue.names_taken(folder));
        let id = self.queue.add(RenderOrder {
            scene,
            name: world_name.to_string(),
            folder: folder.to_path_buf(),
            stem,
            remove_noise,
            file,
            picture: None,
            world: Some(world),
        });
        (id, Arc::clone(&self.queue))
    }

    /// The rows in `list`, and what a click on one of them does.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        list: egui::Rect,
        compact: bool,
        drawn: &mut Vec<String>,
    ) {
        let rows = self.queue.rows();
        // Only the loading's share changes without a word from the queue.
        if rows
            .iter()
            .any(|r| matches!(r.state, RenderState::Loading(_)))
        {
            ui.ctx().request_repaint_after_secs(0.1);
        }
        let large = self.large.as_ref().map(|large| large.id);
        let action = self.view.ui(ui, list, &rows, large, compact, drawn);
        self.row_seen = self.view.running_seen();
        let Some(action) = action else {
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
            Action::Show(id) => self.large = Some(LargeView::new(id)),
            Action::Finish(id) => self.queue.finish(id),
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
        RenderState::Done { file, .. } => Some(file),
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
        RenderState::Done { file, samples, .. } => ("done", *samples, Some(file)),
        RenderState::Failed(_) => ("failed", 0, None),
    };
    let path = path.map_or("-".to_string(), |p| p.display().to_string());
    format!("\nrender {id} {state} {done}/{} {path}", row.samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_watched_follows_what_is_on_screen() {
        assert_eq!(watching(None, false), Watching::None);
        assert_eq!(watching(None, true), Watching::Small);
        assert_eq!(
            watching(Some([640, 360]), false),
            Watching::Large([640, 360])
        );
        assert_eq!(
            watching(Some([640, 360]), true),
            Watching::Large([640, 360])
        );
    }
}
