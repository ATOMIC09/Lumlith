//! The tabs "All", "Java" and "Bedrock" of the first screen: when they are there, which worlds
//! each shows and where they stand in the top bar.

use std::borrow::Cow;

use eframe::egui::{self, Rect};
use project::{Edition, WorldsTab};

use crate::opened::{tab_id, word_tabs, words_width};
use crate::opening::Tile;
use crate::scan::Item;

/// The tabs' words, in their order.
pub const TABS: [(WorldsTab, &str); 3] = [
    (WorldsTab::All, "All"),
    (WorldsTab::Java, "Java"),
    (WorldsTab::Bedrock, "Bedrock"),
];

/// The least room between the tabs and the buttons at the ends of the bar.
const APART: f32 = 24.0;

/// The tab to show, `kept` being the user's choice: `None` while there are no tabs, which is
/// unless there are worlds of both editions. All worlds show then.
pub fn chosen(kept: WorldsTab, items: &[Item]) -> Option<WorldsTab> {
    let has = |edition| items.iter().any(|i| i.world.edition == edition);
    (has(Edition::Java) && has(Edition::Bedrock)).then_some(kept)
}

/// The worlds that `tab` shows, in their order.
pub fn shown(items: &[Item], tab: Option<WorldsTab>) -> Cow<'_, [Item]> {
    let edition = match tab {
        Some(WorldsTab::Java) => Edition::Java,
        Some(WorldsTab::Bedrock) => Edition::Bedrock,
        Some(WorldsTab::All) | None => return Cow::Borrowed(items),
    };
    let of = items.iter().filter(|i| i.world.edition == edition);
    Cow::Owned(of.cloned().collect())
}

/// Whether `tile` is that of a world another tab shows.
pub fn elsewhere(tile: &Tile, all: &[Item], shown: &[Item]) -> bool {
    let Tile::World(path) = tile else {
        return false;
    };
    let among = |items: &[Item]| items.iter().any(|i| i.world.path == *path);
    among(all) && !among(shown)
}

/// Whether `id` is that of one of the tabs.
pub fn is_tab(id: egui::Id) -> bool {
    TABS.iter().any(|&(_, word)| id == tab_id(word))
}

/// Where tabs of `width` begin: in the middle of the bar while there is room between `after`
/// and `before`, then as far to the side as they have to.
fn place(bar: Rect, width: f32, after: f32, before: f32) -> f32 {
    let middle = bar.center().x - width / 2.0;
    middle
        .min(before - APART - width)
        .max(after + APART)
        .round()
}

/// Draws the tabs between `after` and `before`; returns the one chosen and where they end.
pub fn ui(
    ui: &mut egui::Ui,
    bar: Rect,
    (after, before): (f32, f32),
    tab: WorldsTab,
    drawn: &mut Vec<String>,
) -> (Option<WorldsTab>, f32) {
    let width = words_width(ui.painter(), &TABS);
    let left = place(bar, width, after, before);
    let picked = word_tabs(ui, bar, left, &TABS, tab, drawn);
    (picked.filter(|&t| t != tab), left + width)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use eframe::egui::{pos2, vec2};
    use project::WorldEntry;

    use super::*;

    fn item(name: &str, edition: Edition) -> Item {
        Item {
            world: WorldEntry {
                folder: name.to_string(),
                name: None,
                path: PathBuf::from(name),
                changed: None,
                picture: None,
                edition,
                saved_by: None,
            },
            picture_date: None,
            in_game: false,
        }
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.world.folder.as_str()).collect()
    }

    #[test]
    fn there_are_tabs_only_with_both_editions() {
        let java = item("j", Edition::Java);
        let bedrock = item("b", Edition::Bedrock);
        for one in [vec![], vec![java.clone()], vec![bedrock.clone()]] {
            let tab = chosen(WorldsTab::Java, &one);
            assert_eq!(tab, None);
            assert_eq!(*shown(&one, tab), *one, "all show, whatever was chosen");
        }
        let both = [java, bedrock];
        assert_eq!(chosen(WorldsTab::Java, &both), Some(WorldsTab::Java));
    }

    #[test]
    fn each_tab_shows_its_edition_in_the_same_order() {
        let items = [
            item("a", Edition::Bedrock),
            item("b", Edition::Java),
            item("c", Edition::Bedrock),
            item("d", Edition::Java),
        ];
        let of = |tab| shown(&items, Some(tab)).into_owned();
        assert_eq!(names(&of(WorldsTab::All)), ["a", "b", "c", "d"]);
        assert_eq!(names(&of(WorldsTab::Java)), ["b", "d"]);
        assert_eq!(names(&of(WorldsTab::Bedrock)), ["a", "c"]);
        let java = of(WorldsTab::Java);
        let tile = |name: &str| Tile::World(PathBuf::from(name));
        assert!(elsewhere(&tile("a"), &items, &java));
        assert!(!elsewhere(&tile("b"), &items, &java));
        assert!(!elsewhere(&tile("gone"), &items, &java));
        assert!(!elsewhere(&Tile::Drop, &items, &java));
    }

    #[test]
    fn the_tabs_stand_in_the_middle_while_there_is_room() {
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 48.0));
        assert_eq!(place(bar, 160.0, 130.0, 690.0), 320.0);
        // A wide name button moves them right, a wide end left.
        assert_eq!(place(bar, 160.0, 320.0, 690.0), 344.0);
        assert_eq!(place(bar, 160.0, 130.0, 460.0), 276.0);
    }
}
