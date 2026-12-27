//! The stage, progress and cancel flag of a running job, shared between threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// What a job is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Reading the world into a scene.
    World,
    /// Loading the textures.
    Textures,
    /// Working out the column tints.
    Tints,
    /// Rendering the image.
    Rendering,
    /// Writing the output files.
    Writing,
    /// Loading the regions of a map; on the CPU they are drawn as they are loaded.
    Regions,
    /// Drawing the loaded map.
    Drawing,
}

const STAGES: [Stage; 7] = [
    Stage::World,
    Stage::Textures,
    Stage::Tints,
    Stage::Rendering,
    Stage::Writing,
    Stage::Regions,
    Stage::Drawing,
];

/// Where the parts of loading a box end in [`JobState::share`], in millionths, weighted by their
/// times on boxes of 512 and 1024 blocks. What is left after `LOADED` is packing and uploading.
const WORLD_END: u32 = 730_000;
const TEXTURES_END: u32 = 760_000;
const LOADED: u32 = 870_000;
const WHOLE: u32 = 1_000_000;

/// Called after the state changed, on the thread that changed it.
type Listener = Box<dyn Fn(&JobState) + Send + Sync>;

/// The listener of a state, if it has one.
#[derive(Default)]
struct OnChange(Option<Listener>);

impl std::fmt::Debug for OnChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "listened" } else { "none" })
    }
}

/// The state of one job: the job sets it, any thread reads it and may cancel.
#[derive(Debug, Default)]
pub struct JobState {
    stage: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
    share: AtomicU32,
    cancel: AtomicBool,
    finish: AtomicBool,
    on_change: OnChange,
    /// Set from outside while a window on the same device is in use.
    in_use: Arc<AtomicBool>,
}

impl JobState {
    /// A state that calls `listener` after each new stage and progress report, and reads from
    /// `in_use` whether a window is in use.
    pub fn listened(
        in_use: Arc<AtomicBool>,
        listener: impl Fn(&JobState) + Send + Sync + 'static,
    ) -> JobState {
        JobState {
            on_change: OnChange(Some(Box::new(listener))),
            in_use,
            ..JobState::default()
        }
    }

    /// Whether a window on the same device is in use.
    pub(crate) fn in_use(&self) -> &AtomicBool {
        &self.in_use
    }

    fn changed(&self) {
        if let Some(listener) = &self.on_change.0 {
            listener(self);
        }
    }

    /// The current stage.
    pub fn stage(&self) -> Stage {
        STAGES[usize::from(self.stage.load(Ordering::Relaxed))]
    }

    /// `(done, total)` of the current stage; both 0 where a stage does not count. The unit
    /// differs from stage to stage.
    pub fn progress(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// How far loading a box and starting its render is, from 0 to 1, rising only: world,
    /// textures and tints, then packing and upload (which do not move it), and 1 once the render
    /// counts. For one load per state.
    pub fn share(&self) -> f32 {
        self.share.load(Ordering::Relaxed) as f32 / WHOLE as f32
    }

    /// Asks the job to stop. It stays asked.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Asks a render to end at its next whole pass, with what it has.
    pub(crate) fn ask_finish(&self) {
        self.finish.store(true, Ordering::Relaxed);
    }

    /// Whether [`JobState::ask_finish`] was called.
    pub(crate) fn finish_asked(&self) -> bool {
        self.finish.load(Ordering::Relaxed)
    }

    /// Starts a stage with done and total at 0.
    pub(crate) fn set_stage(&self, stage: Stage) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
        self.stage.store(stage as u8, Ordering::Relaxed);
        match stage {
            Stage::Textures => self.raise(WORLD_END),
            Stage::Tints => self.raise(TEXTURES_END),
            _ => {}
        }
        self.changed();
    }

    /// Says that the box is loaded.
    pub(crate) fn set_loaded(&self) {
        self.raise(LOADED);
    }

    fn raise(&self, share: u32) {
        self.share.fetch_max(share, Ordering::Relaxed);
    }
}

impl trace::Watch for JobState {
    fn progress(&self, done: u64, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        // Reports may arrive out of order.
        self.done.fetch_max(done, Ordering::Relaxed);
        let part = |from: u32, to: u32| {
            let width = u64::from(to - from);
            from + (done.min(total) * width / total.max(1)) as u32
        };
        match self.stage() {
            Stage::World => self.raise(part(0, WORLD_END)),
            Stage::Tints => self.raise(part(TEXTURES_END, LOADED)),
            Stage::Rendering if done > 0 => self.raise(WHOLE),
            _ => {}
        }
        self.changed();
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use trace::Watch;

    use super::*;

    #[test]
    fn the_share_of_a_load_only_rises() {
        let state = JobState::default();
        assert_eq!(state.share(), 0.0);
        state.set_stage(Stage::World);
        Watch::progress(&state, 1, 2);
        assert_eq!(state.share(), 0.365);
        Watch::progress(&state, 2, 2);
        state.set_stage(Stage::Textures);
        assert_eq!(state.share(), 0.73);
        state.set_stage(Stage::Tints);
        Watch::progress(&state, 0, 10);
        assert_eq!(state.share(), 0.76);
        state.set_loaded();
        state.set_stage(Stage::Rendering);
        Watch::progress(&state, 0, 10);
        assert_eq!(state.share(), 0.87);
        Watch::progress(&state, 1, 10);
        assert_eq!(state.share(), 1.0);
    }

    #[test]
    fn a_new_stage_resets_progress_and_keeps_the_cancel() {
        let state = JobState::default();
        assert_eq!(state.stage(), Stage::World);
        assert_eq!(state.progress(), (0, 0));
        assert!(!state.cancelled());
        state.set_stage(Stage::Rendering);
        Watch::progress(&state, 7, 10);
        Watch::progress(&state, 5, 10);
        assert_eq!(state.progress(), (7, 10));
        state.cancel();
        state.set_stage(Stage::Writing);
        assert_eq!(state.stage(), Stage::Writing);
        assert_eq!(state.progress(), (0, 0));
        assert!(state.cancelled());
    }
}
