//! The preview's side column around its rows of the scene: the two headings, the settings, what
//! a render needs and the queue.

use std::sync::Arc;

use eframe::egui::{self, Align, Align2, CursorIcon, Rect, Sense, pos2, vec2};
use project::{OpenWorld, RenderFile, RenderId, RenderQueue, SceneFile};

use crate::about;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::output_fields::{LABEL, estimate};
use crate::renders::Renders;
use crate::saving::Saving;
use crate::{file_row, folder_field, switch, text, theme};

/// Said when there is no folder for the renders.
const NO_FOLDER: &str = "No documents folder was found.";

/// How close the column's parts stand, for the room it has.
pub struct Spacing {
    /// From the column's top to the row of the "Scene" heading.
    pub top: f32,
    /// Height of that row.
    pub head: f32,
    /// From that row to the clock; `None` where the clock stands in the row.
    pub clock_gap: Option<f32>,
    /// From the time strip to the first row.
    pub above: f32,
    /// Height of a switch's or slider's row.
    pub row: f32,
    /// Height of the number fields and the folder field.
    pub field: f32,
    /// Over the number fields and between their two rows.
    pub field_gap: f32,
    /// From the number fields to the line.
    pub over_line: f32,
    /// From the line to the settings' rows.
    pub under_line: f32,
    /// From the line to the middle of the "Settings" heading.
    pub heading: f32,
    /// Over the folder field.
    over_folder: f32,
    /// From the folder field to the estimate.
    over_estimate: f32,
    /// From the estimate's top to the button.
    estimate: f32,
    /// Height of the button.
    button: f32,
    /// From the button to the queue.
    under_button: f32,
    /// The estimate is said on the button and each row of the queue is one line.
    pub compact: bool,
}

/// Where all has its full room.
const ROOMY: Spacing = Spacing {
    top: 12.0,
    head: 32.0,
    clock_gap: Some(10.0),
    above: 8.0,
    row: switch::HEIGHT,
    field: 34.0,
    field_gap: 8.0,
    over_line: 12.0,
    under_line: 40.0,
    heading: 26.0,
    over_folder: 4.0,
    over_estimate: 16.0,
    estimate: 29.0,
    button: 36.0,
    under_button: 20.0,
    compact: false,
};
/// A low window has the rows closer.
const LOW: Spacing = Spacing {
    top: 10.0,
    clock_gap: Some(4.0),
    row: 30.0,
    field_gap: 4.0,
    over_line: 10.0,
    under_line: 36.0,
    heading: 22.0,
    over_estimate: 10.0,
    estimate: 28.0,
    ..ROOMY
};
/// The lowest window: the clock stands beside "Scene", and fields and buttons are lower.
const TIGHT: Spacing = Spacing {
    top: 8.0,
    head: 28.0,
    clock_gap: None,
    above: 4.0,
    row: 24.0,
    field: 28.0,
    field_gap: 3.0,
    over_line: 6.0,
    under_line: 24.0,
    heading: 13.0,
    over_folder: 3.0,
    over_estimate: 4.0,
    estimate: 21.0,
    button: 32.0,
    under_button: 8.0,
    compact: true,
};

/// The spacing for a column `height` high.
pub fn spacing(height: f32) -> &'static Spacing {
    // Each of the first two holds all, with the clouds' row, and a row of the queue in that
    // height.
    match height {
        h if h >= 680.0 => &ROOMY,
        h if h >= 640.0 => &LOW,
        _ => &TIGHT,
    }
}

/// A heading of the column, its left end at `left` and its middle at `y`; returns its width.
pub fn heading(ui: &egui::Ui, left: f32, y: f32, words: &str, drawn: &mut Vec<String>) -> f32 {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(words.to_string(), semibold(15.0), theme::TEXT);
    let width = galley.size().x;
    text::galley(painter, pos2(left, y), Align::Min, galley, theme::TEXT);
    drawn.push(words.to_string());
    width
}

/// What the preview needs besides its own world to add renders.
pub struct Aside<'a> {
    /// The world's name.
    pub name: &'a str,
    /// The name of the scene's file, once it has one.
    pub scene_name: Option<&'a str>,
    /// Where renders are saved.
    pub saving: &'a mut Saving,
    /// The queue.
    pub renders: &'a mut Renders,
    /// The opened world, which a render holds on to.
    pub world: &'a Arc<OpenWorld>,
    /// The number of the scene on screen.
    pub scene: u64,
}

/// What the column's upper part leaves and tells.
pub struct Upper {
    /// "Path traced preview" is on.
    pub path: bool,
    /// "Render" was clicked.
    pub add: bool,
    /// Where the queue's list begins.
    pub list_top: f32,
}

/// The settings' rows from `top` down, how long a render of `size` with `samples` takes at
/// `rate`, and the button.
#[allow(clippy::too_many_arguments)]
pub fn upper(
    ui: &mut egui::Ui,
    side: Rect,
    top: f32,
    space: &Spacing,
    saving: &mut Saving,
    size: [u32; 2],
    samples: u32,
    rate: Option<f64>,
    drawn: &mut Vec<String>,
) -> Upper {
    let left = side.left() + theme::SIDE_PADDING;
    let width = side.width() - 2.0 * theme::SIDE_PADDING;
    let mut row = Rect::from_min_size(pos2(left, top), vec2(width, space.row));
    let path = switch::path_row(ui, row, switch::PATH_PREVIEW, drawn);
    row = row.translate(vec2(0.0, space.row));
    switch::clean_row(ui, row, drawn);
    let field = Rect::from_min_max(
        pos2(left + LABEL, row.bottom() + space.over_folder),
        pos2(left + width, row.bottom() + space.over_folder + space.field),
    );
    if folder_field::ui(ui, left, field, saving.folder(), drawn) {
        saving.want_folder();
    }
    let field = field.translate(vec2(0.0, space.field + space.field_gap));
    let hint = file_row::ui(ui, left, field, drawn);
    let top = field.bottom() + space.over_estimate;

    // The line keeps its room while there is nothing to say; the lowest window has no line.
    let mut words = "Render".to_string();
    let mut under = 0.0;
    if space.compact {
        if let Some(rate) = rate {
            words = short_estimate(&estimate(rate, size, samples));
        }
    } else {
        if let Some(rate) = rate {
            let text = estimate(rate, size, samples);
            ui.painter().text(
                pos2(left, top),
                Align2::LEFT_TOP,
                &text,
                regular(14.0),
                theme::QUIET,
            );
            drawn.push(text);
        }
        under = space.estimate;
    }
    let min = pos2(left, top + under).round();
    let button = Rect::from_min_size(min, vec2(width, space.button));
    let response = ui.interact(button, egui::Id::unique("render"), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, button);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    ui.painter().rect_filled(button, 3.0, theme::ACCENT);
    text::line(
        ui.painter(),
        button.center(),
        Align::Center,
        &words,
        semibold(14.0),
        theme::DARK,
    );
    drawn.push(words);
    // Last, so that it lies over the button.
    if let Some((anchor, says)) = hint {
        // It is wider than the column, whose painter would cut it.
        about::tip(&ui.ctx().layer_painter(ui.layer_id()), anchor, says);
        drawn.push(says.to_string());
    }
    Upper {
        path,
        add: response.clicked(),
        list_top: button.bottom() + space.under_button,
    }
}

/// The button's words where the estimate, "About 3 min to render, path traced", has no line.
fn short_estimate(estimate: &str) -> String {
    let time = estimate.strip_prefix("About ");
    let time = time.and_then(|t| t.split_once(" to render"));
    time.map_or_else(
        || "Render".to_string(),
        |(time, _)| format!("Render, about {time}"),
    )
}

/// Adds the view `scene` to the queue, if there is a folder for it.
pub fn add(
    scene: &SceneFile,
    (remove_noise, file): (bool, RenderFile),
    aside: &Aside<'_>,
) -> Option<(RenderId, Arc<RenderQueue>)> {
    let folder = aside.saving.folder()?;
    let world = Arc::clone(aside.world);
    let renders = &aside.renders;
    let order = (scene.clone(), remove_noise, file);
    Some(renders.add(order, aside.name, aside.scene_name, folder, world))
}

/// The queue's rows from `top` to the column's end, or why nothing can be added.
pub fn lower(
    ui: &mut egui::Ui,
    side: Rect,
    mut top: f32,
    space: &Spacing,
    aside: &mut Aside<'_>,
    drawn: &mut Vec<String>,
) {
    let left = side.left() + theme::SIDE_PADDING;
    if aside.saving.folder().is_none() {
        ui.painter().text(
            pos2(left, top),
            Align2::LEFT_TOP,
            NO_FOLDER,
            regular(14.0),
            theme::TEXT,
        );
        drawn.push(NO_FOLDER.to_string());
        top += 28.0;
    }
    let right = side.right() - theme::SIDE_PADDING;
    let list = Rect::from_min_max(pos2(left, top), pos2(right, side.bottom()));
    aside.renders.ui(ui, list, space.compact, drawn);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_says_the_estimate_where_it_has_no_line() {
        let said = short_estimate(&estimate(1.0, [10, 6], 3));
        assert_eq!(said, "Render, about 3 min");
    }
}
