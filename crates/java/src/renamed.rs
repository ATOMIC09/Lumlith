//! Blocks and items that an older game knows by another name. The world reader gives each its
//! newest name; an older game's files do not have that one.

/// The newest name and the older one, without the namespace.
const OLDER: [(&str, &str); 3] = [
    ("iron_chain", "chain"),
    ("short_grass", "grass"),
    ("turtle_scute", "scute"),
];

/// The name an older game has for a block or item of this newest name.
pub(crate) fn older_name(name: &str) -> Option<&'static str> {
    OLDER.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// The newest name of a block or item that a game's files may call by an older one.
pub fn newest_name(name: &str) -> &str {
    OLDER.iter().find(|n| n.1 == name).map_or(name, |n| n.0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use world::BlockState;

    use super::*;
    use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};
    use crate::{GameFiles, Names, build, items};

    /// A game of our own with these JSON files (name under `assets/minecraft/`, content) and one
    /// white picture for everything.
    fn game(dir: &TempDir, files: &[(&str, serde_json::Value)]) -> GameFiles {
        let mut entries = vec![
            Entry::stored("version.json", &version_json("9.9", 9999, true)),
            Entry::stored(
                "assets/minecraft/textures/block/white.png",
                &rgba_png(1, 1, &[[255; 4]]),
            ),
        ];
        for (name, content) in files {
            let name = format!("assets/minecraft/{name}.json");
            entries.push(Entry::stored(&name, content.to_string().as_bytes()));
        }
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        GameFiles::open(&jar).unwrap()
    }

    fn cube() -> serde_json::Value {
        let face = json!({"texture": "#all"});
        json!({"textures": {"all": "block/white"}, "elements": [
            {"from": [0, 0, 0], "to": [16, 16, 16], "faces": {"up": face}}]})
    }

    fn state_file(model: &str) -> serde_json::Value {
        json!({"variants": {"": {"model": model}}})
    }

    fn flat() -> serde_json::Value {
        json!({"parent": "builtin/generated", "textures": {"layer0": "block/white"}})
    }

    fn built(files: &GameFiles, name: &str) -> bool {
        let state = BlockState::new(format!("minecraft:{name}"), vec![]);
        !build::model(files, &state, 0).1.fallback
    }

    #[test]
    fn a_block_by_its_older_name() {
        let dir = TempDir::new("older-blocks");
        let files = game(
            &dir,
            &[
                ("blockstates/chain", state_file("block/cube")),
                ("blockstates/grass", state_file("block/cube")),
                ("models/block/cube", cube()),
                (
                    "lang/en_us",
                    json!({"block.minecraft.chain": "Chain", "block.minecraft.grass": "Grass"}),
                ),
            ],
        );
        assert!(built(&files, "iron_chain"));
        assert!(built(&files, "short_grass"));
        assert!(!built(&files, "iron_bars"));
        let names = Names::load(&files);
        let name = |id: &str| names.block(&BlockState::new(id, vec![]));
        assert_eq!(name("minecraft:iron_chain"), "Chain");
        assert_eq!(name("minecraft:short_grass"), "Grass");
    }

    #[test]
    fn a_name_the_game_has_is_not_passed_over() {
        let dir = TempDir::new("newer-blocks");
        let files = game(
            &dir,
            &[
                ("blockstates/iron_chain", state_file("block/cube")),
                ("blockstates/chain", state_file("block/none")),
                ("models/block/cube", cube()),
                (
                    "lang/en_us",
                    json!({"block.minecraft.chain": "Chain",
                        "block.minecraft.iron_chain": "Iron Chain"}),
                ),
            ],
        );
        assert!(built(&files, "iron_chain"));
        let name = Names::load(&files).block(&BlockState::new("minecraft:iron_chain", vec![]));
        assert_eq!(name, "Iron chain");
    }

    #[test]
    fn an_item_by_its_older_name() {
        let dir = TempDir::new("older-items");
        // Without item files, as before 1.21.4: only the models say what there is.
        let files = game(&dir, &[("models/item/scute", flat())]);
        assert!(items::look(&files, "turtle_scute", None).is_some());
        // With item files.
        let dir = TempDir::new("older-item-files");
        let tree = json!({"model": {"type": "model", "model": "item/x"}});
        let files = game(&dir, &[("items/chain", tree), ("models/item/x", flat())]);
        assert!(items::look(&files, "iron_chain", None).is_some());
        assert!(items::look(&files, "turtle_scute", None).is_none());
    }

    #[test]
    fn the_names_both_ways() {
        for (newest, older) in OLDER {
            assert_eq!(older_name(newest), Some(older));
            assert_eq!(newest_name(older), newest);
            assert_eq!(newest_name(newest), newest);
        }
        assert_eq!(older_name("stone"), None);
        assert_eq!(newest_name("stone"), "stone");
    }
}
