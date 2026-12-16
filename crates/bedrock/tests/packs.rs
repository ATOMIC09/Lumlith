//! Reads the game's resource packs when `CHUNKRAY_PACKS` is set.

use std::path::PathBuf;

use bedrock::packs::PackStack;

fn packs_dir() -> Option<PathBuf> {
    match std::env::var_os("CHUNKRAY_PACKS") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            None
        }
    }
}

#[test]
fn the_installed_pack_stack() {
    let Some(dir) = packs_dir() else {
        return;
    };
    let stack = PackStack::open(&dir).unwrap();
    // Facts about the installed game are lower bounds, so a game update does not break them.
    // Measured with game 1.26.70: 57 packs, blocks 1382, terrain 1386, flipbooks 64, block
    // images png 1243 + tga 1349 (nested 134), texture sets 1293.
    assert!(stack.packs.len() >= 57);
    assert_eq!(stack.packs[0].name, "vanilla");
    assert!(stack.packs.last().unwrap().name.starts_with("vanilla_"));
    assert!(
        stack.archive_errors.is_empty(),
        "{:?}",
        stack.archive_errors
    );
    assert!(stack.blocks.len() >= 1382);
    assert!(stack.terrain.len() >= 1386);
    assert!(stack.flipbooks.len() >= 64);

    let prefix = "textures/blocks/";
    let (mut png, mut tga, mut nested, mut sets) = (0, 0, 0, 0);
    for (key, entry) in &stack.files {
        let Some(rest) = key.strip_prefix(prefix) else {
            continue;
        };
        match entry.ext.as_str() {
            "png" | "tga" => {
                if entry.ext == "png" {
                    png += 1;
                } else {
                    tga += 1;
                }
                if rest.contains('/') {
                    nested += 1;
                }
            }
            "json" if key.ends_with(".texture_set") => sets += 1,
            _ => {}
        }
    }
    println!(
        "block images {} (png {png}, tga {tga}, nested {nested}), texture sets {sets}",
        png + tga
    );
    assert!(
        png >= 1243 && tga >= 1349 && nested >= 134,
        "{png} {tga} {nested}"
    );
    assert!(sets >= 1293, "{sets}");

    let terracotta = &stack.blocks["orange_terracotta"];
    assert!(terracotta.get("textures").is_some());
    assert_eq!(terracotta["sound"], "terracotta");

    // A file can be read back from the packs.
    let some_key = stack
        .files
        .iter()
        .find(|(k, e)| k.starts_with(prefix) && e.ext == "png")
        .map(|(k, _)| k.clone())
        .unwrap();
    let bytes = stack.read(&some_key).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"), "{some_key}");
}
