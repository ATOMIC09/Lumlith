//! What is drawn around and over the wall: an opened world's screen and the held folder or
//! scene file.

use std::path::PathBuf;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, Sense, Stroke, TextFormat,
    pos2, vec2,
};

use crate::file_list::is_world_file;
use crate::focus::{self, Region};
use crate::fonts::{SEMIBOLD, regular, semibold};
use crate::opening::ONE_AT_A_TIME;
use crate::scene_open::is_scene_file;
use crate::text::shown;
use crate::wall::dashed;
use crate::{pixels, text, theme};

/// Said of what is held over the window and cannot be opened.
const NOT_OPENED: &str = "This is not a world or scene file";

/// What the top bar of an opened world leaves and tells.
pub struct WorldScreen {
    /// The back arrow was clicked.
    pub back: bool,
    /// The top bar.
    pub bar: Rect,
    /// The room below the bar and its line.
    pub below: Rect,
}

/// The screen of an opened world, but for its name.
pub fn world_screen(ui: &mut egui::Ui) -> WorldScreen {
    let screen = ui.max_rect();
    let ppp = ui.ctx().pixels_per_point();
    let button = Rect::from_min_size(screen.min + vec2(8.0, 8.0), vec2(32.0, 32.0));
    let back = ui.interact(button, egui::Id::unique("back"), Sense::click());
    focus::stop(ui.ctx(), Region::Bar, back.id, button);

    ui.painter().rect_filled(screen, 0.0, theme::BACKGROUND);
    let (bar, below) = top_bar(ui);
    let painter = ui.painter();
    if back.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(button, 3.0, theme::BUTTON);
    }
    let corner = button.min + vec2(8.0, 8.0);
    arrow(
        painter,
        pos2(pixels::edge(ppp, corner.x), pixels::edge(ppp, corner.y)),
    );
    WorldScreen {
        back: back.clicked(),
        bar,
        below,
    }
}

/// Draws the top bar and its line; returns the bar and the room below the line.
pub fn top_bar(ui: &egui::Ui) -> (Rect, Rect) {
    let (bar, line, below) = bar_rooms(ui.max_rect(), ui.ctx().pixels_per_point());
    ui.painter().rect_filled(bar, 0.0, theme::BAR);
    ui.painter().rect_filled(line, 0.0, theme::LINE);
    (bar, below)
}

/// The top bar, its line and the room below them on a screen.
pub fn bar_rooms(screen: Rect, ppp: f32) -> (Rect, Rect, Rect) {
    let height = pixels::edge(ppp, theme::BAR_HEIGHT);
    let bar = Rect::from_min_size(screen.min, vec2(screen.width(), height));
    let line = vec2(bar.width(), pixels::width(ppp, 1.0));
    let line = Rect::from_min_size(bar.left_bottom(), line);
    let below = Rect::from_min_max(line.left_bottom(), screen.max);
    (bar, line, below)
}

/// What an opened world shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// The map.
    Map,
    /// The world seen from above at an angle.
    Iso,
    /// The box in 3D.
    Preview,
}

/// Space between two of the tabs' words.
const BETWEEN: f32 = 20.0;

/// The tabs' words.
const TABS: [(Tab, &str); 3] = [
    (Tab::Map, "Map"),
    (Tab::Iso, "Isometric"),
    (Tab::Preview, "3D"),
];

/// The room of each word: that of the semibold one, so that nothing moves with the choice.
fn word_widths<T>(painter: &egui::Painter, words: &[(T, &str)]) -> Vec<f32> {
    let width = |&(_, word): &(T, &str)| {
        let galley = painter.layout_no_wrap(word.to_string(), semibold(14.0), theme::TEXT);
        galley.size().x.ceil()
    };
    words.iter().map(width).collect()
}

/// How wide the tabs of `words` are together.
pub fn words_width<T>(painter: &egui::Painter, words: &[(T, &str)]) -> f32 {
    let gaps = BETWEEN * words.len().saturating_sub(1) as f32;
    word_widths(painter, words).iter().sum::<f32>() + gaps
}

/// How wide the tabs of an opened world are together.
pub fn tabs_width(painter: &egui::Painter) -> f32 {
    words_width(painter, &TABS)
}

/// The id of the tab that says `word`.
pub fn tab_id(word: &str) -> egui::Id {
    egui::Id::unique(word)
}

/// The tabs of an opened world in the top bar, from `left` on; returns the one clicked.
pub fn tabs(
    ui: &mut egui::Ui,
    bar: Rect,
    left: f32,
    chosen: Tab,
    drawn: &mut Vec<String>,
) -> Option<Tab> {
    word_tabs(ui, bar, left, &TABS, chosen, drawn)
}

/// Tabs of `words` in the top bar, from `left` on; returns the one chosen by a click or an
/// arrow.
pub fn word_tabs<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    bar: Rect,
    left: f32,
    words: &[(T, &str)],
    chosen: T,
    drawn: &mut Vec<String>,
) -> Option<T> {
    let widths = word_widths(ui.painter(), words);
    let top = bar.center().y - 16.0;
    let mut left = left;
    let mut clicked = None;
    for (i, (&(tab, word), &width)) in words.iter().zip(&widths).enumerate() {
        let slot = Rect::from_min_size(pos2(left, top), vec2(width, 32.0));
        left = slot.right() + BETWEEN;
        let id = |i: usize| tab_id(words[i].1);
        let response = ui.interact(slot, id(i), Sense::click());
        // The words have no shape of their own, so the line keeps off their letters.
        let around = slot.expand2(vec2(6.0, 0.0));
        focus::stop(ui.ctx(), Region::Bar, response.id, around);
        let step = focus::arrows(ui, response.id, focus::ACROSS);
        let last = words.len() as i32 - 1;
        let to = focus::stepped(i as i32, step, [1, 1], (0, last)) as usize;
        if to != i {
            ui.memory_mut(|m| m.request_focus(id(to)));
            clicked = Some(words[to].0);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            clicked = Some(tab);
        }
        let (font, colour) = if tab == chosen {
            (semibold(14.0), theme::ACCENT)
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
    clicked
}

/// The world's name in the top bar, beside the back arrow and cut before `end`.
pub fn world_name(ui: &egui::Ui, bar: Rect, name: &str, end: f32, drawn: &mut Vec<String>) {
    let painter = ui.painter();
    // The back arrow and the room around it.
    let left = bar.left() + 48.0;
    let galley = one_line(painter, name, 15.0, end - left);
    let at = pos2(left, bar.center().y);
    text::galley(painter, at, Align::Min, galley, theme::TEXT);
    drawn.push(name.to_string());
}

/// An arrow to the left in a 16 x 16 field at `at`, with round ends.
fn arrow(painter: &egui::Painter, at: Pos2) {
    let stroke = Stroke::new(1.6, theme::TEXT);
    let point = |x, y| at + vec2(x, y);
    let lines = [
        [point(14.0, 8.0), point(2.0, 8.0)],
        [point(7.0, 3.0), point(2.0, 8.0)],
        [point(2.0, 8.0), point(7.0, 13.0)],
    ];
    for ends in lines {
        painter.line_segment(ends, stroke);
        for end in ends {
            painter.circle_filled(end, stroke.width / 2.0, stroke.color);
        }
    }
}

/// One line of semibold text, cut with `…` at `width`.
pub fn one_line(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = FontId::new(size, FontFamily::Name(SEMIBOLD.into()));
    let mut job = LayoutJob::single_section(
        shown(text).into_owned(),
        TextFormat::simple(font, theme::TEXT),
    );
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// What dropping the held folders would do.
fn held_text(held: &[PathBuf]) -> String {
    match held {
        [one] if project::is_world(one) || is_scene_file(one) || is_world_file(one) => {
            let name = one.file_name().unwrap_or(one.as_os_str());
            format!("Open {}", name.to_string_lossy())
        }
        [_] => NOT_OPENED.to_string(),
        _ => ONE_AT_A_TIME.to_string(),
    }
}

/// Darkens the window while folders or files are held over it and says what a drop would do.
pub fn held_folders(ui: &egui::Ui, held: &[PathBuf], drawn: &mut Vec<String>) {
    let screen = ui.max_rect();
    let painter = ui.painter();
    let shade = Color32::from_black_alpha((theme::DROP_SHADE * 255.0).round() as u8);
    painter.rect_filled(screen, 0.0, shade);
    let line = pixels::width(ui.ctx().pixels_per_point(), 1.0);
    dashed(
        painter,
        screen.shrink(16.0),
        Stroke::new(line, theme::ACCENT),
    );
    let words = held_text(held);
    let galley = one_line(painter, &words, 28.0, screen.width() - 64.0);
    text::galley(painter, screen.center(), Align::Center, galley, theme::TEXT);
    drawn.push(words);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_drop_would_do() {
        let dir = std::env::temp_dir().join(format!("lumlith-gui-held-{}", std::process::id()));
        let world = dir.join("made-up");
        std::fs::create_dir_all(world.join("db")).unwrap();
        assert_eq!(held_text(std::slice::from_ref(&world)), NOT_OPENED);
        std::fs::write(world.join("level.dat"), b"x").unwrap();
        assert_eq!(held_text(std::slice::from_ref(&world)), "Open made-up");
        assert_eq!(held_text(&[world.clone(), world]), ONE_AT_A_TIME);
        let scene = dir.join("view.json");
        assert_eq!(held_text(std::slice::from_ref(&scene)), NOT_OPENED);
        std::fs::write(&scene, b"x").unwrap();
        assert_eq!(held_text(&[scene]), "Open view.json");
        let zip = dir.join("backups.ZIP");
        std::fs::write(&zip, b"x").unwrap();
        assert_eq!(held_text(&[zip]), "Open backups.ZIP");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
