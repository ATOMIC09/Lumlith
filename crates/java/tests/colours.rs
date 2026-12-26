//! Tests of colours, names and sky on the installed game, whose folder `LUMLITH_JAVA` names.

use std::collections::HashMap;
use std::path::PathBuf;

use java::biomes::id_of;
use java::versions::{installed, newest};
use java::{BiomeTints, GameFiles, Names, sky};

fn game_folder() -> Option<PathBuf> {
    let game = std::env::var_os("LUMLITH_JAVA").map(PathBuf::from);
    if game.is_none() {
        eprintln!("LUMLITH_JAVA is not set: skipped");
    }
    game
}

#[test]
fn colours_of_the_newest_release() {
    let Some(folder) = game_folder() else {
        return;
    };
    let version = newest(&folder).expect("no release from 1.14 on is installed");
    let game = GameFiles::open(&version.jar).unwrap();
    let tints = BiomeTints::load(&game).unwrap();
    let of = |name: &str| tints.colours(name).unwrap();
    assert_eq!(of("plains").grass, [0x91, 0xBD, 0x59]);
    assert_eq!(of("plains").foliage, [0x77, 0xAB, 0x2F]);
    assert_eq!(of("desert").grass, [0xBF, 0xB7, 0x55]);
    assert_eq!(of("badlands").grass, [0x90, 0x81, 0x4D]);
    assert_eq!(of("swamp").water, [0x61, 0x7B, 0x64]);
    assert_eq!(of("jungle").grass, [0x59, 0xC9, 0x3C]);

    let names = Names::load(&game);
    let plains = i32::from(id_of("plains"));
    assert_eq!(names.biome(plains).as_deref(), Some("Plains"));
    assert!(sky::sun(&game).is_some() && sky::full_moon(&game).is_some());
    assert!(sky::clouds(&game).is_some() && sky::end_sky(&game).is_some());
    assert_eq!(sky::nether_fogs(&game).len(), 5);
}

#[test]
fn no_two_biomes_share_an_id() {
    let Some(folder) = game_folder() else {
        return;
    };
    let dir = "data/minecraft/worldgen/biome/";
    let mut seen: HashMap<u16, String> = HashMap::new();
    for version in installed(&folder) {
        // Versions before 1.14 cannot be opened.
        let Ok(game) = GameFiles::open(&version.jar) else {
            continue;
        };
        for path in game.names(dir) {
            let Some(name) = path.strip_prefix(dir).and_then(|p| p.strip_suffix(".json")) else {
                continue;
            };
            let other = seen.entry(id_of(name)).or_insert_with(|| name.to_string());
            assert_eq!(other, name, "both have id {}", id_of(name));
        }
    }
    assert!(seen.len() >= 60);
}
