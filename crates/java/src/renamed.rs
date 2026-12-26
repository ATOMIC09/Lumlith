//! Blocks and items that an older game knows by another name or with other values. The world
//! reader gives each its newest form; an older game's files do not have that one.

use serde_json::Value;

/// The newest name and the older one, without the namespace.
const OLDER: [(&str, &str); 9] = [
    ("iron_chain", "chain"),
    ("short_grass", "grass"),
    ("turtle_scute", "scute"),
    ("dirt_path", "grass_path"),
    ("zombified_piglin_spawn_egg", "zombie_pigman_spawn_egg"),
    ("archer_pottery_sherd", "pottery_shard_archer"),
    ("arms_up_pottery_sherd", "pottery_shard_arms_up"),
    ("prize_pottery_sherd", "pottery_shard_prize"),
    ("skull_pottery_sherd", "pottery_shard_skull"),
];

/// The name an older game has for a block or item of this newest name.
pub(crate) fn older_name(name: &str) -> Option<&'static str> {
    // Before 1.17 the full cauldron was the empty one with a level, so this goes one way only.
    if name == "water_cauldron" {
        return Some("cauldron");
    }
    OLDER.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// The newest name of a block or item that a game's files may call by an older one.
pub fn newest_name(name: &str) -> &str {
    OLDER.iter().find(|n| n.1 == name).map_or(name, |n| n.0)
}

/// The values of a jigsaw's `facing` before 1.16 and of its `orientation` since.
const JIGSAW: [(&str, &str); 6] = [
    ("down", "down_south"),
    ("up", "up_north"),
    ("north", "north_up"),
    ("south", "south_up"),
    ("west", "west_up"),
    ("east", "east_up"),
];

/// Rewrites an older game's block state file of the block `name` to ask for today's values.
pub(crate) fn as_today(name: &str, file: &mut Value) {
    if name.ends_with("_wall")
        && let Some(parts) = file.get_mut("multipart").and_then(Value::as_array_mut)
    {
        // Before 1.16 a side of a wall was there or not; since it is low, tall or none.
        for part in parts {
            for side in ["north", "east", "south", "west"] {
                if let Some(value) = part.get_mut("when").and_then(|w| w.get_mut(side))
                    // One wall's file of 1.14 and 1.15 has the word bare, not as a text.
                    && (value == "true" || value == &Value::Bool(true))
                {
                    *value = "low|tall".into();
                }
            }
        }
    }
    let Some(variants) = file.get_mut("variants").and_then(Value::as_object_mut) else {
        return;
    };
    // Before 1.16 the files of skeletons' skulls name soul sand, a whole cube, for the pieces
    // that fly off when they break; the skull itself has no boxes in the files.
    if name.ends_with("skull") {
        for variant in variants.values_mut() {
            if let Some(model) = variant.get_mut("model")
                && model
                    .as_str()
                    .is_some_and(|m| m.ends_with("block/soul_sand"))
            {
                *model = "block/skull".into();
            }
        }
    }
    // Before 1.17 the empty cauldron had the level 0, today it has none. A key that asks for
    // nothing must come after the other levels, as "~" does.
    if name == "cauldron"
        && let Some(empty) = variants.remove("level=0")
    {
        variants.insert("~".to_string(), empty);
    }
    // In 1.21.4 a heart was active or not; today it is awake, dormant or uprooted.
    if name == "creaking_heart" {
        let old: Vec<String> = variants.keys().cloned().collect();
        for key in old {
            let states: &[&str] = if key.contains("active=true") {
                &["awake"]
            } else if key.contains("active=false") {
                &["dormant", "uprooted"]
            } else {
                continue;
            };
            let Some(model) = variants.remove(&key) else {
                continue;
            };
            for state in states {
                let new = key
                    .replace("active=true", &format!("creaking_heart_state={state}"))
                    .replace("active=false", &format!("creaking_heart_state={state}"));
                variants.insert(new, model.clone());
            }
        }
    }
    if name == "jigsaw" {
        for (facing, orientation) in JIGSAW {
            if let Some(model) = variants.remove(&format!("facing={facing}")) {
                variants.insert(format!("orientation={orientation}"), model);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use world::{BlockState, PropValue};

    use super::*;
    use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};
    use crate::{GameFiles, Names, blockstates, build, items};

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

    /// The models a state is drawn with.
    fn drawn(files: &GameFiles, name: &str, properties: &[(&str, &str)]) -> Vec<String> {
        let properties = properties
            .iter()
            .map(|&(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
            .collect();
        let state = BlockState::new(format!("minecraft:{name}"), properties);
        let definition = blockstates::definition(files, &state).expect("a file");
        let picked = definition.picked(&state, 0);
        picked.iter().map(|c| c.model.clone()).collect()
    }

    #[test]
    fn the_files_of_older_games_take_todays_values() {
        let dir = TempDir::new("older-values");
        let wall = json!({"multipart": [
            {"when": {"up": "true"}, "apply": {"model": "post"}},
            {"when": {"north": "true"}, "apply": {"model": "north"}},
            {"when": {"east": "true"}, "apply": {"model": "east"}}]});
        let cauldron = json!({"variants": {"level=0": {"model": "empty"},
            "level=1": {"model": "one"}, "level=3": {"model": "full"}}});
        let mossy = json!({"multipart": [{"when": {"north": true}, "apply": {"model": "north"}}]});
        let heart = json!({"variants": {"active=false,axis=y": {"model": "still"},
            "active=true,axis=y": {"model": "active"}}});
        let jigsaw = json!({"variants": {"facing=up": {"model": "up"},
            "facing=east": {"model": "east"}}});
        let files = game(
            &dir,
            &[
                ("blockstates/cobblestone_wall", wall),
                ("blockstates/cauldron", cauldron),
                ("blockstates/mossy_cobblestone_wall", mossy),
                ("blockstates/creaking_heart", heart),
                ("blockstates/jigsaw", jigsaw),
                ("blockstates/grass_path", state_file("path")),
                ("blockstates/skeleton_skull", state_file("block/soul_sand")),
                ("blockstates/soul_sand", state_file("block/soul_sand")),
            ],
        );
        let sides = [("up", "true"), ("north", "low"), ("east", "tall")];
        assert_eq!(
            drawn(&files, "cobblestone_wall", &sides),
            ["post", "north", "east"]
        );
        let none = [("up", "false"), ("north", "none"), ("east", "none")];
        assert!(drawn(&files, "cobblestone_wall", &none).is_empty());
        let north = [("north", "low")];
        assert_eq!(drawn(&files, "mossy_cobblestone_wall", &north), ["north"]);
        for (heart, model) in [
            ("awake", "active"),
            ("dormant", "still"),
            ("uprooted", "still"),
        ] {
            let properties = [("axis", "y"), ("creaking_heart_state", heart)];
            assert_eq!(drawn(&files, "creaking_heart", &properties), [model]);
        }
        assert_eq!(drawn(&files, "cauldron", &[]), ["empty"]);
        assert_eq!(drawn(&files, "water_cauldron", &[("level", "3")]), ["full"]);
        assert_eq!(drawn(&files, "water_cauldron", &[("level", "1")]), ["one"]);
        let turned = [("orientation", "east_up")];
        assert_eq!(drawn(&files, "jigsaw", &turned), ["east"]);
        assert_eq!(drawn(&files, "dirt_path", &[]), ["path"]);
        assert_eq!(drawn(&files, "skeleton_skull", &[]), ["block/skull"]);
        assert_eq!(drawn(&files, "soul_sand", &[]), ["block/soul_sand"]);
        assert_eq!(newest_name("cauldron"), "cauldron");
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
        assert!(items::tests::look(&files, "turtle_scute", None).is_some());
        // With item files.
        let dir = TempDir::new("older-item-files");
        let tree = json!({"model": {"type": "model", "model": "item/x"}});
        let files = game(&dir, &[("items/chain", tree), ("models/item/x", flat())]);
        assert!(items::tests::look(&files, "iron_chain", None).is_some());
        assert!(items::tests::look(&files, "turtle_scute", None).is_none());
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
