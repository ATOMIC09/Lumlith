//! Emission of the models of the light table (needs `CHUNKRAY_PACKS`).

use std::path::PathBuf;

use bedrock::light::light_level;
use bedrock::models::build_model;
use bedrock::packs::PackStack;
use world::{BlockState, PropValue};

fn state(name: &str, props: &[(&str, PropValue)]) -> BlockState {
    BlockState {
        name: name.to_string(),
        properties: props
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    }
}

#[test]
fn light_table_names_with_real_models_emit() {
    let Some(packs) = std::env::var_os("CHUNKRAY_PACKS").map(PathBuf::from) else {
        eprintln!("CHUNKRAY_PACKS is not set; skipping");
        return;
    };
    let stack = PackStack::open(&packs).unwrap();
    let lit = [("lit", PropValue::Bool(true))];
    let candle = [
        ("candles", PropValue::Int(0)),
        ("lit", PropValue::Bool(true)),
    ];
    let pickle = [
        ("cluster_count", PropValue::Int(1)),
        ("dead_bit", PropValue::Bool(false)),
    ];
    let mut states: Vec<BlockState> = [
        "glowstone",
        "sea_lantern",
        "shroomlight",
        "ochre_froglight",
        "verdant_froglight",
        "pearlescent_froglight",
        "lit_pumpkin",
        "lit_redstone_lamp",
        "lantern",
        "beacon",
        "conduit",
        "end_gateway",
        "end_portal",
        "fire",
        "lava",
        "flowing_lava",
        "campfire",
        "torch",
        "end_rod",
        "cave_vines_body_with_berries",
        "cave_vines_head_with_berries",
        "lit_furnace",
        "lit_blast_furnace",
        "lit_smoker",
        "portal",
        "soul_torch",
        "soul_lantern",
        "soul_fire",
        "soul_campfire",
        "crying_obsidian",
        "lit_redstone_ore",
        "lit_deepslate_redstone_ore",
        "redstone_torch",
        "enchanting_table",
        "ender_chest",
        "sculk_catalyst",
        "amethyst_cluster",
        "large_amethyst_bud",
        "medium_amethyst_bud",
        "small_amethyst_bud",
        "magma",
        "brown_mushroom",
        "sculk_sensor",
        "dragon_egg",
        "end_portal_frame",
        "brewing_stand",
        "vault",
    ]
    .iter()
    .map(|n| state(n, &[]))
    .collect();
    for bulb in [
        "copper_bulb",
        "exposed_copper_bulb",
        "weathered_copper_bulb",
        "oxidized_copper_bulb",
    ] {
        states.push(state(bulb, &lit));
    }
    states.push(state("white_candle", &candle));
    states.push(state("candle", &candle));
    states.push(state("red_candle_cake", &lit));
    states.push(state("waxed_copper_lantern", &[]));
    states.push(state("sea_pickle", &pickle));
    states.push(state(
        "glow_lichen",
        &[("multi_face_direction_bits", PropValue::Int(1))],
    ));

    let mut skipped = Vec::new();
    for s in &states {
        let level = light_level(s);
        assert!(level > 0, "{} has no level", s.name);
        let (_, model) = build_model(&stack, s);
        if model.fallback {
            skipped.push(s.name.clone());
            assert!(model.parts.iter().all(|p| p.material.emission == 0.0));
        } else {
            assert!(!model.parts.is_empty(), "{}", s.name);
            // Of a campfire only the bed and the flames give light, not the logs; of a beacon
            // only the core; of a lantern not the chain, of a candle cake not the cake.
            let partly = ["campfire", "beacon", "lantern", "candle_cake"]
                .iter()
                .any(|n| s.name.ends_with(n) && s.name != "sea_lantern");
            assert!(model.parts.iter().any(|p| p.material.emission > 0.0));
            for p in &model.parts {
                if !(partly && p.material.emission == 0.0) {
                    assert_eq!(p.material.emission, f32::from(level), "{}", s.name);
                }
            }
        }
    }
    println!("skipped (fallback model): {}", skipped.join(", "));
}
