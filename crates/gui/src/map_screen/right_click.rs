//! The right click: the menu's entries for a block, what they do, and the wait for the heights of
//! a box made from a block.

use eframe::egui::{self, Color32, Pos2, Rect};
use map::{MapLevel, TileKey};
use world::{Dimension, RegionPos};

use super::places::land_near;
use super::{MapScreen, blocks};
use crate::areas::{Areas, message};
use crate::column;
use crate::map_worker::{MapOf, Want};
use crate::menu::{Action, Entry, coordinates};
use world::BlockState;

use crate::missing::{Game, is_newer};
use crate::opened::Tab;
use crate::render_box::{BlockRect, RenderBox};
use crate::scene_ask::NewBox;
use crate::world_info;

/// The side of the box "Open 3D here" makes, in blocks.
const HERE: i32 = 256;
/// Said while the heights of a new box are read.
const LOADING: &str = "Loading the box";

/// What "Open 3D here" does to the box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Here {
    /// The box has the block's column already.
    Stays,
    /// There is no box yet: this one is made.
    New(BlockRect),
    /// The box goes there.
    Moved(BlockRect),
}

/// What happens to the box `held` for a click on the column (x, z).
fn here(held: Option<BlockRect>, [x, z]: [i32; 2]) -> Here {
    // A box of this size with the block in its middle.
    let around = |[width, depth]: [i32; 2]| {
        let min = [x.saturating_sub(width / 2), z.saturating_sub(depth / 2)];
        BlockRect {
            min,
            max: [min[0].saturating_add(width), min[1].saturating_add(depth)],
        }
    };
    let Some(held) = held else {
        return Here::New(around([HERE; 2]));
    };
    let inside = (held.min[0]..held.max[0]).contains(&x) && (held.min[1]..held.max[1]).contains(&z);
    if inside {
        Here::Stays
    } else {
        Here::Moved(around(held.size()))
    }
}

/// The regions a box touches, each with the tile that paints just that region.
fn box_regions(area: BlockRect) -> impl Iterator<Item = (RegionPos, TileKey)> {
    // At one block a pixel a tile is a region.
    let tiles = TileKey::touching(MapLevel::ONE, blocks(area)).into_iter();
    tiles.map(|key| (RegionPos { x: key.x, z: key.z }, key))
}

/// The entry that copies a block's coordinates.
fn copy(block: [i32; 3]) -> Entry {
    Entry {
        label: "Copy coordinates".into(),
        note: Some(coordinates(block)),
        action: Action::Copy(block),
    }
}

/// The entries for a block of the map or the isometric view, shown cut above `cut` in a
/// dimension with the heights `range`, with the box at `held`.
pub(super) fn block_entries(
    block: [i32; 3],
    cut: Option<i32>,
    (min, max): (i32, i32),
    held: Option<BlockRect>,
) -> Vec<Entry> {
    let [x, y, z] = block;
    let entry = |label: &'static str, action| Entry {
        label: label.into(),
        note: None,
        action,
    };
    let open = match here(held, [x, z]) {
        Here::Moved(_) => "Move box here and open 3D",
        Here::Stays | Here::New(_) => "Open 3D here",
    };
    let mut entries = vec![entry(open, Action::OpenHere(block))];
    // Only a cut that changes what is shown.
    if (y < max).then_some(y) != cut {
        entries.push(entry("Hide above this block", Action::Cut(y)));
    }
    if y > min {
        entries.push(entry("Hide this block and above", Action::Cut(y - 1)));
    }
    // Only while something is hidden.
    if cut.is_some_and(|cut| cut < max) {
        entries.push(entry("Show all blocks", Action::Cut(max)));
    }
    entries.push(copy(block));
    entries
}

/// The entries for a block of the 3D picture; `turning` while the camera turns around one;
/// `sharp` is the point clicked, while the blur is on.
fn picture_entries(block: [i32; 3], turning: bool, sharp: Option<[f64; 3]>) -> Vec<Entry> {
    let (label, action) = if turning {
        ("Look around freely", Action::LookFree)
    } else {
        ("Turn around this block", Action::TurnAround(block))
    };
    let turn = Entry {
        label: label.into(),
        note: None,
        action,
    };
    let sharp = sharp.map(|point| Entry {
        label: "Sharp here".into(),
        note: None,
        action: Action::SharpHere(point),
    });
    sharp.into_iter().chain([turn, copy(block)]).collect()
}

impl MapScreen {
    /// Takes the input of the menu and of the panel under "?" out of a frame's, before
    /// anything sees it.
    pub fn menu_filter(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.menu.filter(raw);
        let typing = self.editing();
        self.help.filter(raw, typing);
        if self.help.is_open() {
            self.menu.close();
            self.close_panels();
        }
        self.missing.panel.filter(raw);
        self.info.panel.filter(raw);
        if self.panel_open() {
            self.menu.close();
        }
        if self.tab == Tab::Preview {
            let covered = self.help.is_open() || self.panel_open();
            self.preview.views_filter(ctx, raw, covered);
        }
        // Last, so that what is open over the screen has its keys first.
        if self.tab != Tab::Preview && !self.help.is_open() && !self.panel_open() {
            self.pins.filter(raw);
            self.finder.filter(ctx, raw);
        }
    }

    /// Closes the menu without acting, and the panels of the top bar.
    pub fn close_menu(&mut self) {
        self.menu.close();
        self.help.close();
        self.close_panels();
    }

    /// Whether the label's panel or the one about the world is open.
    pub(super) fn panel_open(&self) -> bool {
        self.missing.panel.is_open() || self.info.panel.is_open()
    }

    /// Takes both off the screen.
    pub(super) fn close_panels(&mut self) {
        self.missing.panel.close();
        self.info.panel.close();
    }

    /// Draws the menu or the panel under "?" over the screen.
    pub fn paint_menu(&mut self, ctx: &egui::Context, drawn: &mut Vec<String>) {
        self.menu.paint(ctx, drawn);
        self.help.paint(ctx, self.tab, drawn);
        self.paint_missing(ctx, drawn);
        self.paint_info(ctx, drawn);
    }

    /// Draws the panel about the world.
    fn paint_info(&mut self, ctx: &egui::Context, drawn: &mut Vec<String>) {
        let missing = self.missing.tally.ordered();
        let from = world_info::Sources {
            world: &self.world.open,
            packs: &self.packs,
            dims: &self.dims,
            card: self.gpu.adapter.get_info().name,
            missing: missing.into_iter().map(str::to_string).collect(),
        };
        if let Some(text) = self.info.paint(ctx, from, drawn) {
            self.copy = Some(text);
        }
    }

    /// Draws the panel of the missing blocks, with the names and the version of this world's game.
    fn paint_missing(&mut self, ctx: &egui::Context, drawn: &mut Vec<String>) {
        let Some(Ok(packs)) = self.packs.get() else {
            return;
        };
        let java = self.world.open.java();
        let older = java
            .zip(packs.packs.java_version())
            .and_then(|(world, game)| {
                is_newer(world.data_version(), game.data_version).then(|| game.id.clone())
            });
        let game = Game {
            edition: packs.packs.edition(),
            older,
            snapshot: java.is_some_and(|w| w.saved_by_snapshot()),
        };
        let name = |id: &str| packs.packs.block_name(&BlockState::new(id, vec![]));
        self.missing.paint(ctx, &game, name, drawn);
    }

    /// The address to open that the panel under "?" asked for since the last call.
    pub fn take_report(&mut self) -> Option<String> {
        self.help.take_report()
    }

    /// The text the menu asked to have on the clipboard since the last call.
    pub fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }

    /// Does what the menu's chosen entry says.
    pub(super) fn act(&mut self, ctx: &egui::Context) {
        let Some(action) = self.menu.take() else {
            return;
        };
        match action {
            Action::OpenHere(block) => self.open_here(block),
            Action::Cut(y) => self.hide_above(ctx, y),
            Action::SavePlace(block) => self.pins.name_new(self.of.dim, block),
            Action::Rename(n) => self.pins.name_again(n),
            Action::Remove(n) => self.pins.remove(n),
            Action::Copy(block) => self.copy = Some(coordinates(block)),
            Action::SharpHere(point) => {
                self.settings.entry(self.of.dim).or_default().sharp_at = Some(point);
            }
            Action::TurnAround(block) => self.preview.turn_around(Some(block)),
            Action::LookFree => self.preview.turn_around(None),
            Action::SaveAs => self.save_as_wanted = true,
            Action::OpenScene => self.open_scene_wanted = true,
            Action::SaveMap(level, area) => self.map_wanted = Some((level, area)),
            Action::SaveIso(level, area) => self.iso_wanted = Some((level, area)),
            // Never chosen.
            Action::Heading | Action::Line => {}
        }
        ctx.request_repaint();
    }

    /// Hides the blocks above `y`, as the menu's entries do.
    pub(super) fn hide_above(&mut self, ctx: &egui::Context, y: i32) {
        self.finish_fields();
        if self.tab == Tab::Map {
            self.follow.keep.used(ctx.input(|i| i.time));
        }
        self.apply_cut(y);
    }

    /// Opens the menu for a block of the map or the isometric view.
    pub(super) fn block_menu(&mut self, at: Pos2, block: [i32; 3]) {
        let held = self.boxes.get(self.of.dim).map(|b| b.area);
        let range = column::range(self.of.dim);
        let mut entries = block_entries(block, self.of.cut, range, held);
        if self.pins.readable() {
            entries.insert(1, super::pins::save_entry(block));
        }
        self.menu.open(at, entries);
    }

    /// Opens the menu for a block of the 3D picture.
    pub(super) fn picture_menu(&mut self, at: Pos2, block: [i32; 3], point: [f64; 3]) {
        let turning = self.preview.turning().is_some();
        let settings = self.settings.get(&self.of.dim);
        // The 360 picture has no blur.
        let blurred = settings.is_some_and(|s| s.blur > 0.0 && !s.panorama);
        let sharp = blurred.then_some(point);
        self.menu.open(at, picture_entries(block, turning, sharp));
    }

    /// Opens the menu for the top block of the map's column under the pointer, if it has one.
    pub(super) fn map_click(&mut self, response: &egui::Response, now: f64) {
        let ctx = &response.ctx;
        let (clicked, pointer) = ctx.input(|i| {
            let p = &i.pointer;
            (p.secondary_clicked(), p.latest_pos())
        });
        let (true, Some(at)) = (clicked, pointer) else {
            return;
        };
        if !response.contains_pointer() || self.boxes.holding() || self.pin_menu(at) {
            return;
        }
        let Some(view) = &self.view else {
            return;
        };
        let ppp = ctx.pixels_per_point();
        let pixel = [at.x * ppp - self.corner[0], at.y * ppp - self.corner[1]];
        let [x, z] = view.block_at(pixel, now);
        let region = RegionPos {
            x: x.div_euclid(512),
            z: z.div_euclid(512),
        };
        let tops = self.tops.get(self.of, region);
        if let Some(y) = tops.and_then(|t| column::top_at(&t.tops, [x, z])) {
            self.block_menu(at, [x, y, z]);
        }
    }

    /// Opens the 3D view when there is no box yet: makes one around the block in the middle of
    /// what is shown, or around land near it.
    pub(super) fn open_in_view(&mut self) {
        // The isometric view's place becomes the map's first.
        if self.tab == Tab::Iso {
            self.follow_iso();
        }
        let Some(view) = &self.view else {
            return;
        };
        let middle = view.centre().map(|c| c.floor() as i32);
        // The spawn is a place of the overworld.
        let spawn = self.spawn.filter(|_| self.of.dim == Dimension::Overworld);
        let land = land_near(&self.chunks, view.area(), middle, spawn, self.bounds);
        if let Some([x, z]) = land {
            self.open_here([x, 0, z]);
        }
    }

    /// Shows a block in 3D: in the box that has it, or in a box made or moved for it. A box
    /// made where the dimension has none starts a new scene, which may have to wait.
    fn open_here(&mut self, block: [i32; 3]) {
        self.finish_fields();
        let held = self.boxes.get(self.of.dim).map(|b| b.area);
        if matches!(here(held, [block[0], block[2]]), Here::New(_)) && self.scene_unsaved() {
            self.wants_box = Some(NewBox::Here(block));
            return;
        }
        self.make_box_and_open(block);
    }

    /// [`MapScreen::open_here`] without the question.
    pub(super) fn make_box_and_open(&mut self, [x, _, z]: [i32; 3]) {
        let held = self.boxes.get(self.of.dim).map(|b| b.area);
        let area = match here(held, [x, z]) {
            Here::Stays => None,
            Here::New(area) | Here::Moved(area) => Some(area),
        };
        // First: leaving a tab gives up a box still being read.
        self.go_to(Tab::Preview);
        self.pending = area.map(RenderBox::new);
        // Asked anew, though the same tiles may have been asked for before: an old answer
        // must not end this wait.
        self.sent = None;
    }

    /// Gets the heights of the box being made. Once all its regions are read, or the worker has
    /// nothing more to do for them, the box takes its place and this is true; until then the
    /// preview's loading state is drawn.
    pub(super) fn read_heights(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        drawn: &mut Vec<String>,
    ) -> bool {
        let Some(mut held) = self.pending else {
            return true;
        };
        let of = self.of;
        let uncut = MapOf { cut: None, ..of };
        let tops = &mut self.tops;
        let chunks = &self.chunks;
        let missing: Vec<TileKey> = box_regions(held.area)
            .filter(|&(region, _)| {
                let exists = chunks
                    .iter()
                    .any(|c| c.x.div_euclid(32) == region.x && c.z.div_euclid(32) == region.z);
                exists
                    && tops
                        .get(uncut, region)
                        .or_else(|| tops.get(of, region))
                        .is_none()
            })
            .map(|(_, key)| key)
            .collect();
        let complete = missing.is_empty();
        if !complete {
            let want = Want {
                of,
                tiles: missing,
                dragging: false,
                keep: None,
                light_keep: None,
            };
            if self.sent.as_ref() != Some(&want) {
                self.worker.want(want.clone(), self.steps);
                self.sent = Some(want);
            }
        }
        // Heights the worker cannot give are done without: the box takes those that are there.
        if complete || self.answered == self.worker.asked() {
            held.follow(of.cut, column::range(of.dim), |region| {
                tops.get(uncut, region).or_else(|| tops.get(of, region))
            });
            self.place_box(of.dim, held);
            self.pending = None;
            return true;
        }
        let area: Rect = areas.main;
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        message(ui, area, LOADING, crate::theme::QUIET);
        drawn.push(LOADING.to_string());
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_box::MOST;

    fn rect(x0: i32, z0: i32, x1: i32, z1: i32) -> BlockRect {
        BlockRect {
            min: [x0, z0],
            max: [x1, z1],
        }
    }

    #[test]
    fn a_box_is_made_around_the_block() {
        assert_eq!(here(None, [12, -3]), Here::New(rect(-116, -131, 140, 125)));
    }

    #[test]
    fn a_box_stays_for_a_block_inside_and_moves_for_one_outside() {
        let held = Some(rect(0, 0, 100, 60));
        for inside in [[0, 0], [99, 59], [50, 30]] {
            assert_eq!(here(held, inside), Here::Stays, "{inside:?}");
        }
        assert_eq!(here(held, [100, 30]), Here::Moved(rect(50, 0, 150, 60)));
        assert_eq!(here(held, [-1, -1]), Here::Moved(rect(-51, -31, 49, 29)));
    }

    #[test]
    fn a_new_box_waits_for_the_regions_it_touches() {
        let asked: Vec<_> = box_regions(rect(115, -146, 371, 110)).collect();
        let regions: Vec<_> = asked.iter().map(|a| (a.0.x, a.0.z)).collect();
        assert_eq!(regions, [(0, -1), (0, 0)]);
        for (region, key) in asked {
            assert_eq!(key.regions(), [region]);
        }
    }

    #[test]
    fn the_largest_box_at_its_edges() {
        let held = Some(rect(0, 0, MOST, MOST));
        assert_eq!(here(held, [MOST - 1, 0]), Here::Stays);
        let moved = rect(MOST / 2, -1024, MOST / 2 + MOST, 1024);
        assert_eq!(here(held, [MOST, 0]), Here::Moved(moved));
    }

    fn labels(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| &*e.label).collect()
    }

    #[test]
    fn all_blocks_are_offered_only_while_something_is_hidden() {
        for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            let range = column::range(dim);
            let block = [0, 40, 0];
            for cut in [None, Some(range.1)] {
                let entries = block_entries(block, cut, range, None);
                assert!(!labels(&entries).contains(&"Show all blocks"));
            }
            let entries = block_entries(block, Some(50), range, None);
            assert_eq!(labels(&entries)[3], "Show all blocks");
            assert_eq!(entries[3].action, Action::Cut(range.1));
            // Under the last entry that hides.
            let lowest = block_entries([0, range.0, 0], Some(50), range, None);
            assert_eq!(
                labels(&lowest)[1..3],
                ["Hide above this block", "Show all blocks"]
            );
        }
    }

    #[test]
    fn only_entries_that_can_act() {
        let range = (-64, 319);
        let all = block_entries([12, 64, -3], None, range, None);
        assert_eq!(
            labels(&all),
            [
                "Open 3D here",
                "Hide above this block",
                "Hide this block and above",
                "Copy coordinates"
            ]
        );
        assert_eq!(all[2].action, Action::Cut(63));
        assert_eq!(all[3].note.as_deref(), Some("12 64 -3"));
        let held = Some(rect(100, 100, 110, 110));
        let at_cut = block_entries([12, 64, -3], Some(64), range, held);
        assert_eq!(
            labels(&at_cut),
            [
                "Move box here and open 3D",
                "Hide this block and above",
                "Show all blocks",
                "Copy coordinates"
            ]
        );
        let highest = block_entries([0, 319, 0], None, range, None);
        assert!(!labels(&highest).contains(&"Hide above this block"));
        let lowest = block_entries([0, -64, 0], None, range, None);
        assert!(!labels(&lowest).contains(&"Hide this block and above"));
        assert_eq!(
            labels(&picture_entries([0; 3], true, None)),
            ["Look around freely", "Copy coordinates"]
        );
        let blurred = picture_entries([0; 3], false, Some([1.5, 2.0, 3.0]));
        assert_eq!(
            labels(&blurred),
            ["Sharp here", "Turn around this block", "Copy coordinates"]
        );
        assert_eq!(blurred[0].action, Action::SharpHere([1.5, 2.0, 3.0]));
    }
}
