use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use project::SceneBox;

use super::*;
use crate::focus::Keys;
use crate::output_fields::estimate;
use crate::preview_column::{self, spacing};
use crate::queue_view::RUNNING_LINE;

/// The column in the smallest window, 800 x 500.
const SIDE: Rect = Rect::from_min_max(pos2(480.0, 48.0), pos2(800.0, 500.0));
/// Where the two tabs are clicked.
const SCENE_TAB: Pos2 = pos2(560.0, 66.0);
const RENDER_TAB: Pos2 = pos2(720.0, 66.0);

/// The column of a box, fed one frame at a time.
struct Window {
    ctx: egui::Context,
    keys: Keys,
    dim: Dimension,
    settings: BoxSettings,
    fields: OutputFields,
    drawn: Vec<String>,
    /// Where the queue's list begins.
    list_top: f32,
}

impl Window {
    fn new(dim: Dimension) -> Window {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut window = Window {
            ctx,
            keys: Keys::default(),
            dim,
            settings: BoxSettings::default(),
            fields: OutputFields::default(),
            drawn: Vec::new(),
            list_top: 0.0,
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
        let ctx = self.ctx.clone();
        let mut output = ctx.run_ui(raw, |root| {
            let bounds = SceneBox {
                min: [0, 0, 0],
                max: [64, 64, 64],
            };
            let scene = self.settings.scene("w", self.dim, bounds);
            let view = View {
                side: SIDE,
                space: spacing(SIDE.height()),
                dim: self.dim,
                scene: &scene,
                folder: Some(Path::new("renders")),
            };
            self.drawn.clear();
            let drawn = &mut self.drawn;
            let rows = ui(root, &view, &mut self.settings, &mut self.fields, drawn);
            // An estimate, so that the button says it.
            let below = preview_column::below(
                root,
                SIDE,
                rows.bottom,
                view.space,
                Some(estimate(1e7, [1920, 1080], 1024)),
                rows.hint,
                drawn,
            );
            self.list_top = below.list_top;
            self.keys.finish(root.ctx(), false);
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
        self.frame(Vec::new());
    }

    fn says(&self, word: &str) -> bool {
        self.drawn.iter().any(|d| d == word)
    }
}

#[test]
fn each_tab_has_its_parts_and_only_those() {
    let scene = [
        "Preview",
        "Path tracing",
        "Show in 3D view",
        "Clouds",
        "Brightness",
        "Fog",
        "Field of view",
        "Blur",
        "Sunbeams",
    ];
    let render = [
        "Picture",
        "Resolution",
        "Samples",
        "Remove noise",
        "Save to",
        "File",
    ];
    let mut window = Window::new(Dimension::Overworld);
    let at = |w: &Window, word: &str| w.drawn.iter().position(|d| d == word);
    let order: Vec<_> = scene.iter().map(|w| at(&window, w).unwrap()).collect();
    assert!(order.is_sorted(), "{:?}", window.drawn);
    assert!(render.iter().all(|w| !window.says(w)));
    assert!(!window.says("Settings"));

    window.click(RENDER_TAB);
    assert!(render.iter().all(|w| window.says(w)), "{:?}", window.drawn);
    assert!(scene.iter().all(|w| !window.says(w)));
    window.click(SCENE_TAB);
    assert!(scene.iter().all(|w| window.says(w)));
}

#[test]
fn all_fits_the_smallest_window_with_a_running_render() {
    let dims = [Dimension::Overworld, Dimension::Nether, Dimension::End];
    for dim in dims {
        let mut window = Window::new(dim);
        for tab in [SCENE_TAB, RENDER_TAB] {
            window.click(tab);
            let end = window.list_top + RUNNING_LINE;
            assert!(end <= SIDE.bottom(), "{dim:?} {end}");
            assert!(window.drawn.iter().any(|d| d.starts_with("Render, about")));
        }
    }
}

#[test]
fn tab_goes_through_the_tabs_first_and_enter_and_space_choose() {
    let mut window = Window::new(Dimension::Overworld);
    assert_eq!(window.press(Key::Tab), Some(tab_id("Scene")));
    assert_eq!(window.press(Key::Tab), Some(tab_id("Render")));
    let look = |i: usize| egui::Id::unique(("look", i));
    assert_eq!(window.press(Key::Tab), Some(look(0)));
    assert_eq!(window.press(Key::Tab), Some(look(1)));
    assert_eq!(window.press(Key::Tab), Some(look(2)));
    assert_eq!(window.press(Key::Tab), Some(look(3)));
    let path = egui::Id::unique(("switch", switch::SHOW_IN_VIEW));
    assert_eq!(window.press(Key::Tab), Some(path));

    let mut window = Window::new(Dimension::Overworld);
    window.press(Key::Tab);
    window.press(Key::Tab);
    window.press(Key::Enter);
    assert_eq!(chosen(&window.ctx), SideTab::Render);
    window.press(Key::ArrowLeft);
    assert_eq!(chosen(&window.ctx), SideTab::Scene);
    window.press(Key::ArrowRight);
    assert_eq!(chosen(&window.ctx), SideTab::Render);
    let mut window = Window::new(Dimension::Overworld);
    window.press(Key::Tab);
    window.press(Key::Tab);
    window.press(Key::Space);
    assert_eq!(chosen(&window.ctx), SideTab::Render);
}

#[test]
fn the_tab_is_kept_while_the_program_runs() {
    let mut window = Window::new(Dimension::Overworld);
    assert_eq!(chosen(&window.ctx), SideTab::Scene);
    window.click(RENDER_TAB);
    // Another world has a column of its own, in the same window.
    window.settings = BoxSettings::default();
    window.fields = OutputFields::default();
    window.frame(Vec::new());
    assert!(window.says("Resolution"));
}

#[test]
fn a_typed_number_is_taken_when_the_tab_changes() {
    let mut window = Window::new(Dimension::Overworld);
    window.click(RENDER_TAB);
    // The width's field.
    let space = spacing(SIDE.height());
    let top = SIDE.top() + space.tabs + space.top + space.field + space.field_gap;
    window.click(pos2(SIDE.left() + 136.0, top + space.field / 2.0));
    assert!(window.fields.editing());
    window.frame(vec![Event::Text("800".to_string())]);
    window.click(SCENE_TAB);
    assert!(!window.fields.editing());
    assert_eq!(window.settings.size.map(|s| s[0]), Some(800));
}

#[test]
fn with_the_quick_light_the_switch_of_the_view_rests_and_keeps_its_value() {
    let mut window = Window::new(Dimension::Overworld);
    let space = spacing(SIDE.height());
    let top = SIDE.top() + space.tabs + space.top;
    let row = top + space.look + space.look_gap + space.row / 2.0;
    let switch_at = pos2(SIDE.right() - 30.0, row);
    window.click(switch_at);
    assert!(switch::path_tracing(&window.ctx));
    // "Preview" is the left half of the row.
    window.click(pos2(SIDE.left() + 60.0, top + space.look / 2.0));
    assert_eq!(window.settings.look, Look::Preview);
    window.click(switch_at);
    assert!(switch::path_tracing(&window.ctx));
    // "Vibrant", the last word, is path traced too.
    window.click(pos2(SIDE.right() - 30.0, top + space.look / 2.0));
    assert_eq!(window.settings.look, Look::Vibrant);
    window.click(switch_at);
    assert!(!switch::path_tracing(&window.ctx));
}

#[test]
fn the_look_fancy_names_the_brightness_as_the_game_does() {
    let mut window = Window::new(Dimension::Overworld);
    assert!(!window.says("50%"));
    window.settings.look = Look::Fancy;
    window.frame(Vec::new());
    assert!(window.says("Fancy") && window.says("50%"));
    for (stops, said) in [(-3.0, "0%"), (3.0, "100%")] {
        window.settings.exposure = stops;
        window.frame(Vec::new());
        assert!(window.says(said), "{:?}", window.drawn);
    }
}

#[test]
fn with_the_quick_light_samples_and_noise_removal_rest() {
    let mut window = Window::new(Dimension::Overworld);
    window.settings.look = Look::Preview;
    window.click(RENDER_TAB);
    assert!(window.says("Samples") && window.says("1024"));
    let space = spacing(SIDE.height());
    let top = SIDE.top() + space.tabs + space.top + space.field + space.field_gap;
    let second = top + space.field + space.field_gap;
    window.click(pos2(SIDE.left() + 136.0, second + space.field / 2.0));
    assert!(!window.fields.editing());
    let noise = second + space.field + space.field_gap + space.row / 2.0;
    window.click(pos2(SIDE.right() - 30.0, noise));
    assert!(switch::remove_noise(&window.ctx));
    window.settings.look = Look::PathTracing;
    window.frame(Vec::new());
    window.click(pos2(SIDE.right() - 30.0, noise));
    assert!(!switch::remove_noise(&window.ctx));
}

/// The column's rows and button, `high`, with the pointer at `at`; also where the queue's list
/// begins.
fn column(high: f32, at: Option<Pos2>) -> (Rows, f32) {
    let space = spacing(high);
    let side = Rect::from_min_size(pos2(480.0, 48.0), egui::vec2(320.0, high));
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::fonts::system_fonts().unwrap());
    let mut got = (Rows::default(), 0.0);
    for _ in 0..2 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, side.max)),
            events: at.map(Event::PointerMoved).into_iter().collect(),
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(raw, |root| {
            let bounds = SceneBox {
                min: [0, 0, 0],
                max: [64, 64, 64],
            };
            let mut settings = BoxSettings::default();
            let scene = settings.scene("w", Dimension::Overworld, bounds);
            let view = View {
                side,
                space,
                dim: Dimension::Overworld,
                scene: &scene,
                folder: None,
            };
            let drawn = &mut Vec::new();
            let fields = &mut OutputFields::default();
            let rows = ui(root, &view, &mut settings, fields, drawn);
            let said = Some(estimate(1e7, [1920, 1080], 1024));
            let below = preview_column::below(root, side, rows.bottom, space, said, None, drawn);
            got = (rows, below.list_top);
        });
        output.textures_delta.clear();
    }
    got
}

#[test]
fn the_picture_stands_above_the_row_where_the_column_is_high_enough() {
    // The running row of a high window, with its picture, bar and buttons.
    const RUNNING: f32 = 113.0;
    // The column of a window of 1280 x 800.
    for high in [748.0, 752.0] {
        assert!(preview_column::picture_fits(high));
        let (rows, list_top) = column(high, None);
        let (rect, look) = rows.sample.unwrap();
        assert_eq!((rect.top(), look), (48.0 + 52.0, Look::PathTracing));
        let spare = 48.0 + high - list_top - RUNNING;
        assert!(spare >= 0.0, "{spare}");
    }
    assert!(column(747.0, None).0.sample.is_none());
}

#[test]
fn without_room_the_picture_is_a_box_beside_the_row_under_the_pointer() {
    let space = spacing(SIDE.height());
    let row = SIDE.top() + space.tabs + space.top + space.look / 2.0;
    assert!(column(SIDE.height(), None).0.sample.is_none());
    let (rows, _) = column(SIDE.height(), Some(pos2(SIDE.left() + 60.0, row)));
    let (rect, look) = rows.sample.unwrap();
    assert_eq!(look, Look::Preview);
    assert_eq!(rect.right(), SIDE.left() - 6.0);
}

#[test]
fn all_fits_the_lowest_window_with_the_full_spacing() {
    let space = spacing(620.0);
    assert!(!space.compact);
    let side = Rect::from_min_max(pos2(480.0, 48.0), pos2(800.0, 668.0));
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::fonts::system_fonts().unwrap());
    let mut list_top = 0.0;
    let mut output = ctx.run_ui(RawInput::default(), |root| {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [64, 64, 64],
        };
        let mut settings = BoxSettings::default();
        let scene = settings.scene("w", Dimension::Overworld, bounds);
        let view = View {
            side,
            space,
            dim: Dimension::Overworld,
            scene: &scene,
            folder: None,
        };
        let drawn = &mut Vec::new();
        let rows = ui(
            root,
            &view,
            &mut settings,
            &mut OutputFields::default(),
            drawn,
        );
        let said = Some(estimate(1e7, [1920, 1080], 1024));
        let below = preview_column::below(root, side, rows.bottom, space, said, None, drawn);
        list_top = below.list_top;
    });
    output.textures_delta.clear();
    assert!(list_top + RUNNING_LINE <= side.bottom(), "{list_top}");
}

#[test]
fn with_the_360_picture_the_field_of_view_and_the_blur_keep_their_values() {
    let mut window = Window::new(Dimension::Overworld);
    window.settings.fov = Some(70.0);
    window.settings.blur = 0.4;
    window.settings.size = Some([800, 600]);
    window.click(RENDER_TAB);
    let space = spacing(SIDE.height());
    let row = SIDE.top() + space.tabs + space.top + space.field / 2.0;
    // "360" is the right part of the row.
    window.click(pos2(SIDE.right() - 40.0, row));
    assert!(window.settings.panorama && window.says("4096") && window.says("2048"));
    window.click(SCENE_TAB);
    assert!(window.says("70\u{b0}") && window.says("40%"));
    window.click(RENDER_TAB);
    window.click(pos2(SIDE.left() + 120.0, row));
    assert!(!window.settings.panorama && window.says("800") && window.says("600"));
}

#[test]
fn the_sunbeams_are_a_row_under_the_blur_where_there_is_a_sun() {
    for dim in [Dimension::Nether, Dimension::End] {
        assert!(!Window::new(dim).says("Sunbeams"));
    }
    let mut window = Window::new(Dimension::Overworld);
    assert!(window.says("Sunbeams"));
    // Tab goes on from "Blur" to it, and the arrows move it.
    let id = |name: &'static str| egui::Id::unique(name);
    let mut at = None;
    for _ in 0..30 {
        let next = window.press(Key::Tab);
        if next == Some(id("sunbeams")) {
            break;
        }
        at = next;
    }
    assert_eq!(at, Some(id("blur")));
    window.press(Key::ArrowRight);
    assert_eq!(window.settings.sunbeams, 0.01);
    assert!(window.says("1%"));
    // The quick light has none: the row rests and keeps its value.
    for look in [Look::Preview, Look::Fancy] {
        window.settings.look = look;
        window.frame(Vec::new());
        window.press(Key::ArrowRight);
        assert!(window.says("Sunbeams") && window.says("1%"));
        assert_eq!(window.settings.sunbeams, 0.01);
    }
}
