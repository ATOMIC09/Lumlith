use super::*;

fn found(list: &[(&str, u64)]) -> Vec<(String, u64)> {
    list.iter().map(|&(n, c)| (n.to_string(), c)).collect()
}

fn java(older: Option<&str>, snapshot: bool) -> Game {
    Game {
        edition: Edition::Java,
        older: older.map(str::to_string),
        snapshot,
    }
}

#[test]
fn a_region_counts_once_and_the_map_goes_before_3d() {
    let dim = Dimension::Overworld;
    let at = |x| RegionPos { x, z: 0 };
    let mut tally = Tally::default();
    tally.region(
        dim,
        at(0),
        &found(&[("minecraft:a", 5), ("minecraft:b", 7)]),
    );
    // Painted again at another height, and another region.
    tally.region(
        dim,
        at(0),
        &found(&[("minecraft:a", 5), ("minecraft:b", 3)]),
    );
    tally.region(dim, at(1), &found(&[("minecraft:a", 5)]));
    tally.region(Dimension::Nether, at(0), &found(&[("minecraft:b", 1)]));
    tally.cells(&found(&[("minecraft:c", 2), ("minecraft:a", 900)]));
    tally.cells(&found(&[("minecraft:d", 4)]));
    tally.seen(&["minecraft:e".to_string(), "minecraft:a".to_string()]);
    assert_eq!(tally.count(), 5);
    // a: 10 columns, b: 8; then d, c and e by cells.
    let expected = ["a", "b", "d", "c", "e"].map(|n| format!("minecraft:{n}"));
    assert_eq!(tally.ordered(), expected);
}

#[test]
fn names_without_one_of_the_games_are_made_from_the_identifier() {
    assert_eq!(from_identifier("minecraft:leaf_litter"), "Leaf litter");
    assert_eq!(from_identifier("create:shaft"), "Shaft");
    let ordered = ["create:andesite_casing", "minecraft:bush"];
    let all = groups(&ordered, &java(None, false), |id| {
        if id.starts_with("create") {
            "Create:andesite casing".to_string()
        } else {
            "Bush".to_string()
        }
    });
    assert_eq!(all[0].names, [(0, "Andesite casing".to_string())]);
}

#[test]
fn a_group_is_there_only_with_blocks_and_says_what_helps() {
    let ordered = ["minecraft:leaf_litter", "create:shaft"];
    let headings = |game: &Game| -> Vec<(String, bool)> {
        let all = groups(&ordered, game, from_identifier);
        all.into_iter()
            .map(|g| (g.heading, g.says.is_some()))
            .collect()
    };
    let mods = ("Lumlith can't draw blocks from mods yet".to_string(), false);
    let newer = ("Not in your game (Java 1.20.4)".to_string(), true);
    let unknown = ("Lumlith doesn't know these blocks yet".to_string(), false);
    assert_eq!(
        headings(&java(Some("1.20.4"), false)),
        [newer.clone(), mods.clone()]
    );
    // A snapshot saved it: the newest release may not help.
    assert_eq!(headings(&java(Some("1.20.4"), true))[0], (newer.0, false));
    assert_eq!(headings(&java(None, false)), [mods, unknown]);
    let bedrock = Game {
        edition: Edition::Bedrock,
        older: None,
        snapshot: false,
    };
    assert_eq!(
        headings(&bedrock)[0].0,
        "Lumlith can't draw blocks from add-ons yet"
    );
    assert!(is_newer(4790, 3700));
    assert!(!is_newer(3700, 3700) && !is_newer(0, 3700));
}

#[test]
fn as_many_names_as_there_is_room_for_and_at_most_twelve() {
    let names: Vec<String> = (0..17).map(|i| format!("minecraft:b{i:02}")).collect();
    let ordered: Vec<&str> = names.iter().map(String::as_str).collect();
    let one = groups(&ordered, &java(None, false), from_identifier);
    assert_eq!(listed(&one, 40), [12]);
    // The row "and 5 more" takes its place.
    assert_eq!(listed(&one, 13), [12]);
    assert_eq!(listed(&one, 8), [7]);
    assert_eq!(listed(&one, 0), [1]);
    assert_eq!(
        listed(
            &groups(&ordered[..3], &java(None, false), from_identifier),
            3
        ),
        [3]
    );
    // A rare group still lists one.
    let mut mixed = ordered.clone();
    mixed.push("create:shaft");
    let two = groups(&mixed, &java(None, false), from_identifier);
    assert_eq!(two.len(), 2);
    assert_eq!(listed(&two, 40), [1, 11]);
    assert_eq!(listed(&two, 6), [1, 4]);
}
