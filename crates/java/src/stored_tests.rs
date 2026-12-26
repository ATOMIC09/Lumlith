use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;
use crate::carried::Kind;
use crate::things::Data;

/// The data version of 26.4.1.
const NOW: i32 = 5141;

/// The tag of a JSON object of texts and objects.
fn tag(value: &Value) -> Tag {
    match value {
        Value::Object(map) => Tag::Compound(map.iter().map(|(k, v)| (k.clone(), tag(v))).collect()),
        Value::Array(list) => Tag::List(list.iter().map(tag).collect()),
        Value::String(s) => Tag::String(s.clone()),
        other => panic!("not used here: {other}"),
    }
}

fn read(value: Value, version: i32) -> (BlockState, bool) {
    state(&tag(&value), version).expect("a good entry")
}

/// The state as `name key=value ...`, and ` wet`.
fn text(value: Value, version: i32) -> String {
    let (state, wet) = read(value, version);
    let mut text = state.name.trim_start_matches("minecraft:").to_owned();
    for (key, value) in &state.properties {
        let PropValue::Str(value) = value else {
            panic!("stored values are text");
        };
        write!(text, " {key}={value}").unwrap();
    }
    if wet {
        text.push_str(" wet");
    }
    text
}

fn old(name: &str, properties: Value, version: i32) -> String {
    let name = format!("minecraft:{name}");
    text(json!({"Name": name, "Properties": properties}), version)
}

#[test]
fn the_three_forms_of_an_entry() {
    let string = json!("minecraft:oak_stairs");
    let all = json!({"facing": "north", "half": "bottom", "shape": "straight",
        "waterlogged": "false"});
    let new = json!({"id": "minecraft:oak_stairs", "properties": all});
    let older = json!({"Name": "minecraft:oak_stairs", "Properties": all});
    let expected = "oak_stairs facing=north half=bottom shape=straight";
    for form in [string, new, older] {
        assert_eq!(text(form, NOW), expected);
    }
    assert_eq!(text(json!({"id": "minecraft:stone"}), NOW), "stone");
    // Not a block of the game: nothing is added.
    assert_eq!(text(json!("other:oak_stairs"), NOW), "other:oak_stairs");
    assert!(state(&tag(&json!({"properties": {}})), NOW).is_none());
}

#[test]
fn what_is_not_stored_has_the_default() {
    let of = |name: &str| text(json!(format!("minecraft:{name}")), NOW);
    assert_eq!(of("brain_coral"), "brain_coral wet");
    assert_eq!(of("sea_pickle"), "sea_pickle pickles=1 wet");
    assert_eq!(
        of("campfire"),
        "campfire facing=north lit=true signal_fire=false"
    );
    assert_eq!(of("oak_sign"), "oak_sign rotation=8");
    assert_eq!(
        of("skeleton_skull"),
        "skeleton_skull powered=false rotation=0"
    );
    assert_eq!(of("shulker_box"), "shulker_box facing=up");
    assert_eq!(of("hopper"), "hopper enabled=true facing=down");
    assert_eq!(
        of("oak_door"),
        "oak_door facing=north half=lower hinge=left open=false powered=false"
    );
    assert_eq!(of("light"), "light level=15");
    assert_eq!(of("jack_o_lantern"), "jack_o_lantern facing=north");
    assert_eq!(of("sea_lantern"), "sea_lantern");
    assert_eq!(of("nether_portal"), "nether_portal axis=x");
    // An old state from before a property was there.
    assert_eq!(
        old(
            "oak_leaves",
            json!({"distance": "2", "persistent": "true"}),
            1519
        ),
        "oak_leaves distance=2 persistent=true"
    );
}

#[test]
fn old_names_and_values() {
    assert_eq!(
        old("sign", json!({"rotation": "3"}), 1519),
        "oak_sign rotation=3"
    );
    assert!(old("wall_sign", json!({}), 1519).starts_with("oak_wall_sign"));
    assert_eq!(
        old(
            "cobblestone_wall",
            json!({"north": "true", "south": "false", "east": "tall", "west": "true",
                "up": "true", "waterlogged": "true"}),
            1976
        ),
        "cobblestone_wall east=tall north=low south=none up=true west=low wet"
    );
    assert_eq!(old("cauldron", json!({"level": "0"}), 1976), "cauldron");
    assert_eq!(
        old("cauldron", json!({"level": "2"}), 1976),
        "water_cauldron level=2"
    );
    for (facing, orientation) in [
        ("down", "down_south"),
        ("up", "up_north"),
        ("north", "north_up"),
        ("south", "south_up"),
        ("west", "west_up"),
        ("east", "east_up"),
    ] {
        assert_eq!(
            old("jigsaw", json!({"facing": facing}), 1976),
            format!("jigsaw orientation={orientation}")
        );
    }
    let heart = |active| {
        old(
            "creaking_heart",
            json!({"active": active, "axis": "y"}),
            4189,
        )
    };
    assert_eq!(
        heart("true"),
        "creaking_heart axis=y creaking_heart_state=awake natural=false"
    );
    assert!(heart("false").contains("creaking_heart_state=uprooted"));
    assert_eq!(
        old("stone_slab", json!({}), 1631),
        "smooth_stone_slab type=bottom"
    );
    assert_eq!(old("stone_slab", json!({}), 1976), "stone_slab type=bottom");
}

#[test]
fn old_wire_reaches_out_along_the_other_axis() {
    let wire = |sides: [&str; 4], version| {
        let [north, east, south, west] = sides;
        let text = old(
            "redstone_wire",
            json!({"north": north, "east": east, "south": south, "west": west, "power": "0"}),
            version,
        );
        ["north", "east", "south", "west"].map(|side| {
            let start = format!("{side}=");
            let value = text.split(' ').find_map(|p| p.strip_prefix(&start));
            value.unwrap().to_owned()
        })
    };
    let none = ["none"; 4];
    assert_eq!(wire(none, 2230), ["side"; 4]);
    assert_eq!(wire(none, 2529), none);
    assert_eq!(
        wire(["up", "none", "none", "none"], 2230),
        ["up", "none", "side", "none"]
    );
    assert_eq!(
        wire(["none", "side", "none", "none"], 2230),
        ["none", "side", "none", "side"]
    );
    assert_eq!(
        wire(["side", "none", "none", "none"], 2230),
        ["side", "none", "side", "none"]
    );
}

#[test]
fn old_item_names_and_sherds_of_both_forms() {
    assert_eq!(item_name("minecraft:rose_red", 1519), "red_dye");
    assert_eq!(item_name("stone_slab", 1631), "smooth_stone_slab");
    assert_eq!(item_name("minecraft:stone_slab", 1976), "stone_slab");
    assert_eq!(item_name("minecraft:apple", NOW), "apple");
    for kind in ["archer", "arms_up", "prize", "skull"] {
        let old = format!("minecraft:pottery_shard_{kind}");
        assert_eq!(item_name(&old, 3337), format!("{kind}_pottery_sherd"));
    }

    let data = |sherds: Value| {
        let entity = tag(&json!({ "sherds": sherds }));
        Kind::Pot.data(&entity, NOW)
    };
    let names = [
        None,
        Some("arms_up_pottery_sherd"),
        None,
        Some("angler_pottery_sherd"),
    ];
    let expected = Some(Data::Pot {
        sherds: names.map(|n| n.map(str::to_owned)),
    });
    let list = data(json!([
        "minecraft:brick",
        "minecraft:arms_up_pottery_sherd",
        "minecraft:brick",
        "minecraft:angler_pottery_sherd"
    ]));
    let compound = data(json!({
        "left": {"id": "minecraft:arms_up_pottery_sherd"},
        "front": {"id": "minecraft:angler_pottery_sherd"},
        "back": {"id": "minecraft:brick"},
    }));
    assert_eq!(list, expected);
    assert_eq!(compound, expected);
}

fn json_of(path: &Path) -> Value {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_slice(&bytes).unwrap()
}

/// The lines of a file of pairs, old and new, with a tab between them.
fn pairs(path: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).unwrap();
    text.lines()
        .map(|line| {
            let (old, new) = line.split_once('\t').expect("a tab");
            (old.to_owned(), new.to_owned())
        })
        .collect()
}

#[test]
#[ignore = "needs the state lists of the games"]
fn every_state_of_every_version_reads_as_today() {
    let folder =
        PathBuf::from(std::env::var_os("LUMLITH_JAVA_STATES").expect("LUMLITH_JAVA_STATES is set"));
    // A line for every version: its name and its data version.
    let versions: Vec<(String, i32)> = pairs(&folder.join("fix/versions.tsv"))
        .into_iter()
        .map(|(name, number)| (name, number.parse().expect("a number")))
        .collect();
    let report = |version: &str| {
        let path = folder.join(format!("run-{version}/gen/reports/blocks.json"));
        json_of(&path).as_object().unwrap().clone()
    };
    let mut wrong: Vec<String> = Vec::new();

    let now = report("26.4.1");
    for (name, block) in &now {
        let found = block["states"].as_array().unwrap();
        let default = found.iter().find(|s| s["default"] == true).unwrap();
        let properties = default.get("properties");
        let full = match properties {
            Some(properties) => json!({"id": name, "properties": properties}),
            None => json!({"id": name}),
        };
        let mut expected: Vec<(String, PropValue)> = properties
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(k, _)| *k != "waterlogged")
            .map(|(k, v)| (k.clone(), PropValue::Str(v.as_str().unwrap().to_owned())))
            .collect();
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        let string = read(json!(name), NOW);
        if string != read(full, NOW) || string.0.properties != expected {
            wrong.push(format!("default of {name}: {string:?}, not {expected:?}"));
        }
    }
    println!("defaults: {} blocks compared", now.len());

    for (version, data) in &versions {
        let data = *data;
        let changed = pairs(&folder.join(format!("fix/blocks-{version}.tsv")));
        // The form changed, so every state of the version is a line.
        for (old, new) in &changed {
            let was = read(serde_json::from_str(old).unwrap(), data);
            let is = read(serde_json::from_str(new).unwrap(), NOW);
            if was != is {
                wrong.push(format!("{version} {old}: {was:?}, today {is:?}"));
            }
        }
        let states: usize = report(version)
            .values()
            .map(|b| b["states"].as_array().unwrap().len())
            .sum();
        assert_eq!(changed.len(), states, "{version}: a line for every state");

        let renamed = pairs(&folder.join(format!("fix/items-{version}.tsv")));
        for (old, new) in &renamed {
            if item_name(old, data) != item_name(new, NOW) {
                wrong.push(format!("{version} item {old} is {new}"));
            }
        }
        let all = std::fs::read_to_string(folder.join(format!("fix/items-{version}.txt"))).unwrap();
        let mut items = 0;
        for old in all.lines().filter(|l| renamed.iter().all(|(o, _)| o != l)) {
            if item_name(old, data) != item_name(old, NOW) {
                wrong.push(format!("{version} item {old} stays"));
            }
            items += 1;
        }
        println!(
            "{version}: states {}, items {} renamed and {items} kept",
            changed.len(),
            renamed.len()
        );
    }
    println!("versions: {}", versions.len());
    println!("differences: {}", wrong.len());
    for line in wrong.iter().take(40) {
        println!("  {line}");
    }
    assert!(wrong.is_empty());
}

#[test]
fn a_dry_sea_pickle_stays_dry_and_dark() {
    let definition = crate::blockstates::parse(&json!({"variants": {
        "waterlogged=false": {"model": "dead"},
        "waterlogged=true": {"model": "alive"}
    }}))
    .unwrap();
    for (waterlogged, expected, model, light) in [
        ("false", "sea_pickle pickles=2 waterlogged=false", "dead", 0),
        ("true", "sea_pickle pickles=2 wet", "alive", 9),
    ] {
        let properties = json!({"pickles": "2", "waterlogged": waterlogged});
        assert_eq!(old("sea_pickle", properties.clone(), NOW), expected);
        let entry = json!({"Name": "minecraft:sea_pickle", "Properties": properties});
        let (state, _) = read(entry, NOW);
        assert_eq!(definition.lists(&state).unwrap()[0][0].model, model);
        assert_eq!(crate::light::level(&state), light);
    }
}
