//! The wall of worlds: drawing, pointer, keyboard focus and scrolling.

pub mod tabs;
mod tile;

use std::collections::HashSet;
use std::time::SystemTime;

use eframe::egui::{
    self, Align, Color32, CursorIcon, Id, Key, Painter, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};

use crate::choose::{self, Choose, Which};
use crate::layout::{Wall, layout, listed};
use crate::opening::Tile;
use crate::pictures::Pictures;
use crate::scan::Item;
use crate::{focus, pixels, text, theme};

/// What is going on with one tile.
#[derive(Clone, Copy)]
pub enum Mark<'a> {
    /// Nothing: all tiles react.
    Free,
    /// The world of this tile is opening.
    Opening(&'a Tile),
    /// This tile shows why its world did not open.
    Failed(&'a Tile, &'a str),
    /// A world is opening from a tile that another tab shows.
    Elsewhere,
}

/// What the wall keeps between frames.
#[derive(Default)]
pub struct WallView {
    scroll: f32,
    focus: Option<usize>,
    /// The marked tile that has been scrolled into view.
    revealed: Option<Tile>,
    /// The worlds were looked for in the game's own folders.
    game_folders: bool,
    /// The wall of a file's worlds, which has no drop tile.
    listed: bool,
}

impl WallView {
    /// A wall of worlds looked for in the game's own folders or, if not `game_folders`, in
    /// one that was given.
    pub fn new(game_folders: bool) -> WallView {
        WallView {
            game_folders,
            ..WallView::default()
        }
    }

    /// The wall of the worlds of a file.
    pub fn listed() -> WallView {
        WallView {
            listed: true,
            ..WallView::default()
        }
    }

    fn layout(&self, worlds: usize, screen: Rect) -> Wall {
        let arrange = if self.listed { listed } else { layout };
        arrange(worlds, screen.width(), screen.height())
    }

    /// Moves the focus by the arrows and the page by the wheel; returns the world to open.
    /// While `busy`, only the page moves. While `covered` by the panel over the wall, only
    /// Enter and Space count. Tab is not read here: see [`WallView::set_focus`].
    pub fn input(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        items: &[Item],
        busy: bool,
        covered: bool,
    ) -> Option<usize> {
        let wall = self.layout(items.len(), screen);
        let tiles = &wall.tiles[..items.len()];
        let (presses, wheel, click) = ctx.input(|i| {
            let presses: Vec<Key> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
                .collect();
            let click = i
                .pointer
                .primary_clicked()
                .then(|| i.pointer.interact_pos())
                .flatten();
            (presses, i.smooth_scroll_delta().y, click)
        });
        let (wheel, click) = if covered {
            (0.0, None)
        } else {
            (wheel, click.filter(|&at| screen.contains(at)))
        };
        self.scroll -= wheel;
        // A focused tab takes the arrows across for itself.
        let on_tab = ctx.memory(|m| m.focused()).is_some_and(tabs::is_tab);
        let mut open = None;
        for key in presses {
            if busy {
                break;
            }
            if matches!(key, Key::Enter | Key::Space) {
                // A focused control takes them for itself.
                if ctx.memory(|m| m.focused()).is_none() {
                    open = open.or(self.focus.filter(|&f| f < items.len()));
                }
                continue;
            }
            if covered || (on_tab && focus::ACROSS.contains(&key)) {
                continue;
            }
            let Some(next) = next_focus(tiles, self.focus, key) else {
                continue;
            };
            ctx.memory_mut(|m| {
                if let Some(held) = m.focused() {
                    m.surrender_focus(held);
                }
            });
            self.focus = Some(next);
            self.show_tile(tiles[next], screen.height());
        }
        self.clamp(&wall, screen.height());
        if let (false, Some(at)) = (busy, click) {
            let offset = screen.min.to_vec2() - vec2(0.0, self.scroll);
            open = tiles
                .iter()
                .position(|t| t.translate(offset).contains(at))
                .or(open);
        }
        open.filter(|&i| !items[i].world.too_old())
    }

    /// The focused world's tile.
    pub fn focus(&self) -> Option<usize> {
        self.focus
    }

    /// Focuses a world's tile, or none, and scrolls it into view.
    pub fn set_focus(&mut self, focus: Option<usize>, screen: Rect, worlds: usize) {
        self.focus = focus;
        if let Some(focus) = focus.filter(|&f| f < worlds) {
            let wall = self.layout(worlds, screen);
            self.show_tile(wall.tiles[focus], screen.height());
            self.clamp(&wall, screen.height());
        }
    }

    /// Keeps the focus on its world when the list changes.
    pub fn relist(&mut self, old: &[Item], new: &[Item]) {
        self.focus = self
            .focus
            .and_then(|f| old.get(f))
            .and_then(|o| new.iter().position(|n| n.world.path == o.world.path));
    }

    /// Goes to another tab: from its top, with the focus on its world if that is there.
    pub fn switch(&mut self, old: &[Item], new: &[Item]) {
        self.relist(old, new);
        self.scroll = 0.0;
        self.revealed = None;
    }

    fn show_tile(&mut self, tile: Rect, height: f32) {
        self.scroll = self.scroll.min(tile.min.y).max(tile.max.y - height);
    }

    fn clamp(&mut self, wall: &Wall, height: f32) {
        self.scroll = self
            .scroll
            .clamp(0.0, (wall.height - height).max(0.0))
            .round();
    }

    /// Draws the wall over the whole of `ui` and notes its texts in `drawn`; `covered` is
    /// what lies over it and hides the pointer from it. True while something is still changing.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        items: &[Item],
        pictures: &Pictures,
        mark: Mark<'_>,
        covered: Option<Rect>,
        choose: &mut Choose,
        drawn: &mut Vec<String>,
    ) -> bool {
        let screen = ui.max_rect();
        let wall = self.layout(items.len(), screen);
        let ctx = ui.ctx().clone();

        let marked = match mark {
            Mark::Free | Mark::Elsewhere => None,
            Mark::Opening(tile) | Mark::Failed(tile, _) => {
                // A world that left the list has only the drop tile left.
                let index = match tile {
                    Tile::World(path) => items.iter().position(|i| i.world.path == *path),
                    Tile::Drop => None,
                };
                let drop = (!self.listed).then_some(items.len());
                index.or(drop).map(|index| (tile, index))
            }
        };
        if let Some((tile, index)) = marked
            && self.revealed.as_ref() != Some(tile)
        {
            self.show_tile(wall.tiles[index], screen.height());
        }
        self.revealed = marked.map(|(tile, _)| tile.clone());
        self.clamp(&wall, screen.height());

        let ppp = ctx.pixels_per_point();
        let painter = ui.painter();
        painter.rect_filled(screen, 0.0, theme::BACKGROUND);
        let offset = screen.min.to_vec2() - vec2(0.0, self.scroll);
        let pointer = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|&p| screen.contains(p) && !covered.is_some_and(|c| c.contains(p)));
        let now = ctx.input(|i| i.time);
        let mut changing =
            ctx.input(|i| i.is_scrolling() || i.smooth_scroll_delta() != egui::Vec2::ZERO);
        let opening = matches!(mark, Mark::Opening(_) | Mark::Elsewhere);
        let fade = ctx.animate_bool_with_time(Id::unique("fade"), opening, theme::HOVER_SECONDS);
        changing |= fade != f32::from(u8::from(opening));
        // The chosen tile is not faded, also while the others fade back in.
        let shade = theme::BACKGROUND.gamma_multiply(fade * (1.0 - theme::FADED));
        let chosen = marked.map(|(_, index)| index);
        let today = SystemTime::now();
        let twins = twin_names(items);

        for (index, item) in items.iter().enumerate() {
            // On pixels, so that picture, shade and line share their edges.
            let rect = pixels::rect(ppp, wall.tiles[index].translate(offset));
            if !rect.intersects(screen) {
                continue;
            }
            // A world too old to be read reacts to nothing but the keyboard focus, which has
            // to be seen wherever the arrows take it.
            let too_old = item.world.too_old();
            let hovered = !opening && !too_old && pointer.is_some_and(|p| rect.contains(p));
            if hovered {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let lit = !opening && (hovered || self.focus == Some(index));
            let light =
                ctx.animate_bool_with_time(Id::unique(("tile", index)), lit, theme::HOVER_SECONDS);
            changing |= light != f32::from(u8::from(lit));

            painter.rect_filled(rect, theme::CORNER, theme::TILE);
            let picture = item.world.picture.as_deref().and_then(|p| pictures.get(p));
            if let Some(picture) = picture {
                let alpha = (((now - picture.since) as f32) / theme::FADE_SECONDS).clamp(0.0, 1.0);
                if alpha < 1.0 {
                    changing = true;
                    ctx.request_repaint();
                }
                tile::picture(painter, rect, picture, alpha);
            }
            if too_old {
                let dim = theme::BACKGROUND.gamma_multiply(1.0 - theme::TOO_OLD);
                painter.rect_filled(rect, theme::CORNER, dim);
            }
            let failed = match mark {
                Mark::Failed(_, message) if chosen == Some(index) => Some(message),
                _ => None,
            };
            if let Some(message) = failed {
                tile::error(painter, rect, message);
                drawn.push(message.to_string());
            } else {
                painter.add(tile::gradient(rect, egui::lerp(0.78..=0.62, light)));
                let here = opening && chosen == Some(index);
                let twin = twins.contains(tile::shown_name(&item.world));
                let under = tile::under_line(&item.world, here, item.in_game, twin, today);
                tile::texts(painter, rect, &item.world, index == 0, under, drawn);
            }
            if light > 0.0 {
                painter.rect_stroke(
                    rect,
                    theme::CORNER,
                    Stroke::new(
                        pixels::width(ppp, theme::FOCUS_LINE),
                        theme::ACCENT.gamma_multiply(light),
                    ),
                    StrokeKind::Inside,
                );
            }
            if chosen != Some(index) {
                painter.rect_filled(rect, theme::CORNER, shade);
            } else if opening {
                progress(painter, rect, now);
            }
        }

        let drop = (!self.listed).then(|| wall.tiles[items.len()].translate(offset));
        // A list has none and is never empty.
        let Some(drop) = drop.map(|drop| pixels::rect(ppp, drop)) else {
            if opening {
                ctx.request_repaint();
            }
            return changing;
        };
        if items.is_empty() && marked.is_none() {
            let painter = painter.clone();
            frame(&painter, drop);
            let says = none_text(self.game_folders);
            let quiet = Some(OR_DROP);
            choose::prompt(ui, drop, says, Which::Worlds, quiet, choose, covered, drawn);
        } else if drop.intersects(screen) {
            let here = chosen == Some(items.len());
            match mark {
                Mark::Failed(_, message) if here => {
                    drop_tile(painter, drop, message, theme::TEXT);
                    drawn.push(message.to_string());
                }
                _ => {
                    let text = if here { "Opening" } else { DROP };
                    drop_tile(painter, drop, text, theme::QUIET);
                    drawn.push(text.to_string());
                }
            }
            if !here {
                painter.rect_filled(drop, theme::CORNER, shade);
            } else if opening {
                progress(painter, drop, now);
            }
        }
        if opening {
            ctx.request_repaint();
        }
        changing
    }
}

/// The names that more than one world of the list has.
fn twin_names(items: &[Item]) -> HashSet<&str> {
    let mut seen = HashSet::new();
    items
        .iter()
        .map(|item| tile::shown_name(&item.world))
        .filter(|&name| !seen.insert(name))
        .collect()
}

/// What the drop tile asks for.
const DROP: &str = "Drop a world, .mcworld, .zip or scene file here";
/// The same where the tile also has the button for the worlds' folder.
const OR_DROP: &str = "or drop a world, .mcworld, .zip or scene file here";

/// What the wall without any world says, with where they were looked for.
fn none_text(game_folders: bool) -> &'static str {
    if game_folders {
        "No worlds found in Minecraft's folders."
    } else {
        "No worlds found."
    }
}

/// An accent part that runs along the lower edge of a tile; the length of the wait is unknown.
pub(crate) fn progress(painter: &Painter, rect: Rect, now: f64) {
    let length = rect.width() * 0.3;
    let along = (now * 0.8).fract() as f32;
    let left = rect.left() - length + along * (rect.width() + length);
    let high = pixels::width(painter.ctx().pixels_per_point(), theme::PROGRESS_HEIGHT);
    let part = Rect::from_min_max(
        pos2(left, rect.bottom() - high),
        pos2(left + length, rect.bottom()),
    );
    painter.rect_filled(part.intersect(rect), 0.0, theme::ACCENT);
}

/// The tile an arrow moves the focus to; `None` if it does not move it.
fn next_focus(tiles: &[Rect], focus: Option<usize>, key: Key) -> Option<usize> {
    let count = tiles.len();
    let way = match key {
        Key::ArrowLeft => vec2(-1.0, 0.0),
        Key::ArrowRight => vec2(1.0, 0.0),
        Key::ArrowUp => vec2(0.0, -1.0),
        Key::ArrowDown => vec2(0.0, 1.0),
        _ => return None,
    };
    if count == 0 {
        return None;
    }
    let Some(from) = focus.filter(|&f| f < count) else {
        return Some(0);
    };
    let here = tiles[from];
    let across = vec2(way.y.abs(), way.x.abs());
    // Tiles that lie that way: the nearest first, then the one most in line.
    let rank = |i: usize| {
        let there = tiles[i];
        let step = if way.x + way.y > 0.0 {
            (there.min.to_vec2() - here.max.to_vec2()).dot(way)
        } else {
            (there.max.to_vec2() - here.min.to_vec2()).dot(way)
        };
        let beside = (there.center() - here.center()).dot(across).abs();
        let shared = there.max.to_vec2().dot(across) > here.min.to_vec2().dot(across)
            && there.min.to_vec2().dot(across) < here.max.to_vec2().dot(across);
        (step >= 0.0 && shared).then_some((step, beside))
    };
    (0..count)
        .filter(|&i| i != from)
        .filter_map(|i| rank(i).map(|r| (r, i)))
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))
        .map(|(_, i)| i)
}

/// The dashed line inside the drop tile's edge; returns what it goes around.
fn frame(painter: &Painter, rect: Rect) -> Rect {
    // Half the line in, so that it covers whole pixels.
    let ppp = painter.ctx().pixels_per_point();
    let line = pixels::width(ppp, 1.0);
    let inner = pixels::rect(ppp, rect.shrink(8.0)).shrink(line / 2.0);
    dashed(painter, inner, Stroke::new(line, theme::DASHED));
    inner
}

/// A dashed line inside the edge and the text in the middle.
fn drop_tile(painter: &Painter, rect: Rect, text: &str, colour: Color32) {
    let inner = frame(painter, rect);
    let galley = tile::wrapped(
        painter,
        text,
        colour,
        inner.width() - 16.0,
        inner.height(),
        egui::Align::Center,
    );
    // A centred job is laid out around its own middle.
    let middle = pos2(rect.center().x, rect.center().y);
    text::galley(painter, middle, Align::Center, galley, colour);
}

/// A dashed line around `rect`.
pub fn dashed(painter: &Painter, rect: Rect, stroke: Stroke) {
    let path = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    painter.extend(Shape::dashed_line(&path, stroke, 6.0, 4.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_wall_says_where_worlds_were_looked_for() {
        assert_eq!(none_text(true), "No worlds found in Minecraft's folders.");
        assert_eq!(none_text(false), "No worlds found.");
    }

    #[test]
    fn names_shown_twice_are_found_trimmed_or_from_the_folder() {
        let item = |folder: &str, name: Option<&str>| Item {
            world: project::WorldEntry {
                folder: folder.to_string(),
                name: name.map(str::to_string),
                path: folder.into(),
                changed: None,
                picture: None,
                edition: project::Edition::Java,
                saved_by: None,
            },
            in_game: false,
            picture_date: None,
        };
        let items = [
            item("a", Some("Town")),
            item("b", Some("Town ")),
            item("Farm", None),
            item("d", Some("Farm")),
            item("e", Some("Cave")),
        ];
        assert_eq!(twin_names(&items), HashSet::from(["Town", "Farm"]));
    }

    #[test]
    fn arrows_move_the_focus() {
        let tiles = &layout(5, 1600.0, 1000.0).tiles[..5];
        assert_eq!(next_focus(tiles, None, Key::ArrowDown), Some(0));
        assert_eq!(next_focus(tiles, Some(0), Key::Enter), None);
        let right = next_focus(tiles, Some(0), Key::ArrowRight).unwrap();
        assert!(tiles[right].left() > tiles[0].right());
        assert_eq!(next_focus(tiles, Some(right), Key::ArrowLeft), Some(0));
        assert_eq!(next_focus(tiles, Some(0), Key::ArrowLeft), None);
        let down = next_focus(tiles, Some(0), Key::ArrowDown).unwrap();
        assert!(tiles[down].top() > tiles[0].bottom());
    }
}
