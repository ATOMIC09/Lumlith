//! The preview's side column under the time strip: what a render needs and the queue.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, Align, Align2, CursorIcon, Rect, Sense, pos2, vec2};
use project::{OpenWorld, RenderId, RenderQueue, SceneFile};

use crate::box_settings::BoxSettings;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::output_fields::{OutputFields, estimate};
use crate::renders::Renders;
use crate::{switch, text, theme};

/// Said when there is no folder for the renders.
const NO_FOLDER: &str = "No documents folder was found.";

/// What the preview needs besides its own world to add renders.
pub struct Aside<'a> {
    /// The world's name.
    pub name: &'a str,
    /// Where scenes are saved, and renders too.
    pub folder: Option<&'a Path>,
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

/// What only the render and its queue have: the size and samples, "Remove noise" in a row `high`,
/// how long a render takes at `rate`, and the button, from `top` down. "Remove noise" acts on a
/// path traced preview too.
#[allow(clippy::too_many_arguments)]
pub fn upper(
    ui: &mut egui::Ui,
    side: Rect,
    top: f32,
    high: f32,
    fields: &mut OutputFields,
    settings: &mut BoxSettings,
    scene: &SceneFile,
    rate: Option<f64>,
    drawn: &mut Vec<String>,
) -> Upper {
    let left = side.left() + theme::SIDE_PADDING;
    let width = side.width() - 2.0 * theme::SIDE_PADDING;
    let size = [scene.image.width, scene.image.height];
    let samples = scene.render.samples;
    let bottom = fields.ui(ui, [left, top], settings, size, samples, drawn);
    let row = Rect::from_min_size(pos2(left, bottom + 4.0), vec2(width, high));
    switch::clean_row(ui, row, &mut settings.keep_noise, drawn);
    let bottom = row.bottom();
    // Just typed numbers count at once.
    let size = settings.size.unwrap_or(size);
    let samples = settings.samples.unwrap_or(samples);

    // The line keeps its room while there is nothing to say.
    if let Some(rate) = rate {
        let text = estimate(rate, size, samples);
        ui.painter().text(
            pos2(left, bottom + 8.0),
            Align2::LEFT_TOP,
            &text,
            regular(14.0),
            theme::QUIET,
        );
        drawn.push(text);
    }
    let min = pos2(left, bottom + 8.0 + 20.0 + 16.0).round();
    let button = Rect::from_min_size(min, vec2(width, 36.0));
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
pub fn add(scene: &SceneFile, aside: &Aside<'_>) -> Option<(RenderId, Arc<RenderQueue>)> {
    let folder = aside.folder?;
    let world = Arc::clone(aside.world);
    Some(aside.renders.add(scene.clone(), aside.name, folder, world))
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
    if aside.folder.is_none() {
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
