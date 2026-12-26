//! The top bar of the first screen: the program's name and the panel under it with the version,
//! the source, the licences, the look for updates, the two folders and the map cache, and "Open
//! scene" at the
//! right end. Also the keys and clicks of that screen, which the panel and the wall share.

mod fetch;
mod notes;
mod page;
mod release;

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::epaint::PathShape;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, ColorImage, CursorIcon, Galley, Id, Key, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, TextFormat, TextureHandle, TextureOptions, pos2, vec2,
};

use crate::choose::{Choose, From, Which};
use crate::focus::{self, Keys, Region};
use crate::fonts::{regular, semibold};
use crate::help::{REPORT_WORDS, report_address};
use crate::newer::{CURRENT as VERSION, Newer, State};
use crate::open_file::{open_address, open_file};
use crate::saving::Saving;
use crate::scan::Item;
use crate::self_update::{After, Failure};
use crate::wall::WallView;
use crate::{icon, pixels, switch, text, theme};

pub use fetch::{Given, Notes};

/// The source's address, set by the build script; empty or unset when there is none.
const SOURCE: Option<&str> = option_env!("LUMLITH_SOURCE_ADDRESS");
/// Said under the button that deletes the map cache.
const FREE_HINT: &str = "Each map is drawn again when you next open its world";
/// Said under the cross after a chosen folder.
const BACK_HINT: &str = "Back to automatic";
/// Said under the folder button.
const FOLDER_HINT: &str = "Open folder";
/// The label after the name while a newer version is known.
const NEW_VERSION: &str = "New version";
/// The label there while no game is found, which matters more.
const NO_GAME: &str = "Game not found";
/// The value of the game folder's row then.
const CHOOSE_GAME: &str = "Not found, choose";
/// What that row says of a chosen folder that will not do; shorter than [`crate::choose::NO_TEXTURES`].
const NO_TEXTURES_THERE: &str = "No Minecraft textures there";
/// What the switch for the look at start says.
const UPDATES: &str = "Look for updates at start";

/// What the bar says after an update that did not work.
const UPDATE_FAILED: &str = "The update did not work";

/// The panel's width.
const WIDTH: f32 = 348.0;
/// Space inside the panel's border.
const PADDING: f32 = 8.0;
/// Height of a row.
const ROW: f32 = 38.0;
/// Space from a row's ends to what it says.
const INSET: f32 = 10.0;

/// What is known of the size of the map caches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cache {
    /// Being measured or deleted.
    Unknown,
    /// The bytes of the cache files; `None` when there are none.
    Known(Option<u64>),
}

/// What a press opens outside the window.
enum Outside {
    Address(String),
    CacheFolder,
}

/// The source's address the program was built with, if there is one.
pub fn source() -> Option<&'static str> {
    SOURCE.filter(|s| !s.is_empty())
}

/// What the first screen's input asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The world to open, as its place in the list.
    pub open: Option<usize>,
    /// A click below the bar, which takes an error away.
    pub click: bool,
    /// Escape, for the wall.
    pub escape: bool,
}

/// The name in the bar and its panel.
pub struct About {
    open: bool,
    /// The folder of all map caches.
    root: Option<PathBuf>,
    /// A script run, which opens nothing outside the window.
    scripted: bool,
    source: Option<&'static str>,
    cache: Cache,
    /// The size on its way from another thread.
    reply: Option<Receiver<Option<u64>>>,
    /// That thread deletes first.
    clearing: bool,
    /// Where the name's button and the panel were drawn last.
    name: Rect,
    panel: Rect,
    /// The program's icon, by its size in pixels.
    icons: Vec<(u32, TextureHandle)>,
    /// The program can install the newer release itself.
    pub can_update: bool,
    /// What the bar says of the update that started this program.
    pub notice: Option<After>,
    /// What went wrong with the last try, until the panel closes.
    failed: Option<Failure>,
    /// The button for an update was pressed.
    wants_update: bool,
    /// "What's new" has the place of the panel's content.
    page: bool,
    /// The changes of releases, which live as long as the program.
    pub notes: Notes,
    /// Gets the keyboard when it is next drawn: it is not on screen yet.
    focus_next: Option<Id>,
}

/// The id of the name's button.
fn name_id() -> Id {
    Id::unique("about name")
}

/// The id of a control of the panel.
fn id(what: &str) -> Id {
    Id::unique(("about", what))
}

/// A size as Windows counts it: whole MB, and GB with one digit from 10,000 MB on.
pub(crate) fn size_text(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    let whole = (bytes.saturating_add(MB / 2) / MB).max(1);
    if whole < 10_000 {
        format!("{whole} MB")
    } else {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    }
}

/// The id of "Open scene".
fn scene_id() -> Id {
    Id::unique("open scene")
}

/// A place Tab goes to on the first screen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    Name,
    Scene,
    Tile(usize),
}

/// Where Tab goes from `at` among the name, "Open scene" and the `count` world tiles. While a
/// world opens only the name can be chosen.
fn tab_stop(at: Option<Stop>, count: usize, busy: bool, back: bool) -> Stop {
    let buttons = if busy { 1 } else { 2 };
    let all = buttons + if busy { 0 } else { count };
    let at = at.map(|at| match at {
        Stop::Name => 0,
        Stop::Scene => 1,
        Stop::Tile(tile) => 2 + tile,
    });
    let next = match at.filter(|&at| at < all) {
        Some(at) if back => (at + all - 1) % all,
        Some(at) => (at + 1) % all,
        // Nothing has the focus.
        None if back => all - 1,
        None => 0,
    };
    match next {
        0 => Stop::Name,
        1 => Stop::Scene,
        tile => Stop::Tile(tile - buttons),
    }
}

impl About {
    /// A closed panel over the map caches in `root`.
    pub fn new(root: Option<PathBuf>, scripted: bool) -> About {
        About {
            open: false,
            root,
            scripted,
            source: source(),
            cache: Cache::Unknown,
            reply: None,
            clearing: false,
            name: Rect::NOTHING,
            panel: Rect::NOTHING,
            icons: Vec::new(),
            can_update: false,
            notice: None,
            failed: None,
            wants_update: false,
            page: false,
            notes: Notes::default(),
            focus_next: None,
        }
    }

    /// Takes the panel off the screen.
    pub fn close(&mut self) {
        self.open = false;
        self.panel = Rect::NOTHING;
        self.failed = None;
        self.page = false;
        self.focus_next = None;
    }

    /// Opens the panel.
    fn open(&mut self, ctx: &egui::Context) {
        self.open = true;
        // A deletion under way tells the size itself.
        if !self.clearing {
            self.measure(ctx, false);
        }
        ctx.request_repaint();
    }

    /// Opens the panel with the reason why there is no update.
    pub fn fail(&mut self, ctx: &egui::Context, failure: Failure) {
        self.open(ctx);
        self.page = false;
        self.failed = Some(failure);
    }

    /// Whether the button for an update was pressed since this was last asked.
    pub fn take_update(&mut self) -> bool {
        std::mem::take(&mut self.wants_update)
    }

    /// Gives the keyboard to the name.
    pub fn focus_name(&self, ctx: &egui::Context) {
        ctx.memory_mut(|m| m.request_focus(name_id()));
    }

    /// What the panel covers of the screen under it.
    pub fn covers(&self) -> Option<Rect> {
        self.open.then_some(self.panel)
    }

    /// Whether the panel still waits for the size of the caches.
    pub fn busy(&self) -> bool {
        self.open && (self.reply.is_some() || (self.page && self.notes.coming()))
    }

    /// The keys and clicks of the first screen, before it is drawn. `room` is where the wall
    /// is, `had_focus` whether a control had the focus before this frame's input.
    #[allow(clippy::too_many_arguments)]
    pub fn input(
        &mut self,
        ctx: &egui::Context,
        wall: &mut WallView,
        keys: &mut Keys,
        items: &[Item],
        room: Rect,
        busy: bool,
        had_focus: bool,
    ) -> Asked {
        let (escape, click) = ctx.input(|i| {
            let click = i.pointer.any_click().then(|| i.pointer.interact_pos());
            (i.key_pressed(Key::Escape), click.flatten())
        });
        if self.open {
            // Escape goes back from "What's new" to the panel.
            if escape && self.page {
                self.page = false;
                if had_focus && focus::by_keys(ctx) {
                    self.focus_next = Some(id(page::ROW_ID));
                }
                ctx.request_repaint();
                return Asked::default();
            }
            // Escape and a click elsewhere close the panel and do nothing more.
            if escape {
                self.close();
                // The focus was in the panel, and egui has taken it away.
                if had_focus && focus::by_keys(ctx) {
                    ctx.memory_mut(|m| m.request_focus(name_id()));
                }
                ctx.request_repaint();
                return Asked::default();
            }
            if click.is_some_and(|at| !self.panel.contains(at) && !self.name.contains(at)) {
                self.close();
                ctx.request_repaint();
                return Asked::default();
            }
            // Tab walks the panel: no tile stays marked beside it.
            if keys.tabbing() {
                wall.set_focus(None, room, items.len());
            }
            let open = wall.input(ctx, room, items, busy, true);
            if open.is_some() {
                self.close();
            }
            return Asked {
                open,
                ..Asked::default()
            };
        }
        for back in keys.take_tabs() {
            // Without a world the wall has the button for their folder where the tiles would be.
            let button = Which::Worlds.button().1;
            let at = if ctx.memory(|m| m.has_focus(button)) {
                Some(Stop::Tile(0))
            } else if ctx.memory(|m| m.has_focus(name_id())) {
                Some(Stop::Name)
            } else if ctx.memory(|m| m.has_focus(scene_id())) {
                Some(Stop::Scene)
            } else {
                wall.focus().map(Stop::Tile)
            };
            let next = tab_stop(at, items.len().max(1), busy, back);
            let tile = match next {
                Stop::Tile(tile) => Some(tile),
                _ => None,
            };
            wall.set_focus(tile, room, items.len());
            ctx.memory_mut(|m| match next {
                Stop::Name => m.request_focus(name_id()),
                Stop::Scene => m.request_focus(scene_id()),
                Stop::Tile(_) if items.is_empty() => m.request_focus(button),
                Stop::Tile(_) => {
                    m.surrender_focus(name_id());
                    m.surrender_focus(scene_id());
                }
            });
            ctx.request_repaint();
        }
        Asked {
            open: wall.input(ctx, room, items, busy, false),
            click: click.is_some_and(|at| room.contains(at))
                && ctx.input(|i| i.pointer.primary_clicked()),
            // The first Escape only takes the focus away.
            escape: escape && !had_focus,
        }
    }

    /// Whether the panel is on screen.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Takes the size that another thread has found.
    fn poll(&mut self) {
        if let Some(size) = self.reply.as_ref().and_then(|r| r.try_recv().ok()) {
            self.cache = Cache::Known(size);
            self.reply = None;
            self.clearing = false;
        }
    }

    /// Measures the caches on another thread, after deleting them if `clear`.
    fn measure(&mut self, ctx: &egui::Context, clear: bool) {
        let Some(root) = self.root.clone() else {
            self.cache = Cache::Known(None);
            return;
        };
        let (send, reply) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if clear {
                project::clear_map_caches(&root);
            }
            // Nobody listens once the window has gone.
            let _ = send.send(project::map_caches_size(&root));
            ctx.request_repaint();
        });
        self.cache = Cache::Unknown;
        self.reply = Some(reply);
        self.clearing = clear;
    }

    /// Opens a web address for another screen, as the panel's own rows do.
    pub fn visit(&self, address: String) {
        self.go(&Outside::Address(address));
    }

    /// Opens the browser or the file manager; a script run only says what it would open.
    fn go(&self, to: &Outside) {
        let done = match to {
            Outside::Address(address) if self.scripted => {
                writeln!(std::io::stdout(), "opens {address}")
            }
            Outside::Address(address) => open_address(address),
            Outside::CacheFolder => {
                let Some(root) = &self.root else {
                    return;
                };
                std::fs::create_dir_all(root).and_then(|()| {
                    if self.scripted {
                        writeln!(std::io::stdout(), "opens map cache folder")
                    } else {
                        open_file(root)
                    }
                })
            }
        };
        if let Err(e) = done {
            let _ = writeln!(std::io::stderr(), "cannot open: {e}");
        }
    }

    /// The program's icon at `side` points, sharp at the display's scale.
    fn icon(&mut self, painter: &Painter, at: Pos2, side: f32) {
        let ctx = painter.ctx();
        let ppp = ctx.pixels_per_point();
        let size = (side * ppp).round() as u32;
        let texture = match self.icons.iter().find(|i| i.0 == size) {
            Some((_, texture)) => texture.id(),
            None => {
                let sides = [size as usize; 2];
                let image = ColorImage::from_rgba_unmultiplied(sides, &icon::rgba(size));
                let texture = ctx.load_texture("program icon", image, TextureOptions::LINEAR);
                let id = texture.id();
                self.icons.push((size, texture));
                id
            }
        };
        let min = pos2(pixels::edge(ppp, at.x), pixels::edge(ppp, at.y));
        let rect = Rect::from_min_size(min, egui::Vec2::splat(size as f32 / ppp));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(texture, rect, uv, Color32::WHITE);
    }

    /// Draws the name and "Open scene" in `bar` and, while it is open, the panel over what is
    /// under the bar; notes the texts in `drawn`. `saving` keeps the panel's switch and `newer`
    /// is what is known of the newest release. `choose` has the two folders. True when "Open scene" was pressed, which it
    /// cannot be while a world opens (`busy`).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        busy: bool,
        saving: &mut Saving,
        newer: &mut Newer,
        choose: &mut Choose,
        drawn: &mut Vec<String>,
    ) -> bool {
        self.poll();
        let state = newer.state();
        let newer_known = matches!(state, State::Newer(_));
        let label = if choose.game_missing {
            Some(NO_GAME)
        } else {
            newer_known.then_some(NEW_VERSION)
        };
        self.name_button(ui, bar, label, drawn);
        let (pressed, scene) = scene_button(ui, bar, busy, drawn);
        if let Some(after) = self.notice {
            self.say_after(ui.painter(), after, scene, drawn);
        }
        if pressed {
            self.close();
        }
        if self.open {
            if let Some(next) = self.focus_next.take() {
                ui.ctx().memory_mut(|m| m.request_focus(next));
            }
            match self.source.filter(|_| self.page) {
                Some(source) => self.page_ui(ui, bar, state, source, drawn),
                None => self.panel_ui(ui, bar, state, saving, newer, choose, drawn),
            }
        }
        if self.wants_update {
            self.close();
            ui.ctx().request_repaint();
        }
        pressed
    }

    /// How the update went, left of "Open scene" at `scene`; left out where it would touch
    /// the name's button.
    fn say_after(&self, painter: &Painter, after: After, scene: Rect, drawn: &mut Vec<String>) {
        let says = match after {
            After::Updated => format!("Updated to version {VERSION}"),
            After::Failed => UPDATE_FAILED.to_string(),
        };
        let galley = painter.layout_no_wrap(says.clone(), regular(14.0), theme::TEXT);
        let end = scene.left() - 16.0;
        if end - galley.size().x >= self.name.right() + 16.0 {
            let at = pos2(end, scene.center().y);
            text::galley(painter, at, Align::Max, galley, theme::TEXT);
            drawn.push(says);
        }
    }

    /// The icon, the name, a label if there is one and the arrow, all one button.
    fn name_button(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        says: Option<&str>,
        drawn: &mut Vec<String>,
    ) {
        let ctx = ui.ctx().clone();
        let word = ui
            .painter()
            .layout_no_wrap("Lumlith".to_string(), semibold(15.0), theme::TEXT);
        let (fill, on_fill) = if says == Some(NO_GAME) {
            (theme::MISSING, theme::ON_MISSING)
        } else {
            (theme::ACCENT, theme::DARK)
        };
        let label = says.map(|says| {
            ui.painter()
                .layout_no_wrap(says.to_string(), semibold(12.0), on_fill)
        });
        let label_width = label.as_ref().map(|l| l.size().x.ceil() + 14.0);
        let width = word.size().x.ceil() + 70.0 + label_width.map_or(0.0, |w| w + 10.0);
        let rect = Rect::from_min_size(bar.min + vec2(8.0, 6.0), vec2(width, 36.0));
        let rect = pixels::rect(ctx.pixels_per_point(), rect);
        self.name = rect;
        let response = ui.interact(rect, name_id(), Sense::click());
        focus::stop(&ctx, Region::Bar, response.id, rect);
        if response.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            if self.open {
                self.close();
                ctx.request_repaint();
            } else {
                self.open(&ctx);
            }
        }
        let painter = ui.painter();
        if response.hovered() || self.open {
            painter.rect_filled(rect, 3.0, theme::BUTTON);
        }
        self.icon(painter, rect.min + vec2(6.0, 6.0), 24.0);
        let at = pos2(rect.left() + 40.0, rect.center().y);
        let word = text::galley(painter, at, Align::Min, word, theme::TEXT);
        drawn.push("Lumlith".to_string());
        let mut end = word.right();
        if let Some((label, width)) = label.zip(label_width) {
            let min = pos2(end + 10.0, rect.center().y - 10.0);
            let plate = Rect::from_min_size(min, vec2(width, 20.0));
            let plate = pixels::rect(ctx.pixels_per_point(), plate);
            painter.rect_filled(plate, 3.0, fill);
            text::galley(painter, plate.center(), Align::Center, label, on_fill);
            drawn.extend(says.map(str::to_string));
            end = plate.right();
        }
        let corner = pos2(end + 10.0, rect.center().y - 3.0);
        let down = [(1.0, 1.0), (5.0, 5.0), (9.0, 1.0)];
        strokes(painter, corner, &down, 1.6, theme::QUIET, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn panel_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        state: State,
        saving: &mut Saving,
        newer: &mut Newer,
        choose: &mut Choose,
        drawn: &mut Vec<String>,
    ) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        // Without an address there are no links, and no release to look for.
        let links = self.source.map_or(0, |_| 4);
        let switches = self.source.map_or(0, |_| 1);
        let release = match state {
            State::Newer(version) => self.source.map(|source| (version, source)),
            State::Unknown | State::UpToDate => None,
        };
        let min = pos2(bar.left() + 8.0, bar.bottom() + 6.0);
        let text_width = WIDTH - 2.0 - 2.0 * PADDING - 2.0 * INSET;
        let failed = self.failed.as_ref().filter(|_| release.is_some());
        let failed = failed.map(|failure| release::laid(ui.painter(), failure, text_width));
        let failed_height = failed.as_ref().map_or(0.0, |f| f.0.size().y + 10.0);
        // Border, padding, head, failure and line, besides the rows.
        let fixed = 2.0 + 2.0 * PADDING + 68.0 + failed_height + 17.0;
        let whats_new = self.source.map_or(0, |_| 1);
        // The newer release, "What's new", links, switch, folders and cache.
        let rows = (release.map_or(0, |_| 1) + whats_new + links + switches + 3) as f32;
        // Where the window is too low the rows stand closer.
        let room = ctx.content_rect().bottom() - min.y - 6.0;
        let row_height = ((room - fixed) / rows).floor().min(ROW);
        let height = fixed + rows * row_height;
        let panel = pixels::rect(ppp, Rect::from_min_size(min, vec2(WIDTH, height)));
        self.panel = panel;
        let painter = ui.painter().clone();
        let line = Stroke::new(pixels::width(ppp, 1.0), theme::BORDER);
        painter.rect(panel, 6.0, theme::SIDE, line, StrokeKind::Inside);

        let left = panel.left() + 1.0 + PADDING;
        let right = panel.right() - 1.0 - PADDING;
        let mut top = panel.top() + 1.0 + PADDING;

        self.icon(&painter, pos2(left + INSET, top + INSET), 44.0);
        let version = match state {
            State::UpToDate => format!("Version {VERSION}, up to date"),
            State::Unknown | State::Newer(_) => format!("Version {VERSION}"),
        };
        let column = left + INSET + 44.0 + 14.0;
        let mut put = |y, word: &str, font, colour| {
            text::line(&painter, pos2(column, y), Align::Min, word, font, colour);
            drawn.push(word.to_string());
        };
        put(top + 22.0, "Lumlith", semibold(18.0), theme::TEXT);
        put(top + 44.0, &version, regular(14.0), theme::QUIET);
        top += 68.0;

        if let Some((version, source)) = release {
            let row = Rect::from_min_max(pos2(left, top), pos2(right, top + row_height));
            top += row_height;
            self.release_row(ui, row, version, source, drawn);
        }
        if let Some((galley, says)) = failed {
            let at = pos2(left + INSET, top);
            top += failed_height;
            painter.galley(at.round(), galley, theme::TEXT);
            drawn.push(says);
        }

        if self.source.is_some() {
            let row = Rect::from_min_max(pos2(left, top), pos2(right, top + row_height));
            top += row_height;
            self.whats_new_row(ui, row, state, drawn);
        }

        if let Some(source) = self.source {
            let file = |name: &str| format!("{source}/blob/v{VERSION}/{name}");
            let rows = [
                ("Source code", "GitHub", source.to_string()),
                (REPORT_WORDS, "", report_address(source, VERSION)),
                ("Licence", "AGPL-3.0", file("LICENSE")),
                ("Library licences", "", file("THIRD-PARTY-LICENCES.txt")),
            ];
            for (label, says, address) in rows {
                let row = Rect::from_min_max(pos2(left, top), pos2(right, top + row_height));
                top += row_height;
                let response = control(ui, row, label, theme::BUTTON);
                if response.clicked() {
                    self.go(&Outside::Address(address));
                }
                let y = row.center().y;
                word(&painter, row.left() + INSET, y, Align::Min, label, drawn);
                let arrow = outward(&painter, row, theme::QUIET);
                if !says.is_empty() {
                    let at = pos2(arrow.x - 8.0, y);
                    text::line(&painter, at, Align::Max, says, regular(14.0), theme::QUIET);
                    drawn.push(says.to_string());
                }
            }
        }

        let part = vec2(right - left - 2.0 * INSET, pixels::width(ppp, 1.0));
        let under = pos2(left + INSET, pixels::edge(ppp, top + 8.0));
        painter.rect_filled(Rect::from_min_size(under, part), 0.0, theme::LINE);
        top += 17.0;
        if self.source.is_some() {
            let row = Rect::from_min_size(
                pos2(left + INSET, top + (row_height - switch::HEIGHT) / 2.0),
                vec2(right - left - 2.0 * INSET, switch::HEIGHT),
            );
            top += row_height;
            let mut on = saving.updates();
            if switch::ui(ui, row, UPDATES, &mut on, Region::Bar, drawn) {
                saving.set_updates(on);
                // Off takes the label and the row away at once; on asks at the next start.
                if !on {
                    newer.forget();
                }
            }
        }
        let mut hint = None;
        for which in [Which::Game, Which::Worlds] {
            let row = Rect::from_min_max(pos2(left, top), pos2(right, top + row_height));
            top += row_height;
            hint = folder_row(ui, row, which, choose, drawn).or(hint);
        }
        let row = Rect::from_min_max(pos2(left, top), pos2(right, top + row_height));
        self.cache_row(ui, row, drawn);
        // Last, so that it lies over the rows below it.
        if let Some((anchor, says)) = hint {
            tip(&painter, anchor, &says);
            drawn.push(says);
        }
    }

    /// The row of the map cache: the folder button, then the button that frees the space.
    fn cache_row(&mut self, ui: &mut egui::Ui, row: Rect, drawn: &mut Vec<String>) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let painter = ui.painter().clone();
        let y = row.center().y;
        let end = row.right() - INSET;
        // Lower in a low window, so that they stay within their row.
        let tall = (row.height() - 2.0).min(32.0);
        word(
            &painter,
            row.left() + INSET,
            y,
            Align::Min,
            "Map cache",
            drawn,
        );

        let lay = |says: String, colour| -> Arc<Galley> {
            painter.layout_no_wrap(says, regular(14.0), colour)
        };
        // Where what stands after the folder button begins.
        let mut free = None;
        let after = match self.cache {
            Cache::Known(Some(bytes)) => {
                let says = format!("Free up {}", size_text(bytes));
                let galley = lay(says.clone(), theme::TEXT);
                let width = galley.size().x.ceil() + 28.0;
                let rect =
                    Rect::from_min_size(pos2(end - width, y - tall / 2.0), vec2(width, tall));
                free = Some((pixels::rect(ppp, rect), galley, says));
                rect.left()
            }
            Cache::Known(None) => {
                let galley = lay("Empty".to_string(), theme::QUIET);
                let at = pos2(end, y);
                let drawn_at = text::galley(&painter, at, Align::Max, galley, theme::QUIET);
                drawn.push("Empty".to_string());
                drawn_at.left() - 8.0
            }
            // As wide as a usual button, so that the folder does not move far.
            Cache::Unknown => end - 125.0,
        };

        let folder = Rect::from_min_size(pos2(after - 36.0, y - tall / 2.0), vec2(32.0, tall));
        let folder = pixels::rect(ppp, folder);
        let response = control(ui, folder, "folder", theme::BUTTON);
        if response.clicked() {
            self.go(&Outside::CacheFolder);
        }
        let colour = if response.hovered() {
            theme::TEXT
        } else {
            theme::QUIET
        };
        folder_sign(&painter, folder.center() - vec2(8.5, 7.0), colour);
        let mut hint = tip_wanted(&ctx, &response).then_some((folder, FOLDER_HINT));

        if let Some((rect, galley, says)) = free {
            let response = control(ui, rect, "free", theme::CHOSEN);
            if !response.hovered() {
                painter.rect_filled(rect, 3.0, theme::BUTTON);
            }
            text::galley(&painter, rect.center(), Align::Center, galley, theme::TEXT);
            drawn.push(says);
            if tip_wanted(&ctx, &response) {
                hint = Some((rect, FREE_HINT));
            }
            if response.clicked() {
                // The button goes away; the keyboard stays beside it.
                if response.has_focus() {
                    ctx.memory_mut(|m| m.request_focus(id("folder")));
                }
                self.measure(&ctx, true);
                hint = None;
            }
        }
        // Last, so that it lies over all of the panel.
        if let Some((anchor, says)) = hint {
            tip(&painter, anchor, says);
            drawn.push(says.to_string());
        }
    }
}

/// The outline of a folder, 17 by 14, from `corner`.
fn folder_sign(painter: &Painter, corner: Pos2, colour: Color32) {
    let outline = [
        (1.0, 2.5),
        (2.0, 1.5),
        (6.0, 1.5),
        (7.7, 3.5),
        (15.0, 3.5),
        (16.0, 4.5),
        (16.0, 12.0),
        (15.0, 13.0),
        (2.0, 13.0),
        (1.0, 12.0),
    ];
    strokes(painter, corner, &outline, 1.4, colour, true);
}

/// The row of one of the two folders: a click asks for another, the cross goes back to the
/// automatic one. Returns the hint to show, with what it belongs to.
fn folder_row(
    ui: &mut egui::Ui,
    row: Rect,
    which: Which,
    choose: &mut Choose,
    drawn: &mut Vec<String>,
) -> Option<(Rect, String)> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let y = row.center().y;
    let label = match which {
        Which::Game => "Game folder",
        Which::Worlds => "Worlds folder",
    };
    let missing = which == Which::Game && choose.game_missing;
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
    text::line(&painter, at, Align::Min, label, font, colour);
    drawn.push(label.to_string());
    let mut end = row.right() - INSET;
    let mut hint = None;
    if chosen.is_some() && refused.is_none() {
        let cross = Rect::from_center_size(pos2(end - 6.0, y), vec2(24.0, 24.0));
        let what = match which {
            Which::Game => "game folder back",
            Which::Worlds => "worlds folder back",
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
    let from = row.left() + INSET + 92.0;
    if let Some(says) = refused.filter(|_| !missing) {
        let mut job = LayoutJob::simple(says.to_string(), regular(13.0), theme::TEXT, end - from);
        job.halign = Align::Max;
        let galley = painter.layout_job(job);
        text::galley(&painter, pos2(end, y), Align::Max, galley, theme::TEXT);
        drawn.push(says.to_string());
    } else {
        let value = match &chosen {
            None if missing && refused.is_some() => NO_TEXTURES_THERE.to_string(),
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
        let mut job = LayoutJob::single_section(value.clone(), format);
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

/// The arrow of a row that leads out of the window, at its right end; returns its corner.
pub(crate) fn outward(painter: &Painter, row: Rect, colour: Color32) -> Pos2 {
    let arrow = pos2(row.right() - INSET - 11.0, row.center().y - 5.5);
    let head = [(3.0, 1.0), (10.0, 1.0), (10.0, 8.0)];
    strokes(painter, arrow, &head, 1.4, colour, false);
    let across = [(10.0, 1.0), (1.0, 10.0)];
    strokes(painter, arrow, &across, 1.4, colour, false);
    arrow
}

/// "Open scene" at the right end of the bar, faded and dead while a world opens; true when
/// pressed, and where it is.
fn scene_button(ui: &mut egui::Ui, bar: Rect, busy: bool, drawn: &mut Vec<String>) -> (bool, Rect) {
    let words = "Open scene";
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
    let size = vec2(galley.size().x.ceil() + 24.0, 32.0);
    let at = pos2(bar.right() - 16.0 - size.x, bar.center().y - size.y / 2.0);
    let rect = Rect::from_min_size(at.round(), size);
    let shown = if busy { theme::FADED } else { 1.0 };
    painter.rect_filled(rect, 3.0, theme::BUTTON.gamma_multiply(shown));
    let colour = theme::TEXT.gamma_multiply(shown);
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), colour);
    text::galley(painter, rect.center(), Align::Center, galley, colour);
    drawn.push(words.to_string());
    let sense = if busy { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, scene_id(), sense);
    if busy {
        return (false, rect);
    }
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (response.clicked(), rect)
}

/// A control of the panel, filled with `under` while the pointer is on it.
fn control(ui: &mut egui::Ui, rect: Rect, what: &str, under: Color32) -> egui::Response {
    let response = ui.interact(rect, id(what), Sense::click());
    focus::stop(ui.ctx(), Region::Bar, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 3.0, under);
    }
    response
}

/// Whether a control's hint is to show: under the pointer and with the keyboard's focus.
pub(crate) fn tip_wanted(ctx: &egui::Context, response: &egui::Response) -> bool {
    response.hovered() || (response.has_focus() && focus::by_keys(ctx))
}

/// A hint under `anchor`, or above it where the window ends, ending where it ends.
pub(crate) fn tip(painter: &Painter, anchor: Rect, says: &str) {
    let ppp = painter.ctx().pixels_per_point();
    let (plate, galley) = tip_plate(painter, anchor, says);
    let line = Stroke::new(pixels::width(ppp, 1.0), theme::BORDER);
    painter.rect(plate, 4.0, theme::BACKGROUND, line, StrokeKind::Inside);
    text::galley(painter, plate.center(), Align::Center, galley, theme::TEXT);
}

/// Where the plate of [`tip`] goes, and its words laid out.
pub(crate) fn tip_plate(painter: &Painter, anchor: Rect, says: &str) -> (Rect, Arc<Galley>) {
    let ppp = painter.ctx().pixels_per_point();
    // A long path goes over several lines.
    let room = painter.ctx().content_rect().width() - 28.0;
    let galley = painter.layout(says.to_string(), regular(13.0), theme::TEXT, room);
    let size = galley.size() + vec2(20.0, 12.0);
    let left = (anchor.right() - size.x).max(painter.ctx().content_rect().left() + 4.0);
    let below = anchor.bottom() + 8.0;
    let top = if below + size.y > painter.ctx().content_rect().bottom() {
        anchor.top() - 8.0 - size.y
    } else {
        below
    };
    let plate = Rect::from_min_size(pos2(left, top), size);
    (pixels::rect(ppp, plate), galley)
}

/// A row's own words.
fn word(painter: &Painter, x: f32, y: f32, align: Align, says: &str, drawn: &mut Vec<String>) {
    text::line(painter, pos2(x, y), align, says, regular(14.0), theme::TEXT);
    drawn.push(says.to_string());
}

/// Lines of an icon through `points` from `corner`; open lines have round ends.
fn strokes(
    painter: &Painter,
    corner: Pos2,
    points: &[(f32, f32)],
    width: f32,
    colour: Color32,
    closed: bool,
) {
    let ppp = painter.ctx().pixels_per_point();
    let corner = pos2(pixels::edge(ppp, corner.x), pixels::edge(ppp, corner.y));
    let points: Vec<Pos2> = points.iter().map(|&(x, y)| corner + vec2(x, y)).collect();
    let stroke = Stroke::new(width, colour);
    if closed {
        painter.add(Shape::Path(PathShape::closed_line(points, stroke)));
        return;
    }
    for end in [points.first(), points.last()].into_iter().flatten() {
        painter.circle_filled(*end, width / 2.0, colour);
    }
    painter.add(Shape::line(points, stroke));
}

#[cfg(test)]
mod tests;
