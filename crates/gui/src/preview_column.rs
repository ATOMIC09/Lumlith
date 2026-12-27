//! The 3D view's side column below its tabs' rows: what a render takes, the button that adds one
//! and the queue. Also how close all of the column stands.

use std::sync::Arc;

use eframe::egui::{self, Align, Align2, CursorIcon, Rect, Sense, pos2, vec2};
use project::{OpenWorld, RenderFile, RenderId, RenderQueue, SceneFile};

use crate::about;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::renders::Renders;
use crate::saving::Saving;
use crate::{pixels, switch, text, theme};

/// Said when there is no folder for the renders.
const NO_FOLDER: &str = "No documents folder was found.";

/// How close the column's parts stand, for the room it has.
pub struct Spacing {
    /// Height of the tabs.
    pub tabs: f32,
    /// From the tabs to the first row.
    pub top: f32,
    /// Height of the row of the looks.
    pub look: f32,
    /// From the row of the looks to the next.
    pub look_gap: f32,
    /// From the row above to the clock.
    pub clock_gap: f32,
    /// From the time strip to the row below it.
    pub above: f32,
    /// Height of a switch's or slider's row.
    pub row: f32,
    /// Height of the number fields and the folder field.
    pub field: f32,
    /// Between the rows of the "Render" tab.
    pub field_gap: f32,
    /// From the last row to the line.
    over_line: f32,
    /// From the line to the estimate or, without it, to the button.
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
    tabs: 44.0,
    top: 12.0,
    look: 36.0,
    look_gap: 12.0,
    clock_gap: 8.0,
    above: 8.0,
    row: switch::HEIGHT,
    field: 34.0,
    field_gap: 12.0,
    over_line: 12.0,
    over_estimate: 15.0,
    estimate: 29.0,
    button: 36.0,
    under_button: 20.0,
    compact: false,
};
/// A low window has the rows closer, and lower tabs, fields and button.
const TIGHT: Spacing = Spacing {
    tabs: 36.0,
    top: 8.0,
    look: 32.0,
    look_gap: 4.0,
    clock_gap: 2.0,
    above: 4.0,
    row: 26.0,
    field: 28.0,
    field_gap: 4.0,
    over_line: 8.0,
    over_estimate: 8.0,
    estimate: 0.0,
    button: 32.0,
    under_button: 8.0,
    compact: true,
};

/// The spacing for a column `height` high.
pub fn spacing(height: f32) -> &'static Spacing {
    // The first holds either tab's rows and the running row of the queue from that height on.
    if height >= 620.0 { &ROOMY } else { &TIGHT }
}

/// Whether a column `height` points high has room for the sample picture of the look. Told by
/// the fullest column, so that it moves neither between dimensions nor with the queue: the
/// picture, the tab "Scene", a running row of the queue and 32 points for a row to come.
pub fn picture_fits(height: f32) -> bool {
    height >= 748.0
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

/// What the button leaves and tells.
pub struct Below {
    /// "Render" was clicked.
    pub add: bool,
    /// Where the queue's list begins.
    pub list_top: f32,
}

/// The line under the tab's rows, which end at `bottom`; the `estimate` of how long a render
/// takes, once it can be told; the button; and over it `hint`.
pub fn below(
    ui: &mut egui::Ui,
    side: Rect,
    bottom: f32,
    space: &Spacing,
    estimate: Option<String>,
    hint: Option<(Rect, &'static str)>,
    drawn: &mut Vec<String>,
) -> Below {
    let left = side.left() + theme::SIDE_PADDING;
    let width = side.width() - 2.0 * theme::SIDE_PADDING;
    let ppp = ui.ctx().pixels_per_point();
    let line = Rect::from_min_size(
        pos2(side.left(), pixels::edge(ppp, bottom + space.over_line)),
        vec2(side.width(), pixels::width(ppp, 1.0)),
    );
    ui.painter().rect_filled(line, 0.0, theme::LINE);
    let top = line.bottom() + space.over_estimate;

    // The line keeps its room while there is nothing to say; the lowest window has no line.
    let mut words = "Render".to_string();
    if space.compact {
        if let Some(text) = &estimate {
            words = short_estimate(text);
        }
    } else if let Some(text) = estimate {
        ui.painter().text(
            pos2(left, top),
            Align2::LEFT_TOP,
            &text,
            regular(14.0),
            theme::QUIET,
        );
        drawn.push(text);
    }
    let min = pos2(left, top + space.estimate).round();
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
    Below {
        add: response.clicked(),
        list_top: button.bottom() + space.under_button,
    }
}

/// The button's words where the estimate, "About 3 min to render", has no line.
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
    use crate::output_fields::estimate;

    #[test]
    fn the_button_says_the_estimate_where_it_has_no_line() {
        let said = short_estimate(&estimate(1.0, [10, 6], 3));
        assert_eq!(said, "Render, about 3 min");
    }
}
