//! Tests on the installed game, whose folder `LUMLITH_JAVA` names.

use std::path::PathBuf;

use java::GameFiles;
use java::versions::newest;

#[test]
fn every_entry_of_the_newest_release_reads() {
    let Some(game) = std::env::var_os("LUMLITH_JAVA").map(PathBuf::from) else {
        eprintln!("LUMLITH_JAVA is not set: skipped");
        return;
    };
    let version = newest(&game).expect("no release from 1.20 on is installed");
    let files = GameFiles::open(&version.jar).unwrap();
    assert_eq!(files.version(), &version);
    assert!(files.has_texture("block/stone"));
    assert!(files.names("assets/minecraft/blockstates/").count() > 1000);
    let mut json = 0;
    for name in files.names("").filter(|n| n.ends_with(".json")) {
        files.json(name).unwrap();
        json += 1;
    }
    assert!(json > 1000);
    let textures = "assets/minecraft/textures/";
    for name in files.names(textures) {
        if let Some(key) = name
            .strip_prefix(textures)
            .and_then(|n| n.strip_suffix(".png"))
        {
            files.texture(key).unwrap();
        }
    }
}
