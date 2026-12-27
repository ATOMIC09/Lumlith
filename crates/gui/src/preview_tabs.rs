//! The tabs "Scene" and "Render" at the top of the 3D view's side column, and the rows of the
//! one chosen. "Scene" holds what the scene is made of, "Render" what the picture file needs.

use std::path::Path;

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};
use project::{Lens, SceneFile};
use world::Dimension;

use crate::box_settings::{BoxSettings, has_time};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::look_row::{self, Look};
use crate::look_sample::{self, View as Pictured};
use crate::output_fields::{LABEL, OutputFields};
use crate::preview_column::{self, Spacing};
use crate::slider::{
    BLUR, BRIGHTNESS, CLOUDS, FIELD_OF_VIEW, GAME_BRIGHTNESS, SUNBEAMS, cloud_height, cloud_place,
    fog_blocks, fog_in, fog_place,
};
use crate::{file_row, folder_field, picture_row, pixels, switch, text, theme, time_strip};

/// Height of the clock's line.
const CLOCK: f32 = 22.0;

/// A tab of the column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideTab {
    /// What the scene is made of.
    #[default]
    Scene,
    /// What the picture file needs.
    Render,
}

/// The tabs and their words, from the left.
const TABS: [(SideTab, &str); 2] = [(SideTab::Scene, "Scene"), (SideTab::Render, "Render")];

/// Where it is kept, for this run of the program, which tab is chosen.
fn tab_key() -> egui::Id {
    egui::Id::unique("side tab chosen")
}

/// The chosen tab; "Scene" until another is chosen.
pub fn chosen(ctx: &egui::Context) -> SideTab {
    ctx.data(|d| d.get_temp(tab_key())).unwrap_or_default()
}

/// The id of the tab that says `word`.
fn tab_id(word: &str) -> egui::Id {
    egui::Id::unique(("side tab", word))
}

/// The tabs across the top of `side`, `high`; returns the one chosen by a click or an arrow.
fn tabs(
    ui: &mut egui::Ui,
    side: Rect,
    high: f32,
    now: SideTab,
    drawn: &mut Vec<String>,
) -> Option<SideTab> {
    let ppp = ui.ctx().pixels_per_point();
    let bottom = pixels::edge(ppp, side.top() + high);
    let thin = pixels::width(ppp, 1.0);
    let line = Rect::from_min_max(pos2(side.left(), bottom - thin), pos2(side.right(), bottom));
    ui.painter().rect_filled(line, 0.0, theme::LINE);
    let half = side.width() / 2.0;
    let mut picked = None;
    for (i, (tab, word)) in TABS.into_iter().enumerate() {
        let min = pos2(side.left() + half * i as f32, side.top());
        let slot = Rect::from_min_max(min, pos2(min.x + half, bottom));
        let response = ui.interact(slot, tab_id(word), Sense::click());
        // Inside the column, where the line around it has room.
        focus::stop(ui.ctx(), Region::Side, response.id, slot.shrink(4.0));
        let step = focus::arrows(ui, response.id, focus::ACROSS);
        let to = focus::stepped(i as i32, step, [1, 1], (0, 1)) as usize;
        if to != i {
            ui.memory_mut(|m| m.request_focus(tab_id(TABS[to].1)));
            picked = Some(TABS[to].0);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            picked = Some(tab);
        }
        let (font, colour) = if tab == now {
            let under = pos2(slot.left(), bottom - pixels::width(ppp, 2.0));
            let mark = Rect::from_min_max(under, slot.max);
            ui.painter().rect_filled(mark, 0.0, theme::ACCENT);
            (semibold(14.0), theme::TEXT)
        } else if response.hovered() {
            (regular(14.0), theme::TEXT)
        } else {
            (regular(14.0), theme::QUIET)
        };
        text::line(
            ui.painter(),
            slot.center(),
            Align::Center,
            word,
            font,
            colour,
        );
        drawn.push(word.to_string());
    }
    picked.filter(|&tab| tab != now)
}

/// What the rows are drawn from.
pub struct View<'a> {
    /// The side column.
    pub side: Rect,
    /// How close the rows stand.
    pub space: &'a Spacing,
    /// The dimension of the box.
    pub dim: Dimension,
    /// The scene as the settings give it.
    pub scene: &'a SceneFile,
    /// Where renders are saved.
    pub folder: Option<&'a Path>,
}

/// What the rows leave and tell.
#[derive(Default)]
pub struct Rows {
    /// The lower edge of the last row.
    pub bottom: f32,
    /// A setting moved that is drawn in quick light while it moves.
    pub moved: bool,
    /// The button is down on the time strip.
    pub time_held: bool,
    /// "Save to" was clicked.
    pub folder_wanted: bool,
    /// The hint of a kind of file, to be drawn over what follows.
    pub hint: Option<(Rect, &'static str)>,
    /// The look pictured, and where the picture or its box lies.
    pub sample: Option<(Rect, Look)>,
}

/// Draws the tabs and the rows of the chosen one, which change `settings`.
pub fn ui(
    ui: &mut egui::Ui,
    view: &View<'_>,
    settings: &mut BoxSettings,
    fields: &mut OutputFields,
    drawn: &mut Vec<String>,
) -> Rows {
    let mut tab = chosen(ui.ctx());
    if let Some(picked) = tabs(ui, view.side, view.space.tabs, tab, drawn) {
        // As a click elsewhere does: the field is not drawn any more to end itself.
        fields.finish(settings);
        tab = picked;
        ui.ctx().data_mut(|d| d.insert_temp(tab_key(), tab));
        ui.ctx().request_repaint();
    }
    let top = view.side.top() + view.space.tabs + view.space.top;
    match tab {
        SideTab::Scene => scene_rows(ui, view, top.round(), settings, drawn),
        SideTab::Render => render_rows(ui, view, top.round(), settings, fields, drawn),
    }
}

/// The rows of "Scene" from `top` down.
fn scene_rows(
    ui: &mut egui::Ui,
    view: &View<'_>,
    top: f32,
    settings: &mut BoxSettings,
    drawn: &mut Vec<String>,
) -> Rows {
    let View {
        side,
        space,
        dim,
        scene,
        ..
    } = *view;
    let mut rows = Rows::default();
    let left = side.left() + theme::SIDE_PADDING;
    let high = space.row;
    let size = vec2(side.width() - 2.0 * theme::SIDE_PADDING, high);
    let room = preview_column::picture_fits(side.height());
    let mut min = pos2(left, top);
    if room {
        min.y += look_sample::SIZE.y + space.look_gap;
    }
    let looks = Rect::from_min_size(min, vec2(size.x, space.look));
    let chosen = settings.look;
    let told = look_row::ui(ui, looks, &look_row::BOX_LOOKS, chosen, drawn);
    if let Some(look) = told.clicked {
        settings.look = look;
        ui.ctx().request_repaint();
    }
    let pictured = look_sample::pictured(chosen, told, true);
    if room {
        let at = pos2(left, top);
        look_sample::paint(ui.painter(), at, Pictured::Box, pictured);
        rows.sample = Some((Rect::from_min_size(at, look_sample::SIZE), pictured));
    } else if told.hovered.is_some() {
        let rect = look_sample::beside(ui.ctx(), side.left(), looks, Pictured::Box, pictured);
        rows.sample = Some((rect, pictured));
    }
    let below = pos2(left, looks.bottom() + space.look_gap);
    let mut row = Rect::from_min_size(below, size);
    // With the quick light the view is the finished picture as it is.
    let mut part = switch::dimmed(ui, row, settings.look == Look::PathTracing);
    switch::path_row(&mut part, row, drawn);
    row = row.translate(vec2(0.0, high));
    // Without a time of day the rows close up.
    if has_time(dim) {
        let middle = row.top() + space.clock_gap + CLOCK / 2.0;
        let strip_top = middle + CLOCK / 2.0 + time_strip::BELOW_CLOCK;
        let clock = pos2(left, middle);
        let strip = time_strip::placed(ui, side, clock, strip_top.round(), scene, drawn);
        if let Some(ticks) = strip.picked {
            settings.time = Some(ticks);
        }
        rows.time_held = strip.held;
        row = Rect::from_min_size(pos2(left, (strip.bottom + space.above).round()), size);
    }

    if dim == Dimension::Overworld {
        let place = if settings.no_clouds {
            0.0
        } else {
            cloud_place(scene.render.cloud_height)
        };
        let new = CLOUDS.ui(ui, row, place, drawn);
        if new != place {
            settings.no_clouds = new < 1.0;
            settings.cloud_height = cloud_height(new);
            rows.moved = true;
        }
        row = row.translate(vec2(0.0, high));
    } else if switch::sky_row(ui, row, dim, &mut settings.no_clouds, drawn) {
        row = row.translate(vec2(0.0, high));
    }
    // Fancy names the brightness as the game does.
    let brightness = match settings.look {
        Look::Fancy => &GAME_BRIGHTNESS,
        Look::Preview | Look::PathTracing => &BRIGHTNESS,
    };
    settings.exposure = brightness.ui(ui, row, settings.exposure, drawn);
    row = row.translate(vec2(0.0, high));
    let place = fog_place(scene.render.fog);
    let new = fog_in(dim).ui(ui, row, place, drawn);
    if new != place {
        settings.fog = fog_blocks(new);
        rows.moved = true;
    }
    row = row.translate(vec2(0.0, high));
    let fov = match scene.camera.lens {
        Lens::Perspective { fov, .. } => fov as f32,
        // The 360 picture has none; the flat one's is kept. The window makes no parallel rays.
        Lens::Orthographic { .. } | Lens::Panorama => settings.fov.unwrap_or(50.0) as f32,
    };
    // Neither counts in the 360 picture.
    let flat = !settings.panorama;
    let mut part = switch::dimmed(ui, row, flat);
    let new = FIELD_OF_VIEW.ui(&mut part, row, fov, drawn);
    if new != fov {
        settings.set_fov(f64::from(new), scene.camera);
        // Like a moving camera: quick light until the slider rests.
        rows.moved = true;
    }
    row = row.translate(vec2(0.0, high));
    let percent = (settings.blur * 100.0) as f32;
    let mut part = switch::dimmed(ui, row, flat);
    let new = BLUR.ui(&mut part, row, percent, drawn);
    if new != percent {
        settings.blur = f64::from(new) / 100.0;
        rows.moved = true;
    }
    // Only where there is a sun.
    if has_time(dim) {
        row = row.translate(vec2(0.0, high));
        let percent = settings.sunbeams * 100.0;
        // Only path tracing draws them.
        let mut part = switch::dimmed(ui, row, settings.look == Look::PathTracing);
        let new = SUNBEAMS.ui(&mut part, row, percent, drawn);
        if new != percent {
            settings.sunbeams = new / 100.0;
            rows.moved = true;
        }
    }
    rows.bottom = row.bottom();
    rows
}

/// The rows of "Render" from `top` down.
fn render_rows(
    ui: &mut egui::Ui,
    view: &View<'_>,
    top: f32,
    settings: &mut BoxSettings,
    fields: &mut OutputFields,
    drawn: &mut Vec<String>,
) -> Rows {
    let View {
        side, space, scene, ..
    } = *view;
    let left = side.left() + theme::SIDE_PADDING;
    let width = side.width() - 2.0 * theme::SIDE_PADDING;
    let traced = settings.look == Look::PathTracing;
    let picture = Rect::from_min_max(
        pos2(left + LABEL, top),
        pos2(left + width, top + space.field),
    );
    if let Some(panorama) = picture_row::ui(ui, left, picture, settings.panorama, drawn) {
        // As a click elsewhere does: what was typed is of the picture until now.
        fields.finish(settings);
        settings.panorama = panorama;
        ui.ctx().request_repaint();
    }
    let size = match scene.camera.lens {
        _ if settings.panorama => settings.round_size(),
        // The scene still has the shape from before a change in this frame.
        Lens::Panorama => settings.size.unwrap_or([1920, 1080]),
        _ => [scene.image.width, scene.image.height],
    };
    let bottom = fields.ui(
        ui,
        [left, top + space.field + space.field_gap],
        [space.field, space.field_gap],
        settings,
        size,
        scene.render.samples,
        !traced,
        drawn,
    );
    let row = Rect::from_min_size(pos2(left, bottom + space.field_gap), vec2(width, space.row));
    let mut part = switch::dimmed(ui, row, traced);
    switch::clean_row(&mut part, row, drawn);
    let field = Rect::from_min_max(
        pos2(left + LABEL, row.bottom() + space.field_gap),
        pos2(left + width, row.bottom() + space.field_gap + space.field),
    );
    let folder_wanted = folder_field::ui(ui, left, field, view.folder, drawn);
    let field = field.translate(vec2(0.0, space.field + space.field_gap));
    Rows {
        bottom: field.bottom(),
        folder_wanted,
        hint: file_row::ui(ui, left, field, drawn),
        ..Rows::default()
    }
}

#[cfg(test)]
mod tests;
