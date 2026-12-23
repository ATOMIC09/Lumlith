//! The accent line under the top bar while parts in view are still missing.

use eframe::egui::{self, Rect, vec2};

use super::places::share;
use crate::{pixels, theme};

/// Seconds parts may be missing before the progress line shows.
const PROGRESS_AFTER: f64 = 0.3;

/// How far the missing parts of the view have come.
#[derive(Default)]
pub struct Progress {
    /// The regions still missing, as last told.
    pub missing: Option<usize>,
    peak: usize,
    since: Option<f64>,
}

impl Progress {
    /// Forgets what was missing.
    pub fn reset(&mut self) {
        *self = Progress::default();
    }

    /// Whether the view has been incomplete for a while.
    pub fn loading(&self) -> bool {
        self.since.is_some()
    }

    /// Draws the line under `bar` while the view is not `complete`.
    pub fn show(&mut self, ui: &egui::Ui, bar: Rect, complete: bool, now: f64) {
        if complete {
            self.reset();
            return;
        }
        let since = *self.since.get_or_insert(now);
        self.peak = self.peak.max(self.missing.unwrap_or(0));
        if now - since > PROGRESS_AFTER {
            let ppp = ui.ctx().pixels_per_point();
            let width = bar.width() * share(self.missing, self.peak);
            let high = pixels::width(ppp, theme::PROGRESS_HEIGHT);
            let line = Rect::from_min_size(bar.left_bottom() - vec2(0.0, high), vec2(width, high));
            ui.painter().rect_filled(line, 0.0, theme::ACCENT);
        } else {
            ui.ctx()
                .request_repaint_after_secs((PROGRESS_AFTER - (now - since)) as f32 + 0.01);
        }
    }
}
