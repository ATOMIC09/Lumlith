//! The running render in place of the 3D picture: its picture so far, later the finished one,
//! and under it what can be done with it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{
    self, Align, Color32, ColorImage, CursorIcon, Rect, Sense, TextureHandle, TextureOptions, pos2,
    vec2,
};
use project::{Picture, RenderId, RenderRow, RenderState, SceneBox};
use world::Dimension;

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::queue_view::samples_text;
use crate::{text, theme};

/// What the view was opened over: the scene by its number, and the box.
pub type Over = (u64, Dimension, SceneBox);

/// Space between the parts of the plate, and around them.
const BETWEEN: f32 = 12.0;
const MARGIN: f32 = 8.0;
/// Height of the plate's buttons.
const BUTTON: f32 = 28.0;

/// What a click on the plate asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// End the render as it is.
    Finish,
    /// Show the file in the system's program.
    Open,
    /// Back to the 3D picture.
    Back,
}

/// The finished file as read: whole for the clipboard, small for the screen.
struct Full {
    whole: ColorImage,
    shown: Arc<Picture>,
}

/// The large view while it is open.
pub struct LargeView {
    /// The render shown.
    pub id: RenderId,
    over: Option<Over>,
    /// The newest picture of it.
    last: Option<Arc<Picture>>,
    /// The texture of the picture drawn last, with that picture.
    texture: Option<(Arc<Picture>, TextureHandle)>,
    /// The finished file, once it is asked for.
    reading: Option<Receiver<Option<Full>>>,
    full: Option<Full>,
    /// A copy waits for the finished file.
    copy_wanted: bool,
}

/// "about 38 s left" after `seconds` for `done` of `samples`; nothing before the first.
fn time_left(done: u32, samples: u32, seconds: f64) -> Option<String> {
    if done == 0 {
        return None;
    }
    let left = seconds * f64::from(samples.saturating_sub(done)) / f64::from(done);
    let left = left.round().max(1.0);
    let (number, unit) = if left < 60.0 {
        (left, "s")
    } else if left < 3600.0 {
        ((left / 60.0).round(), "min")
    } else {
        ((left / 3600.0).round(), "h")
    };
    Some(format!("about {number} {unit} left"))
}

/// The plate's words, the fullest first; a narrow view loses the time left, then the words.
fn words(state: &RenderState, samples: u32) -> Vec<String> {
    match state {
        RenderState::Rendering { done, seconds } => {
            let short = format!("{done} of {samples} samples");
            let long = time_left(*done, samples, *seconds).map(|left| format!("{short}, {left}"));
            long.into_iter().chain([short]).collect()
        }
        RenderState::Done { samples: has, .. } => {
            vec![format!("Done, {}", samples_text(*has, samples))]
        }
        _ => Vec::new(),
    }
}

/// The plate's buttons.
fn buttons(state: &RenderState) -> Vec<(&'static str, Asked)> {
    let mut all = Vec::new();
    match state {
        RenderState::Rendering { done, .. } if *done > 0 => all.push(("Finish now", Asked::Finish)),
        RenderState::Done { .. } => all.push(("Open", Asked::Open)),
        _ => {}
    }
    all.push(("Back to 3D", Asked::Back));
    all
}

/// Reads the finished PNG at `file`, scaled to `size` for the screen.
fn read(file: &Path, size: [u32; 2]) -> Option<Full> {
    let whole = image::open(file).ok()?.into_rgba8();
    let [width, height] = size.map(|n| n.max(1));
    let small = if width < whole.width() {
        image::imageops::thumbnail(&whole, width, height)
    } else {
        whole.clone()
    };
    let sides = [whole.width() as usize, whole.height() as usize];
    Some(Full {
        whole: ColorImage::from_rgba_unmultiplied(sides, &whole),
        shown: Arc::new(Picture {
            width: small.width(),
            height: small.height(),
            rgba: small.into_raw(),
        }),
    })
}

/// The colour image of a picture.
fn colour(picture: &Picture) -> ColorImage {
    let size = [picture.width as usize, picture.height as usize];
    ColorImage::from_rgba_unmultiplied(size, &picture.rgba)
}

impl LargeView {
    /// A view of the render `id`, not yet drawn.
    pub fn new(id: RenderId) -> LargeView {
        LargeView {
            id,
            over: None,
            last: None,
            texture: None,
            reading: None,
            full: None,
            copy_wanted: false,
        }
    }

    /// False once another scene or box than at the first call is on screen.
    pub fn still_over(&mut self, over: Over) -> bool {
        *self.over.get_or_insert(over) == over
    }

    /// Takes the newest picture there is: of the running render, else the row's small one.
    pub fn take(&mut self, large: Option<(RenderId, u32, Arc<Picture>)>, row: &RenderRow) {
        match large {
            Some((id, _, picture)) if id == self.id => self.last = Some(picture),
            // Until the first large picture, or where there is none, the small one.
            _ => {
                let small = self.last.as_ref().is_none_or(|p| p.width <= 224);
                if small && let Some(picture) = &row.picture {
                    self.last = Some(Arc::clone(picture));
                }
            }
        }
    }

    /// Reads a finished PNG, once, on a thread of its own; an EXR's last picture stays.
    pub fn read_file(&mut self, ctx: &egui::Context, file: &Path, size: [u32; 2]) {
        let png = file.extension().is_some_and(|e| e == "png");
        if png && self.full.is_none() && self.reading.is_none() {
            let (send, receive) = channel();
            let (ctx, file) = (ctx.clone(), PathBuf::from(file));
            std::thread::spawn(move || {
                let _ = send.send(read(&file, size));
                ctx.request_repaint();
            });
            self.reading = Some(receive);
        }
        if let Some(Ok(full)) = self.reading.as_ref().map(Receiver::try_recv) {
            self.full = full;
            // Kept when it failed, so that the file is not read again.
            if self.full.is_some() {
                self.reading = None;
            }
        }
    }

    /// Whether the file is being read.
    pub fn busy(&self) -> bool {
        self.reading.is_some() && self.full.is_none()
    }

    /// The picture to copy: the finished one whole, else the newest as it is; `None` while the
    /// file is being read, in which case the copy is remembered.
    pub fn copy(&mut self) -> Option<ColorImage> {
        if let Some(full) = &self.full {
            return Some(full.whole.clone());
        }
        if self.reading.is_some() {
            self.copy_wanted = true;
            return None;
        }
        self.last.as_deref().map(colour)
    }

    /// The finished picture for a copy that was waiting for it.
    pub fn waiting_copy(&mut self) -> Option<ColorImage> {
        if !self.copy_wanted {
            return None;
        }
        let whole = self.full.as_ref()?.whole.clone();
        self.copy_wanted = false;
        Some(whole)
    }

    /// Draws the picture in `rect`.
    pub fn paint(&mut self, ui: &egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        let shown = self.full.as_ref().map(|f| &f.shown).or(self.last.as_ref());
        let Some(picture) = shown.map(Arc::clone) else {
            return;
        };
        if !matches!(&self.texture, Some((of, _)) if Arc::ptr_eq(of, &picture)) {
            let options = TextureOptions::LINEAR;
            let texture = ui
                .ctx()
                .load_texture("large render", colour(&picture), options);
            self.texture = Some((picture, texture));
        }
        if let Some((_, texture)) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
        }
    }

    /// The plate at the bottom middle of `picture`, no wider than `area`; returns what was
    /// clicked.
    pub fn plate(
        ui: &mut egui::Ui,
        picture: Rect,
        area: Rect,
        row: &RenderRow,
        drawn: &mut Vec<String>,
    ) -> Option<Asked> {
        let painter = ui.painter().clone();
        let lay =
            |words: &str| painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
        let buttons: Vec<_> = buttons(&row.state)
            .into_iter()
            .map(|(word, asks)| {
                let galley = lay(word);
                let width = galley.size().x.ceil() + 20.0;
                (word, asks, galley, width)
            })
            .collect();
        let wide: f32 = buttons.iter().map(|b| b.3 + BETWEEN).sum::<f32>() - BETWEEN;
        let said = words(&row.state, row.samples)
            .into_iter()
            .map(|w| (lay(&w), w))
            .find(|(g, _)| g.size().x.ceil() + BETWEEN + wide + 2.0 * MARGIN <= area.width());
        let text_wide = said
            .as_ref()
            .map_or(0.0, |(g, _)| g.size().x.ceil() + BETWEEN);
        let size = vec2(text_wide + wide + 2.0 * MARGIN, BUTTON + 2.0 * MARGIN);
        let min = pos2(
            (picture.center().x - size.x / 2.0).max(area.left()),
            picture.bottom() - 12.0 - size.y,
        );
        let plate = Rect::from_min_size(min.round(), size);
        painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
        let middle = plate.center().y;
        let mut x = plate.left() + MARGIN;
        if let Some((galley, words)) = said {
            x += galley.size().x.ceil() + BETWEEN;
            let at = pos2(plate.left() + MARGIN, middle);
            text::galley(&painter, at, Align::Min, galley, theme::TEXT);
            drawn.push(words);
        }
        let mut clicked = None;
        for (word, asks, galley, width) in buttons {
            let rect = Rect::from_min_size(pos2(x, middle - BUTTON / 2.0), vec2(width, BUTTON));
            x += width + BETWEEN;
            let id = egui::Id::unique(("large button", word));
            let response = ui.interact(rect, id, Sense::click());
            focus::stop(ui.ctx(), Region::Status, id, rect);
            let fill = if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                theme::CHOSEN
            } else {
                theme::BUTTON
            };
            painter.rect_filled(rect, 3.0, fill);
            text::galley(&painter, rect.center(), Align::Center, galley, theme::TEXT);
            drawn.push(word.to_string());
            if response.clicked() {
                clicked = Some(asks);
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_time_left() {
        assert_eq!(time_left(0, 1024, 3.0), None);
        assert_eq!(time_left(32, 1024, 1.25).unwrap(), "about 39 s left");
        assert_eq!(time_left(10, 1000, 10.0).unwrap(), "about 17 min left");
        assert_eq!(time_left(1, 7200, 1.0).unwrap(), "about 2 h left");
        assert_eq!(time_left(1024, 1024, 9.0).unwrap(), "about 1 s left");
    }

    #[test]
    fn the_words_and_buttons_follow_the_state() {
        let running = |done| RenderState::Rendering {
            done,
            seconds: 1.25,
        };
        assert_eq!(
            words(&running(32), 1024),
            ["32 of 1024 samples, about 39 s left", "32 of 1024 samples"]
        );
        assert_eq!(words(&running(0), 1024), ["0 of 1024 samples"]);
        let asks = |state: &RenderState| -> Vec<Asked> {
            buttons(state).into_iter().map(|b| b.1).collect()
        };
        assert_eq!(asks(&running(0)), [Asked::Back]);
        assert_eq!(asks(&running(1)), [Asked::Finish, Asked::Back]);
        let done = |samples| RenderState::Done {
            file: "a.png".into(),
            samples,
            seconds: 1.0,
            longest_gpu_ms: None,
        };
        assert_eq!(words(&done(1024), 1024), ["Done, 1024 samples"]);
        assert_eq!(words(&done(612), 1024), ["Done, 612 of 1024 samples"]);
        assert_eq!(asks(&done(612)), [Asked::Open, Asked::Back]);
    }
}
