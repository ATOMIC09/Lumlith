//! No block of the installed game whose image has holes is drawn as a full opaque cube (needs
//! `CHUNKRAY_PACKS`).

use std::path::PathBuf;

use bedrock::blockdata::block_entry;
use bedrock::models::{build_model, upgrade_slab};
use bedrock::packs::PackStack;
use blocks::{Opacity, Shape};
use world::{BlockState, PropValue};

fn stack() -> Option<PackStack> {
    let Some(packs) = std::env::var_os("CHUNKRAY_PACKS").map(PathBuf::from) else {
        eprintln!("CHUNKRAY_PACKS is not set; skipping");
        return None;
    };
    Some(PackStack::open(&packs).unwrap())
}

#[test]
fn opaque_cubes_show_images_without_holes() {
    let Some(stack) = stack() else {
        return;
    };
    // Old names that still have textures but no shape here.
    let left = [
        "coral",
        "coral_fan",
        "coral_fan_dead",
        "coral_fan_hang",
        "coral_fan_hang2",
        "coral_fan_hang3",
        "lava_cauldron",
        "tripWire",
    ];
    let mut bad = Vec::new();
    for name in stack.blocks.keys().filter(|n| !left.contains(&n.as_str())) {
        let (_, model) = build_model(&stack, &BlockState::new(name.as_str(), vec![]));
        let [part] = model.parts.as_slice() else {
            continue;
        };
        let Shape::Box { min, max, faces } = &part.shape else {
            continue;
        };
        if part.material.opacity != Opacity::Opaque || *min != [0.0; 3] || *max != [16.0; 3] {
            continue;
        }
        let holes = faces.iter().flatten().any(|face| {
            // The clear texels of these two are where the tint goes.
            if face.overlay.is_some() || face.image.ends_with("grass_side_snowed") {
                return false;
            }
            let Ok(image) = stack.image(&face.image) else {
                return false;
            };
            let clear = image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] < 128)
                .count();
            clear * 50 > image.pixels.len() / 4
        });
        if holes {
            bad.push(name.as_str());
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn old_slab_types_lead_to_blocks_of_the_game() {
    let Some(stack) = stack() else {
        return;
    };
    let second = [
        "red_sandstone",
        "purpur",
        "prismarine_rough",
        "prismarine_dark",
        "prismarine_brick",
        "mossy_cobblestone",
        "smooth_sandstone",
        "red_nether_brick",
    ];
    let third = [
        "end_stone_brick",
        "smooth_red_sandstone",
        "polished_andesite",
        "andesite",
        "diorite",
        "polished_diorite",
        "granite",
        "polished_granite",
    ];
    let fourth = [
        "mossy_stone_brick",
        "stone",
        "smooth_quartz",
        "cut_sandstone",
        "cut_red_sandstone",
    ];
    let lists = [("2", &second[..]), ("3", &third[..]), ("4", &fourth[..])];
    for (n, kinds) in lists {
        for prefix in ["", "double_"] {
            for kind in kinds {
                let old = BlockState::new(
                    format!("minecraft:{prefix}stone_block_slab{n}"),
                    vec![(
                        format!("stone_slab_type_{n}"),
                        PropValue::Str(kind.to_string()),
                    )],
                );
                let new = upgrade_slab(&old).unwrap_or_else(|| panic!("{prefix}{kind}"));
                assert!(block_entry(&stack, &new.name).is_ok(), "{}", new.name);
                assert!(stack.blocks.contains_key(&new.name[10..]), "{}", new.name);
            }
        }
    }
}
