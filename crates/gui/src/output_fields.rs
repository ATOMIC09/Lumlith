//! The resolution and samples in the preview's column, and how long a render will take.

use eframe::egui::{self, Align, Rect, pos2, vec2};

use crate::box_settings::BoxSettings;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::{number_field, switch, text, theme};

/// The least and most pixels of a side of the picture.
const SIDES: (u64, u64) = (16, 8192);
/// The most pixels of the picture: one GPU buffer holds that many.
const MOST_PIXELS: u64 = 11_184_810;
/// The most samples.
const MOST_SAMPLES: u64 = 65536;
/// Width of a field.
const FIELD: f32 = 72.0;
/// From the left edge to the fields, past the labels.
pub const LABEL: f32 = 80.0;

/// Which number a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Width,
    Height,
    Samples,
}

/// The field while it is edited.
struct Edit {
    which: Which,
    text: String,
    /// The size shown when editing began.
    size: [u32; 2],
    /// Not yet shown.
    fresh: bool,
}

/// The width of a 360 degree picture for a side typed: twice the height, which is even.
fn round_width(which: Which, typed: u64) -> u32 {
    let height = if which == Which::Width {
        typed / 2
    } else {
        typed
    };
    let most = (MOST_PIXELS / 2).isqrt().min(SIDES.1 / 2);
    (height.clamp(SIDES.0, most) as u32 & !1) * 2
}

/// The size on screen after a change of the settings, `size` being the one before.
fn size_now(settings: &BoxSettings, size: [u32; 2]) -> [u32; 2] {
    if settings.panorama {
        settings.round_size()
    } else {
        settings.size.unwrap_or(size)
    }
}

/// The state of the three fields.
#[derive(Default)]
pub struct OutputFields {
    edit: Option<Edit>,
}

/// Takes a typed number into the settings; anything that is no number changes nothing.
fn take(settings: &mut BoxSettings, which: Which, text: &str, size: [u32; 2]) {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return;
    }
    // Only a number too long for the type fails here.
    let typed = text.parse::<u64>().unwrap_or(u64::MAX);
    if settings.panorama && which != Which::Samples {
        settings.round_width = Some(round_width(which, typed));
        return;
    }
    // A side that makes too many pixels is lowered to what the other allows.
    let side = |other: u32| {
        let most = MOST_PIXELS / u64::from(other.max(1));
        typed.clamp(SIDES.0, SIDES.1).min(most) as u32
    };
    match which {
        Which::Width => settings.size = Some([side(size[1]), size[1]]),
        Which::Height => settings.size = Some([size[0], side(size[0])]),
        Which::Samples => settings.samples = Some(typed.clamp(1, MOST_SAMPLES) as u32),
    }
}

impl OutputFields {
    /// Whether a field is being edited.
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Ends editing and keeps what was typed.
    pub fn finish(&mut self, settings: &mut BoxSettings) {
        if let Some(edit) = self.edit.take() {
            take(settings, edit.which, &edit.text, edit.size);
        }
    }

    /// The two rows from `top` down, with fields `high` and `gap` between the rows, for the
    /// picture's `size` and `samples`, the latter dimmed if `no_samples`; returns their lower
    /// edge.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        [left, top]: [f32; 2],
        [high, gap]: [f32; 2],
        settings: &mut BoxSettings,
        size: [u32; 2],
        samples: u32,
        no_samples: bool,
        drawn: &mut Vec<String>,
    ) -> f32 {
        if no_samples
            && self
                .edit
                .as_ref()
                .is_some_and(|e| e.which == Which::Samples)
        {
            self.finish(settings);
        }
        let second = top + high + gap;
        let field = |x, y| Rect::from_min_size(pos2(x, y), vec2(FIELD, high));
        let width = field(left + LABEL, top);
        let height = field(width.right() + 24.0, top);
        let count = field(left + LABEL, second);
        // What has no meaning without samples is painted through a disabled part.
        let part = switch::dimmed(ui, count, !no_samples);
        let painter = ui.painter();
        for (label, rect) in [("Resolution", width), ("Samples", count)] {
            text::line(
                if rect == count {
                    part.painter()
                } else {
                    painter
                },
                pos2(left, rect.center().y),
                Align::Min,
                label,
                regular(14.0),
                theme::QUIET,
            );
            drawn.push(label.to_string());
        }
        text::line(
            painter,
            pos2((width.right() + height.left()) / 2.0, width.center().y),
            Align::Center,
            "x",
            regular(14.0),
            theme::QUIET,
        );
        let mut fields = [
            (Which::Width, width, size[0]),
            (Which::Height, height, size[1]),
            (Which::Samples, count, samples),
        ];
        // The edited one first, so that it is done with before a click opens another.
        let edited = self.edit.as_ref().map(|e| e.which);
        fields.sort_by_key(|f| Some(f.0) != edited);
        let mut size = size;
        for (which, rect, value) in fields {
            if which == Which::Samples && no_samples {
                number_field::frame(part.painter(), rect);
                let middle = rect.center();
                let number = value.to_string();
                let font = semibold(14.0);
                text::line(
                    part.painter(),
                    middle,
                    Align::Center,
                    &number,
                    font,
                    theme::TEXT,
                );
                drawn.push(number);
                continue;
            }
            number_field::frame(ui.painter(), rect);
            let name = match which {
                Which::Width => "width",
                Which::Height => "height",
                Which::Samples => "samples",
            };
            match self.edit.as_mut().filter(|e| e.which == which) {
                Some(edit) => {
                    let id = egui::Id::unique(("output edit", name));
                    let shown = egui::Id::unique(("output field", name));
                    focus::stop(ui.ctx(), Region::Side, id, rect);
                    let step = focus::arrows(ui, id, focus::UPWARD);
                    if step.0 != 0 {
                        let from = edit.text.parse().unwrap_or(value as i32);
                        edit.text = arrowed(from, step).to_string();
                    }
                    let fresh = std::mem::take(&mut edit.fresh);
                    let ids = [id, shown];
                    let ended = number_field::edited(ui, ids, rect, &mut edit.text, fresh, drawn);
                    // Digits only; six of them are past every limit.
                    let typed = edit.text.len();
                    edit.text.retain(|c| c.is_ascii_digit());
                    edit.text.truncate(6);
                    if edit.text.len() != typed {
                        ui.ctx().request_repaint();
                    }
                    if let Some(escaped) = ended {
                        if escaped {
                            self.edit = None;
                        } else {
                            self.finish(settings);
                            size = size_now(settings, size);
                        }
                        ui.ctx().request_repaint();
                    }
                }
                None => {
                    let id = egui::Id::unique(("output field", name));
                    focus::stop(ui.ctx(), Region::Side, id, rect);
                    // The other side may have changed a moment ago.
                    let mut value = match which {
                        Which::Width => size[0],
                        Which::Height => size[1],
                        Which::Samples => value,
                    };
                    let step = focus::arrows(ui, id, focus::UPWARD);
                    if step.0 != 0 {
                        // By as much as keeps both sides of the 360 picture even.
                        let by = match which {
                            Which::Width if settings.panorama => 4,
                            Which::Height if settings.panorama => 2,
                            _ => 1,
                        };
                        let typed = arrowed(value as i32, (step.0 * by, step.1)).to_string();
                        take(settings, which, &typed, size);
                        size = size_now(settings, size);
                        value = match which {
                            Which::Width => size[0],
                            Which::Height => size[1],
                            Which::Samples => settings.samples.unwrap_or(value),
                        };
                        ui.ctx().request_repaint();
                    }
                    if number_field::shown(ui, id, rect, value.to_string(), drawn) {
                        self.finish(settings);
                        size = size_now(settings, size);
                        self.edit = Some(Edit {
                            which,
                            text: value.to_string(),
                            size,
                            fresh: true,
                        });
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        count.bottom()
    }
}

/// The number after arrow presses; the field's own limits come after.
fn arrowed(value: i32, step: (i32, bool)) -> i32 {
    focus::stepped(value, step, [1, 10], (0, 999_999))
}

/// How long a render of `size` with `samples` takes at `rate` samples of a pixel per second.
pub fn estimate(rate: f64, size: [u32; 2], samples: u32) -> String {
    let work = f64::from(size[0]) * f64::from(size[1]) * f64::from(samples);
    let seconds = (work / rate).round().max(1.0);
    let (number, unit) = if seconds < 60.0 {
        (seconds, "s")
    } else if seconds < 3600.0 {
        ((seconds / 60.0).round(), "min")
    } else {
        ((seconds / 3600.0).round(), "h")
    };
    format!("About {number} {unit} to render")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(which: Which, text: &str, size: [u32; 2]) -> (Option<[u32; 2]>, Option<u32>) {
        let mut settings = BoxSettings::default();
        take(&mut settings, which, text, size);
        (settings.size, settings.samples)
    }

    #[test]
    fn sides_keep_their_limits() {
        let size = [1920, 1080];
        let width = |text| typed(Which::Width, text, size).0;
        assert_eq!(width("800"), Some([800, 1080]));
        assert_eq!(width("1"), Some([16, 1080]));
        assert_eq!(width("99999999999999999999999"), Some([8192, 1080]));
        assert_eq!(width(""), None);
        assert_eq!(width("8a"), None);
        // At most 11,184,810 pixels: the typed side gives way.
        assert_eq!(
            typed(Which::Height, "8192", [8192, 1080]).0,
            Some([8192, 1365])
        );
        assert_eq!(
            typed(Which::Width, "8192", [1920, 8192]).0,
            Some([1365, 8192])
        );
    }

    #[test]
    fn in_the_360_picture_one_side_sets_the_other() {
        let mut settings = BoxSettings {
            panorama: true,
            size: Some([800, 600]),
            ..BoxSettings::default()
        };
        assert_eq!(settings.round_size(), [4096, 2048]);
        let mut typed = |which, text| {
            take(&mut settings, which, text, [4096, 2048]);
            assert_eq!(settings.size, Some([800, 600]), "the flat size stays");
            settings.round_size()
        };
        assert_eq!(typed(Which::Width, "2000"), [2000, 1000]);
        assert_eq!(typed(Which::Width, "2003"), [2000, 1000]);
        assert_eq!(typed(Which::Height, "501"), [1000, 500]);
        assert_eq!(typed(Which::Width, "1"), [32, 16]);
        assert_eq!(typed(Which::Width, "99999"), [4728, 2364]);
    }

    #[test]
    fn samples_keep_their_limits() {
        let samples = |text| typed(Which::Samples, text, [16, 16]).1;
        assert_eq!(samples("0"), Some(1));
        assert_eq!(samples("64"), Some(64));
        assert_eq!(samples("100000"), Some(65536));
    }

    #[test]
    fn says_how_long_it_takes() {
        let at = |samples| estimate(1000.0, [10, 100], samples);
        assert_eq!(at(1), "About 1 s to render");
        assert_eq!(at(8), "About 8 s to render");
        assert_eq!(at(180), "About 3 min to render");
        assert_eq!(at(7200), "About 2 h to render");
    }
}
