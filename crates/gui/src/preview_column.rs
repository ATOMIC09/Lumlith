//! The preview's side column under the time strip: what a render needs and the queue.

use std::sync::Arc;

use eframe::egui::{self, Align, Align2, CursorIcon, Rect, Sense, pos2, vec2};
use project::{OpenWorld, RenderId, RenderQueue, SceneFile};

use crate::box_settings::BoxSettings;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::output_fields::{LABEL, OutputFields, estimate};
use crate::renders::Renders;
use crate::saving::Saving;
use crate::{folder_field, switch, text, theme};

/// Said when there is no folder for the renders.
const NO_FOLDER: &str = "No documents folder was found.";

/// How close the column's parts stand, for the room it has.
pub struct Spacing {
    /// From the time strip to the first row.
    pub above: f32,
    /// Height of a switch's or slider's row.
    pub row: f32,
    /// Room for the line between the preview's part and the render's.
    pub line_gap: f32,
    /// Height of the number fields and the folder field.
    field: f32,
    /// Between the two rows of number fields.
    field_gap: f32,
    /// Under the number fields.
    under_fields: f32,
    /// Over the folder field.
    over_folder: f32,
    /// From the folder field to the estimate.
    over_estimate: f32,
    /// From the estimate's top to the button.
    estimate: f32,
    /// Height of the button.
    button: f32,
}

/// Where all has its full room.
const ROOMY: Spacing = Spacing {
    above: 12.0,
    row: switch::HEIGHT,
    line_gap: 24.0,
    field: 34.0,
    field_gap: 8.0,
    under_fields: 4.0,
    over_folder: 6.0,
    over_estimate: 18.0,
    estimate: 30.0,
    button: 36.0,
};
/// A low window has the rows closer.
const LOW: Spacing = Spacing {
    row: 28.0,
    line_gap: 16.0,
    over_folder: 4.0,
    over_estimate: 10.0,
    estimate: 28.0,
    ..ROOMY
};
/// The lowest window: its fields and button are lower too.
const TIGHT: Spacing = Spacing {
    above: 6.0,
    row: 26.0,
    line_gap: 12.0,
    field: 30.0,
    field_gap: 4.0,
    under_fields: 2.0,
    over_folder: 4.0,
    over_estimate: 5.0,
    estimate: 26.0,
    button: 34.0,
};

/// The spacing for a column `height` high.
pub fn spacing(height: f32) -> &'static Spacing {
    // Each holds all down to the button in that height, with the clouds' row.
    match height {
        h if h >= 545.0 => &ROOMY,
        h if h >= 510.0 => &LOW,
        _ => &TIGHT,
    }
}

/// What the preview needs besides its own world to add renders.
pub struct Aside<'a> {
    /// The world's name.
    pub name: &'a str,
    /// Where renders are saved, and whether with their scene files.
    pub saving: &'a mut Saving,
    /// The queue.
    pub renders: &'a mut Renders,
    /// The opened world, which a render holds on to.
    pub world: &'a Arc<OpenWorld>,
}

/// What the column's upper part leaves and tells.
pub struct Upper {
    /// "Render" was clicked.
    pub add: bool,
    /// Where the queue's list begins.
    pub list_top: f32,
}

/// What only the render and its queue have: the size and samples, "Remove noise", the scene
/// file's switch, the folder, how long a render takes at `rate`, and the button, from `top`
/// down. "Remove noise" acts on a path traced preview too.
#[allow(clippy::too_many_arguments)]
pub fn upper(
    ui: &mut egui::Ui,
    side: Rect,
    top: f32,
    space: &Spacing,
    fields: &mut OutputFields,
    settings: &mut BoxSettings,
    saving: &mut Saving,
    scene: &SceneFile,
    rate: Option<f64>,
    drawn: &mut Vec<String>,
) -> Upper {
    let left = side.left() + theme::SIDE_PADDING;
    let width = side.width() - 2.0 * theme::SIDE_PADDING;
    let size = [scene.image.width, scene.image.height];
    let samples = scene.render.samples;
    let heights = [space.field, space.field_gap];
    let bottom = fields.ui(ui, [left, top], heights, settings, size, samples, drawn);
    let mut row = Rect::from_min_size(
        pos2(left, bottom + space.under_fields),
        vec2(width, space.row),
    );
    switch::clean_row(ui, row, drawn);
    row = row.translate(vec2(0.0, space.row));
    let mut scene_file = saving.scene_file();
    if switch::scene_file_row(ui, row, &mut scene_file, drawn) {
        saving.set_scene_file(scene_file);
    }
    let field = Rect::from_min_max(
        pos2(left + LABEL, row.bottom() + space.over_folder),
        pos2(left + width, row.bottom() + space.over_folder + space.field),
    );
    if folder_field::ui(ui, left, field, saving.folder(), drawn) {
        saving.want_folder();
    }
    let top = field.bottom() + space.over_estimate;
    // Just typed numbers count at once.
    let size = settings.size.unwrap_or(size);
    let samples = settings.samples.unwrap_or(samples);

    // The line keeps its room while there is nothing to say.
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
    let min = pos2(left, top + space.estimate).round();
    let button = Rect::from_min_size(min, vec2(width, space.button));
    let response = ui.interact(button, egui::Id::unique("render"), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, button);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let words = "Render";
    ui.painter().rect_filled(button, 3.0, theme::ACCENT);
    text::line(
        ui.painter(),
        button.center(),
        Align::Center,
        words,
        semibold(14.0),
        theme::DARK,
    );
    drawn.push(words.to_string());
    Upper {
        add: response.clicked(),
        list_top: button.bottom() + 20.0,
    }
}

/// Adds the view `scene` to the queue, if there is a folder for it.
pub fn add(
    scene: &SceneFile,
    remove_noise: bool,
    aside: &Aside<'_>,
) -> Option<(RenderId, Arc<RenderQueue>)> {
    let folder = aside.saving.folder()?;
    let world = Arc::clone(aside.world);
    let scene_file = aside.saving.scene_file();
    let renders = &aside.renders;
    let order = (scene.clone(), remove_noise);
    Some(renders.add(order, aside.name, folder, world, scene_file))
}

/// The queue's rows from `top` to the column's end, or why nothing can be added.
pub fn lower(
    ui: &mut egui::Ui,
    side: Rect,
    mut top: f32,
    aside: Aside<'_>,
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
    aside.renders.ui(ui, list, drawn);
}
