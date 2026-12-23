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

/// The properties that name a side or a turn, for every block that needs one.
fn sides() -> Vec<(String, PropValue)> {
    let text = |s: &str| PropValue::Str(s.to_string());
    [
        ("facing_direction", PropValue::Int(2)),
        ("ground_sign_direction", PropValue::Int(0)),
        ("minecraft:facing_direction", text("north")),
        ("orientation", text("north_up")),
    ]
    .map(|(name, value)| (name.to_string(), value))
    .to_vec()
}

#[test]
fn only_known_blocks_are_still_pink() {
    let Some(stack) = stack() else {
        return;
    };
    // Newer blocks that only the 1.26.50 and 1.26.70 packs list, without images in the game's
    // packs.
    let unreleased = [
        "chiseled_packed_ice",
        "chiseled_soulshale",
        "ice_crystal",
        "icicle",
        "packed_ice_bricks",
        "polished_calcite",
        "polished_calcite_bricks",
        "poplar_hanging_sign",
        "poplar_standing_sign",
        "poplar_wall_sign",
        "red_shrub",
        "shelf_mushroom",
        "snow_bricks",
    ];
    let pink: Vec<&str> = stack
        .blocks
        .keys()
        .map(String::as_str)
        // Signs, frames, pistons and the like are built only from the side their state names.
        .filter(|name| {
            let pink = |state| build_model(&stack, &state).1.fallback;
            pink(BlockState::new(*name, vec![])) && pink(BlockState::new(*name, sides()))
        })
        .collect();
    assert_eq!(pink, unreleased);
}

#[test]
fn the_images_of_the_small_shapes_are_in_the_packs() {
    let Some(stack) = stack() else {
        return;
    };
    let names = [
        "composter",
        "cauldron",
        "brewing_stand",
        "lectern",
        "bell",
        "anvil",
        "chipped_anvil",
        "damaged_anvil",
        "grindstone",
        "enchanting_table",
        "lightning_rod",
        "waxed_oxidized_lightning_rod",
        "heavy_core",
        "dragon_egg",
        "conduit",
        "portal",
        "end_portal",
        "end_gateway",
        "undyed_shulker_box",
        "light_gray_shulker_box",
        "black_shulker_box",
        "skeleton_skull",
        "wither_skeleton_skull",
        "zombie_head",
        "creeper_head",
        "player_head",
        "piglin_head",
        "dragon_head",
    ];
    // The states that show the images the default state does not.
    let text = |s: &str| PropValue::Str(s.to_string());
    let mut states: Vec<BlockState> = names
        .iter()
        .map(|name| BlockState::new(*name, vec![]))
        .collect();
    for (name, key, value) in [
        ("composter", "composter_fill_level", PropValue::Int(3)),
        ("composter", "composter_fill_level", PropValue::Int(8)),
        ("lightning_rod", "powered_bit", PropValue::Bool(true)),
    ] {
        states.push(BlockState::new(name, vec![(key.to_string(), value)]));
    }
    for liquid in ["water", "lava", "powder_snow"] {
        states.push(BlockState::new(
            "cauldron",
            vec![
                ("cauldron_liquid".to_string(), text(liquid)),
                ("fill_level".to_string(), PropValue::Int(6)),
            ],
        ));
    }
    let mut missing = Vec::new();
    for state in states {
        let (_, model) = build_model(&stack, &state);
        assert!(!model.fallback, "{}", state.name);
        for face in model.parts.iter().flat_map(|p| p.model_faces()) {
            if stack.image(&face.image).is_err() {
                missing.push((state.name.clone(), face.image.clone()));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}
