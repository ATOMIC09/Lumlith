//! The colours of the game's fog settings, read from the packs' `fogs` folders.

use std::path::Path;

use crate::packs::{PackStack, parse_game_json, read_archive_files};

/// The colour of the fog in air, sRGB, of each of `identifiers` (`minecraft:fog_...`): from the
/// latest pack that has settings with that identifier, `None` when no pack does or those have no
/// such colour.
pub fn fog_colours(stack: &PackStack, identifiers: &[&str]) -> Vec<Option<[u8; 3]>> {
    let mut found: Vec<Option<Option<[u8; 3]>>> = vec![None; identifiers.len()];
    for pack in stack.packs.iter().rev() {
        if found.iter().all(Option::is_some) {
            break;
        }
        for text in fog_files(&stack.dir().join(&pack.name)) {
            let Some((identifier, colour)) = fog_of(&text) else {
                continue;
            };
            if let Some(at) = identifiers.iter().position(|&i| i == identifier) {
                found[at].get_or_insert(colour);
            }
        }
    }
    found.into_iter().map(Option::flatten).collect()
}

/// The texts of a pack's fog files, the loose ones before those of the archive, so that they win.
fn fog_files(pack: &Path) -> Vec<String> {
    let loose = std::fs::read_dir(pack.join("fogs")).ok();
    let loose = loose.into_iter().flatten().filter_map(Result::ok);
    let mut texts: Vec<String> = loose
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect();
    let archive = pack.join("__brarchive").join("fogs.brarchive");
    let files = read_archive_files(&archive).unwrap_or_default();
    texts.extend(
        files
            .into_iter()
            .filter_map(|(_, bytes)| String::from_utf8(bytes).ok()),
    );
    texts
}

/// The identifier of a fog file and its colour in air, if it has one.
fn fog_of(text: &str) -> Option<(String, Option<[u8; 3]>)> {
    let value = parse_game_json(text).ok()?;
    let settings = value.get("minecraft:fog_settings")?;
    let identifier = settings.pointer("/description/identifier")?.as_str()?;
    let colour = settings.pointer("/distance/air/fog_color");
    let colour = colour.and_then(|c| c.as_str()).and_then(hex_colour);
    Some((identifier.to_string(), colour))
}

/// `#RRGGBB` as its three bytes.
fn hex_colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fog_file_gives_its_identifier_and_air_colour() {
        let text = r##"// made up
        {"format_version": "1.16.100", "minecraft:fog_settings": {
            "description": {"identifier": "minecraft:fog_test"},
            "distance": {
                "water": {"fog_color": "#FFFFFF"},
                "air": {"fog_start": 1.0, "fog_color": "#1a2B3c",},
            },
        }}"##;
        let want = ("minecraft:fog_test".to_string(), Some([0x1a, 0x2b, 0x3c]));
        assert_eq!(fog_of(text), Some(want));
        let bare = r#"{"minecraft:fog_settings": {"description": {"identifier": "a"}}}"#;
        assert_eq!(fog_of(bare), Some(("a".to_string(), None)));
        assert_eq!(fog_of("{}"), None);
        assert_eq!(hex_colour("#12345"), None);
        assert_eq!(hex_colour("123456"), None);
    }
}
