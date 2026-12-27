//! A switch: a row with a label on the left and, at its right end, a track whose knob lies to
//! the right when on. And the settings that have one: shading, path tracing, remove noise, the
//! scene file, the End's purple glow, the chunk grid and the places.

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, pos2, vec2};
use project::RenderFile;
use world::Dimension;

use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::{pixels, text, theme};

/// Height of a switch's row.
pub const HEIGHT: f32 = 32.0;
/// Width and height of the track.
const TRACK: egui::Vec2 = vec2(36.0, 20.0);
/// Room between the track's edge and the knob.
const INSET: f32 = 3.0;
/// What the path tracing switch says in the isometric view, where there is no other picture.
pub const PATH_TRACING: &str = "Path tracing";
/// What the switch of 3D says: whether its view shows the path traced picture too.
pub const SHOW_IN_VIEW: &str = "Show in 3D view";
/// What the remove noise switch says.
const REMOVE_NOISE: &str = "Remove noise";
/// What the switch for the sky of the End says.
const GLOW: &str = "Purple glow";
/// What the shading switch says.
const SHADING: &str = "Shading";
/// What the chunk grid switch says.
const CHUNK_GRID: &str = "Chunk grid";
/// What the places switch says.
const PLACES: &str = "Places";
/// Said over the chunk grid switch while chunks are too small for lines.
const TOO_FAR: &str = "Zoom in to see the chunks";

/// A part of `ui` in `rect` whose controls are dimmed and do not react unless `enabled`.
pub fn dimmed(ui: &mut egui::Ui, rect: Rect, enabled: bool) -> egui::Ui {
    let mut part = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if !enabled {
        part.disable();
    }
    part
}

/// Draws the switch in `row`; a click, Space or Enter turns it over. True when it was turned.
pub fn ui(
    ui: &mut egui::Ui,
    row: Rect,
    label: &str,
    on: &mut bool,
    region: Region,
    drawn: &mut Vec<String>,
) -> bool {
    let response = ui.interact(row, egui::Id::unique(("switch", label)), Sense::click());
    // A dimmed one is not in the order of Tab, and has no pointing hand.
    if ui.is_enabled() {
        focus::stop(ui.ctx(), region, response.id, row);
    }
    if response.hovered() && ui.is_enabled() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let turned = response.clicked();
    if turned {
        *on = !*on;
        ui.ctx().request_repaint();
    }
    let painter = ui.painter();
    let left = pos2(row.left(), row.center().y);
    text::line(painter, left, Align::Min, label, regular(14.0), theme::TEXT);
    drawn.push(label.to_string());

    let ppp = painter.ctx().pixels_per_point();
    let middle = pos2(row.right() - TRACK.x / 2.0, row.center().y);
    let track = pixels::around(ppp, middle, TRACK);
    let (fill, knob_fill) = if *on {
        (theme::ACCENT, theme::DARK)
    } else {
        (theme::LINE, theme::TEXT)
    };
    painter.rect_filled(track, track.height() / 2.0, fill);
    // The same whole pixels on every side of the knob.
    let inset = pixels::width(ppp, INSET);
    let side = track.height() - 2.0 * inset;
    let x = if *on {
        track.right() - inset - side
    } else {
        track.left() + inset
    };
    let knob = Rect::from_min_size(pos2(x, track.top() + inset), vec2(side, side));
    painter.rect_filled(knob, side / 2.0, knob_fill);
    turned
}

/// Where it is kept, for this run of the program, whether shading is on.
fn shading_id() -> egui::Id {
    egui::Id::unique("shading")
}

/// Whether the isometric view is shaded; on until the user turns it off.
pub fn shading(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(shading_id())).unwrap_or(true)
}

/// Turns shading on or off, in every world.
pub fn set_shading(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(shading_id(), on));
}

/// The shading switch in `row`; returns whether it is on.
pub fn shading_row(ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) -> bool {
    let mut on = shading(ui.ctx());
    if self::ui(ui, row, SHADING, &mut on, Region::Side, drawn) {
        set_shading(ui.ctx(), on);
    }
    on
}

/// Where it is kept, for this run of the program, whether the view of 3D is path traced.
fn path_id() -> egui::Id {
    egui::Id::unique("path tracing")
}

/// Whether the view of 3D shows a path traced picture, where the scene has that look; off until
/// the user asks for it.
pub fn path_tracing(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(path_id())).unwrap_or(false)
}

/// Turns path tracing of the view of 3D on or off, in every world.
pub fn set_path_tracing(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(path_id(), on));
}

/// The switch of 3D in `row`; returns whether it is on.
pub fn path_row(ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) -> bool {
    let mut on = path_tracing(ui.ctx());
    if self::ui(ui, row, SHOW_IN_VIEW, &mut on, Region::Side, drawn) {
        set_path_tracing(ui.ctx(), on);
    }
    on
}

/// Where it is kept, for this run of the program, whether the isometric view is path traced.
fn iso_path_id() -> egui::Id {
    egui::Id::unique("isometric path tracing")
}

/// Whether the isometric view is path traced; off until the user asks for it.
pub fn iso_path_tracing(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(iso_path_id())).unwrap_or(false)
}

/// Turns path tracing of the isometric view on or off, in every world.
pub fn set_iso_path_tracing(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(iso_path_id(), on));
}

/// The path tracing switch of the isometric view in `row`; returns whether it is on.
pub fn iso_path_row(ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) -> bool {
    let mut on = iso_path_tracing(ui.ctx());
    if self::ui(ui, row, PATH_TRACING, &mut on, Region::Side, drawn) {
        set_iso_path_tracing(ui.ctx(), on);
    }
    on
}

/// Starts both screens from the remembered switch, which they once shared.
pub fn recall_path_tracing(ctx: &egui::Context, on: bool) {
    set_path_tracing(ctx, on);
    set_iso_path_tracing(ctx, on);
}

/// Where it is kept, for this run of the program, whether the noise is taken out.
fn noise_id() -> egui::Id {
    egui::Id::unique("remove noise")
}

/// Whether path traced pictures have their noise taken out; on until the user turns it off.
pub fn remove_noise(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(noise_id())).unwrap_or(true)
}

/// Turns "Remove noise" on or off, in every world.
pub fn set_remove_noise(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(noise_id(), on));
}

/// The remove noise switch in `row`; returns whether it is on.
pub fn clean_row(ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) -> bool {
    let mut on = remove_noise(ui.ctx());
    if self::ui(ui, row, REMOVE_NOISE, &mut on, Region::Side, drawn) {
        set_remove_noise(ui.ctx(), on);
    }
    on
}

/// The switch for the sky of a box in `dim`, in `row`, `off` being its opposite: "Purple glow"
/// in the End, none elsewhere (the overworld's clouds have a slider). Returns whether it drew
/// one.
pub fn sky_row(
    ui: &mut egui::Ui,
    row: Rect,
    dim: Dimension,
    off: &mut bool,
    drawn: &mut Vec<String>,
) -> bool {
    if dim != Dimension::End {
        return false;
    }
    let mut on = !*off;
    self::ui(ui, row, GLOW, &mut on, Region::Side, drawn);
    *off = !on;
    true
}

/// Where it is kept, for this run of the program, which kind of file renders are written as.
fn file_id() -> egui::Id {
    egui::Id::unique("render file")
}

/// The kind of file a new render writes; PNG until another is chosen.
pub fn render_file(ctx: &egui::Context) -> RenderFile {
    ctx.data(|d| d.get_temp(file_id())).unwrap_or_default()
}

/// Chooses the kind of file, in every world.
pub fn set_render_file(ctx: &egui::Context, file: RenderFile) {
    ctx.data_mut(|d| d.insert_temp(file_id(), file));
}

/// Where it is kept, for this run of the program, whether the chunk grid is on.
fn grid_id() -> egui::Id {
    egui::Id::unique("chunk grid")
}

/// Whether the map shows the chunk grid; off until the user turns it on.
pub fn chunk_grid(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(grid_id())).unwrap_or(false)
}

/// Turns the chunk grid on or off, in every world.
pub fn set_chunk_grid(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(grid_id(), on));
}

/// The chunk grid switch in `row`; greyed when the chunks are `small`, too small for lines.
pub fn grid_row(ui: &mut egui::Ui, row: Rect, small: bool, drawn: &mut Vec<String>) {
    let mut on = chunk_grid(ui.ctx());
    let mut part = dimmed(ui, row, !small);
    if self::ui(&mut part, row, CHUNK_GRID, &mut on, Region::Side, drawn) {
        set_chunk_grid(ui.ctx(), on);
    }
    if small {
        ui.interact(row, egui::Id::unique("chunk grid hint"), Sense::hover())
            .on_hover_text(TOO_FAR);
    }
}

/// Where it is kept, for this run of the program, whether the places show.
fn places_id() -> egui::Id {
    egui::Id::unique("places")
}

/// Whether the map and the isometric view show the places' pins; on until turned off.
pub fn places(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(places_id())).unwrap_or(true)
}

/// Shows or hides the pins, in every world.
pub fn set_places(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(places_id(), on));
}

/// The places switch in `row`.
pub fn places_row(ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) {
    let mut on = places(ui.ctx());
    if self::ui(ui, row, PLACES, &mut on, Region::Side, drawn) {
        set_places(ui.ctx(), on);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;
    use crate::focus::Keys;

    const ROW: Rect = Rect::from_min_max(pos2(20.0, 60.0), pos2(300.0, 92.0));
    const ABOVE: Rect = Rect::from_min_max(pos2(20.0, 20.0), pos2(300.0, 52.0));

    /// A window with a switch under another control, fed one frame at a time.
    struct Window {
        ctx: egui::Context,
        keys: Keys,
        on: bool,
    }

    impl Window {
        fn new() -> Window {
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::fonts::system_fonts().unwrap());
            let mut window = Window {
                ctx,
                keys: Keys::default(),
                on: false,
            };
            window.frame(Vec::new());
            window
        }

        /// The focused control after a frame with these events.
        fn frame(&mut self, events: Vec<Event>) -> Option<egui::Id> {
            let mut raw = RawInput {
                events,
                ..RawInput::default()
            };
            self.keys.take(&self.ctx, &mut raw, true);
            let (keys, on) = (&mut self.keys, &mut self.on);
            let ctx = self.ctx.clone();
            let mut output = ctx.run_ui(raw, |root| {
                let other = root.interact(ABOVE, egui::Id::unique("above"), Sense::click());
                focus::stop(root.ctx(), Region::Side, other.id, ABOVE);
                ui(root, ROW, "Path tracing", on, Region::Side, &mut Vec::new());
                keys.finish(root.ctx(), false);
            });
            // Nothing is painted, so the font textures are not wanted.
            output.textures_delta.clear();
            self.ctx.memory(|m| m.focused())
        }

        fn press(&mut self, key: Key) -> Option<egui::Id> {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event(true)]);
            self.frame(vec![event(false)])
        }

        fn click(&mut self, at: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at), button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    #[test]
    fn a_click_anywhere_on_the_row_turns_it_over() {
        let mut window = Window::new();
        window.click(pos2(30.0, 70.0));
        assert!(window.on);
        window.click(pos2(290.0, 88.0));
        assert!(!window.on);
        window.click(pos2(30.0, 110.0));
        assert!(!window.on);
    }

    #[test]
    fn tab_reaches_it_and_space_and_enter_turn_it_over() {
        let mut window = Window::new();
        let first = window.press(Key::Tab);
        assert_eq!(first, Some(egui::Id::unique("above")));
        let second = window.press(Key::Tab);
        assert_eq!(second, Some(egui::Id::unique(("switch", "Path tracing"))));
        assert!(!window.on);
        window.press(Key::Space);
        assert!(window.on);
        window.press(Key::Enter);
        assert!(!window.on);
    }

    #[test]
    fn only_the_end_has_a_sky_switch() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let row_of = |dim| {
            let (mut drawn, mut off, mut any) = (Vec::new(), false, false);
            let mut output = ctx.run_ui(RawInput::default(), |root| {
                any = sky_row(root, ROW, dim, &mut off, &mut drawn);
            });
            output.textures_delta.clear();
            assert!(!off);
            (any, drawn)
        };
        assert_eq!(row_of(Dimension::Overworld), (false, Vec::new()));
        assert_eq!(row_of(Dimension::Nether), (false, Vec::new()));
        assert_eq!(row_of(Dimension::End), (true, vec![GLOW.to_string()]));
    }

    #[test]
    fn shading_is_on_at_first() {
        let ctx = egui::Context::default();
        assert!(shading(&ctx));
        set_shading(&ctx, false);
        assert!(!shading(&ctx));
    }

    /// One frame with the chunk grid's row.
    fn grid_frame(ctx: &egui::Context, small: bool, events: Vec<Event>) {
        let raw = RawInput {
            events,
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(raw, |root| grid_row(root, ROW, small, &mut Vec::new()));
        output.textures_delta.clear();
    }

    #[test]
    fn the_chunk_grid_reacts_only_where_there_can_be_lines() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let click = |small| {
            let at = ROW.center();
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            // egui finds the pressed control among those of the frame before.
            grid_frame(&ctx, small, Vec::new());
            grid_frame(&ctx, small, vec![Event::PointerMoved(at), button(true)]);
            grid_frame(&ctx, small, vec![button(false)]);
        };
        grid_frame(&ctx, true, Vec::new());
        assert!(!chunk_grid(&ctx));
        click(true);
        assert!(!chunk_grid(&ctx));
        click(false);
        assert!(chunk_grid(&ctx));
        // Dimmed, it keeps what it was.
        click(true);
        assert!(chunk_grid(&ctx));
    }

    #[test]
    fn path_tracing_is_off_at_first() {
        let ctx = egui::Context::default();
        assert!(!path_tracing(&ctx) && !iso_path_tracing(&ctx));
        set_path_tracing(&ctx, true);
        assert!(path_tracing(&ctx) && !iso_path_tracing(&ctx));
    }

    #[test]
    fn an_old_settings_file_starts_both_screens_as_they_were() {
        let name = format!("lumlith-gui-switch-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, r#"{"version": 1, "path_tracing": true}"#).unwrap();
        let kept = project::Settings::load(&path);
        std::fs::remove_file(&path).unwrap();
        let ctx = egui::Context::default();
        recall_path_tracing(&ctx, kept.path_tracing);
        assert!(path_tracing(&ctx) && iso_path_tracing(&ctx));
        // From then on each has its own.
        set_iso_path_tracing(&ctx, false);
        assert!(path_tracing(&ctx));
    }
}
