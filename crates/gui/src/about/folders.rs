//! The panel's rows of the folders: the Bedrock game's, the one of further Bedrock worlds and
//! the Java game's.

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align, Rect, TextFormat, pos2, vec2};

use super::{BACK_HINT, INSET, control, folder_sign, strokes, tip_wanted};
use crate::choose::{Choose, From, Which};
use crate::fonts::{regular, semibold};
use crate::{text, theme};

/// The value of a game's row while the game is missing.
pub(super) const CHOOSE_GAME: &str = "Not found, choose";
/// What the Bedrock game's row then says of a chosen folder that will not do; shorter than
/// [`crate::choose::NO_TEXTURES`].
const NO_TEXTURES_THERE: &str = "No Minecraft textures there";
/// The same of the Java folder.
const NO_JAVA_THERE: &str = "No Java Edition there";

/// The row of one of the folders: a click asks for another, the cross goes back to the
/// automatic one. Returns the hint to show, with what it belongs to.
pub(super) fn row(
    ui: &mut egui::Ui,
    row: Rect,
    which: Which,
    choose: &mut Choose,
    drawn: &mut Vec<String>,
) -> Option<(Rect, String)> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let y = row.center().y;
    let (label, missing, not_there) = match which {
        Which::Game => ("Bedrock game", choose.game_missing, NO_TEXTURES_THERE),
        Which::Worlds => ("Bedrock worlds", false, ""),
        Which::Java => ("Java folder", choose.java_missing, NO_JAVA_THERE),
    };
    // A game that is not found stands out in red.
    if missing {
        painter.rect_filled(row, 3.0, theme::MISSING);
    }
    let under = if missing {
        theme::MISSING_UNDER
    } else {
        theme::BUTTON
    };
    let response = control(ui, row, label, under);
    let chosen = choose.chosen(which).filter(|_| !missing);
    let refused = choose.refused(which, From::Menu);
    let at = pos2(row.left() + INSET, y);
    let (font, colour) = if missing {
        (semibold(14.0), theme::ON_MISSING)
    } else {
        (regular(14.0), theme::TEXT)
    };
    let said = text::line(&painter, at, Align::Min, label, font, colour);
    drawn.push(label.to_string());
    let mut end = row.right() - INSET;
    let mut hint = None;
    if chosen.is_some() && refused.is_none() {
        let cross = Rect::from_center_size(pos2(end - 6.0, y), vec2(24.0, 24.0));
        let what = match which {
            Which::Game => "game folder back",
            Which::Worlds => "worlds folder back",
            Which::Java => "java folder back",
        };
        let response = control(ui, cross, what, theme::CHOSEN);
        let colour = if response.hovered() {
            theme::TEXT
        } else {
            theme::QUIET
        };
        let corner = cross.center() - vec2(4.5, 4.5);
        for line in [[(0.0, 0.0), (9.0, 9.0)], [(9.0, 0.0), (0.0, 9.0)]] {
            strokes(&painter, corner, &line, 1.4, colour, false);
        }
        if tip_wanted(&ctx, &response) {
            hint = Some((cross, BACK_HINT.to_string()));
        }
        if response.clicked() {
            choose.back(which);
            ctx.request_repaint();
        }
        end = cross.left() - 4.0;
    }
    // The room after the label.
    let from = said.right() + 8.0;
    if let Some(says) = refused.filter(|_| !missing) {
        let mut job = LayoutJob::simple(says.to_string(), regular(13.0), theme::TEXT, end - from);
        job.halign = Align::Max;
        let galley = painter.layout_job(job);
        text::galley(&painter, pos2(end, y), Align::Max, galley, theme::TEXT);
        drawn.push(says.to_string());
    } else {
        let value = match &chosen {
            None if missing && refused.is_some() => not_there.to_string(),
            None if missing => CHOOSE_GAME.to_string(),
            // A drive's root has no name.
            Some(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            None => "Automatic".to_string(),
        };
        let (font, colour) = if missing {
            (semibold(14.0), theme::ON_MISSING)
        } else {
            (regular(14.0), theme::QUIET)
        };
        let format = TextFormat::simple(font, colour);
        let mut job = LayoutJob::single_section(text::shown(&value).into_owned(), format);
        job.wrap = TextWrapping::truncate_at_width(end - from - 25.0);
        let galley = painter.layout_job(job);
        let at = text::galley(&painter, pos2(end, y), Align::Max, galley, colour);
        folder_sign(&painter, pos2(at.left() - 25.0, y - 7.0), colour);
        drawn.push(value);
    }
    if response.clicked() {
        choose.want(which, From::Menu);
        ctx.request_repaint();
    }
    if hint.is_none()
        && tip_wanted(&ctx, &response)
        && let Some(path) = &chosen
    {
        hint = Some((row, path.display().to_string()));
    }
    hint
}
