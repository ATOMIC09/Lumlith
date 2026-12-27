//! The row of words that chooses how a scene is lit, its "look".

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};
use project::{IsoLook, SceneMode};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::{text, theme};

/// How a scene is lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// The quick light: without noise, done in one go.
    Preview,
    /// The game's own light.
    Fancy,
    /// Path traced light.
    #[default]
    PathTracing,
    /// Path traced light with another sky, light, water and mood.
    Vibrant,
}

/// The looks of the 3D view and their words, from the left.
pub const BOX_LOOKS: [(Look, &str); 4] = [
    (Look::Preview, "Preview"),
    (Look::Fancy, "Fancy"),
    (Look::PathTracing, "Path tracing"),
    (Look::Vibrant, "Vibrant"),
];

/// The looks of the isometric view. "Vibrant" is not drawn there: its word would come last here,
/// with an [`IsoLook`] of its own.
pub const ISO_LOOKS: [(Look, &str); 3] = [
    (Look::Preview, "Preview"),
    (Look::Fancy, "Fancy"),
    (Look::PathTracing, "Path tracing"),
];

impl Look {
    /// Whether the look is path traced: it takes samples, their noise can be removed, and it
    /// draws sunbeams.
    pub fn traced(self) -> bool {
        matches!(self, Look::PathTracing | Look::Vibrant)
    }

    /// The look of a scene file's mode; albedo, which the window does not open, has the usual
    /// one.
    pub fn of(mode: SceneMode) -> Look {
        match mode {
            SceneMode::Preview => Look::Preview,
            SceneMode::Fancy => Look::Fancy,
            SceneMode::Path | SceneMode::Albedo => Look::PathTracing,
            SceneMode::Vibrant => Look::Vibrant,
        }
    }

    /// The mode a scene file says for it.
    pub fn mode(self) -> SceneMode {
        match self {
            Look::Preview => SceneMode::Preview,
            Look::Fancy => SceneMode::Fancy,
            Look::PathTracing => SceneMode::Path,
            Look::Vibrant => SceneMode::Vibrant,
        }
    }

    /// The look the settings file says for the isometric view.
    pub fn of_iso(look: IsoLook) -> Look {
        match look {
            IsoLook::Preview => Look::Preview,
            IsoLook::Fancy => Look::Fancy,
            IsoLook::Path => Look::PathTracing,
        }
    }

    /// What the settings file says for it in the isometric view.
    pub fn iso(self) -> IsoLook {
        match self {
            Look::Preview => IsoLook::Preview,
            Look::Fancy => IsoLook::Fancy,
            // The isometric view has no such look.
            Look::PathTracing | Look::Vibrant => IsoLook::Path,
        }
    }
}

/// Where it is kept, for this run of the program, how the isometric view is lit.
fn iso_id() -> egui::Id {
    egui::Id::unique("isometric look")
}

/// How the isometric view is lit; the quick light until the user asks for another.
pub fn iso_look(ctx: &egui::Context) -> Look {
    ctx.data(|d| d.get_temp(iso_id())).unwrap_or(Look::Preview)
}

/// Lights the isometric view so, in every world.
pub fn set_iso_look(ctx: &egui::Context, look: Look) {
    ctx.data_mut(|d| d.insert_temp(iso_id(), look));
}

/// What the row tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// Another look than the chosen one was asked for.
    pub clicked: Option<Look>,
    /// The word under the pointer.
    pub hovered: Option<Look>,
    /// The word the keyboard is on.
    pub focused: Option<Look>,
}

/// Draws the words of `looks` in `rect` with `chosen` marked; a click or an arrow asks for
/// another.
pub fn ui(
    ui: &mut egui::Ui,
    rect: Rect,
    looks: &[(Look, &str)],
    chosen: Look,
    drawn: &mut Vec<String>,
) -> Told {
    ui.painter().rect_filled(rect, 3.0, theme::BACKGROUND);
    let inner = rect.shrink(3.0);
    let widths: Vec<f32> = looks
        .iter()
        .map(|&(_, word)| {
            let galley = ui
                .painter()
                .layout_no_wrap(word.to_string(), semibold(14.0), theme::TEXT);
            galley.size().x
        })
        .collect();
    // Equal parts where every word fits one; else the same room around each word.
    let count = looks.len() as f32;
    let even = inner.width() / count;
    let around = (inner.width() - widths.iter().sum::<f32>()) / count;
    let equal = widths.iter().all(|w| w + 8.0 <= even);
    let id = |i: usize| egui::Id::unique(("look", i));
    let mut told = Told::default();
    let mut x = inner.left();
    for (i, &(look, word)) in looks.iter().enumerate() {
        let width = if equal { even } else { widths[i] + around };
        let segment = Rect::from_min_size(pos2(x, inner.top()), vec2(width, inner.height()));
        x += width;
        let response = ui.interact(segment, id(i), Sense::click());
        // A dimmed one is not in the order of Tab, and has no pointing hand.
        if ui.is_enabled() {
            focus::stop(ui.ctx(), Region::Side, response.id, segment);
        }
        let step = focus::arrows(ui, response.id, focus::ACROSS);
        let last = looks.len() as i32 - 1;
        let to = focus::stepped(i as i32, step, [1, 1], (0, last)) as usize;
        if to != i {
            ui.memory_mut(|m| m.request_focus(id(to)));
            told.clicked = Some(looks[to].0);
        }
        if ui.memory(|m| m.has_focus(id(i))) && focus::by_keys(ui.ctx()) {
            told.focused = Some(look);
        }
        if response.hovered() {
            told.hovered = Some(look);
            if look != chosen && ui.is_enabled() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        if response.clicked() {
            told.clicked = Some(look);
        }
        let font = if look == chosen {
            ui.painter().rect_filled(segment, 2.0, theme::CHOSEN);
            semibold(14.0)
        } else {
            regular(14.0)
        };
        text::line(
            ui.painter(),
            segment.center(),
            Align::Center,
            word,
            font,
            theme::TEXT,
        );
        drawn.push(word.to_string());
    }
    told.clicked = told.clicked.filter(|&look| look != chosen);
    told
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    use super::*;

    #[test]
    fn says_the_word_under_the_pointer_and_the_one_clicked() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(280.0, 36.0));
        let frame = |events| {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            let mut told = Told::default();
            let mut output = ctx.run_ui(raw, |root| {
                told = ui(root, rect, &ISO_LOOKS, Look::PathTracing, &mut Vec::new());
            });
            output.textures_delta.clear();
            told
        };
        // The left half.
        let at = pos2(rect.left() + 20.0, rect.center().y);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(Vec::new());
        frame(vec![Event::PointerMoved(at), button(true)]);
        let told = frame(vec![button(false)]);
        assert_eq!(told.clicked, Some(Look::Preview));
        assert_eq!(frame(Vec::new()).hovered, Some(Look::Preview));
    }

    #[test]
    fn every_word_has_room_in_the_column_at_each_display_scale() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::fonts::system_fonts().unwrap());
            ctx.set_pixels_per_point(scale);
            let mut output = ctx.run_ui(RawInput::default(), |root| {
                let words: f32 = BOX_LOOKS
                    .iter()
                    .map(|&(_, word)| {
                        let galley = root.painter().layout_no_wrap(
                            word.to_string(),
                            semibold(14.0),
                            theme::TEXT,
                        );
                        galley.size().x
                    })
                    .sum();
                // The row of 280 points less its frame, with a little room around each word.
                assert!(words + 4.0 * 6.0 <= 274.0, "{words} at {scale}");
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_look_and_its_mode_agree() {
        for (look, _) in BOX_LOOKS {
            assert_eq!(Look::of(look.mode()), look);
        }
        assert_eq!(Look::default().mode(), SceneMode::Path);
        for (look, _) in ISO_LOOKS {
            assert_eq!(Look::of_iso(look.iso()), look);
        }
    }
}
