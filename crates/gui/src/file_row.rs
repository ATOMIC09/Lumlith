//! "File" in the preview's column: the kind of file a new render writes.

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};
use project::RenderFile;

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::{about, switch, text, theme};

/// The kinds in the order shown, each with its word and its hint.
const KINDS: [(RenderFile, &str, &str); 3] = [
    (RenderFile::Png, "PNG", "For looking at and sharing"),
    (
        RenderFile::Png16,
        "PNG 16-bit",
        "More steps between colours, for photo programs",
    ),
    (
        RenderFile::Exr,
        "EXR",
        "The whole light, for film and photo programs",
    ),
];

/// The label with its left end at `left` and the segments in `rect`; returns where a hint is
/// to be shown, which the caller draws over what follows.
pub fn ui(
    ui: &mut egui::Ui,
    left: f32,
    rect: Rect,
    drawn: &mut Vec<String>,
) -> Option<(Rect, &'static str)> {
    let chosen = switch::render_file(ui.ctx());
    let (picked, hint) = segments(ui, left, rect, "File", &KINDS, chosen, drawn);
    if let Some(file) = picked {
        switch::set_render_file(ui.ctx(), file);
        ui.ctx().request_repaint();
    }
    hint
}

/// The label `name` with its left end at `left` and one segment in `rect` for each of `kinds`, a
/// value, its word and its hint (empty for none); returns the other value asked for by a click
/// or an arrow, and where a hint is to be shown.
pub fn segments<T: Copy + PartialEq, const N: usize>(
    ui: &mut egui::Ui,
    left: f32,
    rect: Rect,
    name: &'static str,
    kinds: &[(T, &'static str, &'static str); N],
    chosen: T,
    drawn: &mut Vec<String>,
) -> (Option<T>, Option<(Rect, &'static str)>) {
    let label = pos2(left, rect.center().y);
    text::line(
        ui.painter(),
        label,
        Align::Min,
        name,
        regular(14.0),
        theme::QUIET,
    );
    drawn.push(name.to_string());
    ui.painter().rect_filled(rect, 3.0, theme::BACKGROUND);
    let inner = rect.shrink(3.0);
    // Each segment has its word and the same room around it.
    let words = kinds.map(|(_, word, _)| {
        let font = semibold(14.0);
        let galley = ui
            .painter()
            .layout_no_wrap(word.to_string(), font, theme::TEXT);
        galley.size().x
    });
    let around = (inner.width() - words.iter().sum::<f32>()) / N as f32;
    let id = |i: usize| egui::Id::unique((name, "kind", i));
    let (mut picked, mut hint) = (None, None);
    let mut x = inner.left();
    for (i, &(kind, word, says)) in kinds.iter().enumerate() {
        let width = words[i] + around;
        let segment = Rect::from_min_size(pos2(x, inner.top()), vec2(width, inner.height()));
        x += width;
        let response = ui.interact(segment, id(i), Sense::click());
        focus::stop(ui.ctx(), Region::Side, response.id, segment);
        let step = focus::arrows(ui, response.id, focus::ACROSS);
        let to = focus::stepped(i as i32, step, [1, 1], (0, N as i32 - 1)) as usize;
        if to != i {
            ui.memory_mut(|m| m.request_focus(id(to)));
            picked = Some(kinds[to].0);
        }
        if response.hovered() && kind != chosen {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            picked = Some(kind);
        }
        if !says.is_empty() && about::tip_wanted(ui.ctx(), &response) {
            hint = Some((segment, says));
        }
        let font = if kind == chosen {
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
    (picked.filter(|&kind| kind != chosen), hint)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    use super::*;

    #[test]
    fn a_click_chooses_the_kind() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let rect = Rect::from_min_size(pos2(100.0, 20.0), vec2(200.0, 34.0));
        let frame = |events| {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(raw, |root| {
                ui(root, 20.0, rect, &mut Vec::new());
            });
            output.textures_delta.clear();
        };
        assert_eq!(switch::render_file(&ctx), RenderFile::Png);
        let at = pos2(rect.right() - 10.0, rect.center().y);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(Vec::new());
        frame(vec![Event::PointerMoved(at), button(true)]);
        frame(vec![button(false)]);
        assert_eq!(switch::render_file(&ctx), RenderFile::Exr);
    }
}
