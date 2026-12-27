use blocks::{Material, Model, ModelFace, Opacity, Shape, cross, model_of, nudge};
use scene::Cell;
use world::{BlockState, PropValue};

use super::*;
use crate::plant_moves::{apply, plant};

fn state(name: &str, properties: &[(&str, &str)]) -> BlockState {
    let properties = properties
        .iter()
        .map(|&(n, v)| (n.to_string(), PropValue::Str(v.to_string())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

fn air<'a>(_: i32, _: i32, _: i32) -> Cell<'a> {
    [None, None]
}

fn context_at(rules: &dyn CellRules, state: &BlockState, pos: [i32; 3]) -> Context {
    rules.context(pos, state, None, &air)
}

/// A flat cross, moved as the cells move the state's model with this context.
fn corners(state: &BlockState, ctx: u32) -> Vec<[f32; 3]> {
    let shapes = cross(16.0, &ModelFace::new("a"));
    let mut model: Model = model_of(shapes, Material::plain(Opacity::Cutout));
    apply(&mut model, state, ctx >> nudge::SHIFT);
    model
        .parts
        .iter()
        .flat_map(|part| match &part.shape {
            Shape::Quad { corners, .. } => corners.to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn every_moving_plant_is_found_from_its_states() {
    // Every name of the table that Bedrock has as a block of its own.
    for name in "short_grass fern short_dry_grass tall_dry_grass dandelion golden_dandelion \
        poppy allium azure_bluet red_tulip orange_tulip white_tulip pink_tulip oxeye_daisy \
        cornflower wither_rose lily_of_the_valley open_eyeblossom closed_eyeblossom sunflower \
        mangrove_propagule bamboo_sapling torchflower lilac rose_bush tall_grass large_fern \
        bamboo crimson_roots hanging_roots pointed_dripstone sulfur_spike blue_orchid peony \
        warped_roots nether_sprouts pitcher_plant"
        .split_whitespace()
    {
        assert_eq!(plant(&state(name, &[])), Some(name));
    }
    let old: &[(&str, &str, &str, &str)] = &[
        ("small_dripleaf_block", "", "", "small_dripleaf"),
        ("tallgrass", "tall_grass_type", "default", "short_grass"),
        ("tallgrass", "tall_grass_type", "fern", "short_grass"),
        ("seagrass", "sea_grass_type", "double_bot", "tall_seagrass"),
        ("seagrass", "sea_grass_type", "double_top", "tall_seagrass"),
        ("yellow_flower", "", "", "dandelion"),
        ("red_flower", "flower_type", "poppy", "poppy"),
        ("red_flower", "flower_type", "orchid", "blue_orchid"),
        ("red_flower", "flower_type", "allium", "allium"),
        ("red_flower", "flower_type", "houstonia", "azure_bluet"),
        ("red_flower", "flower_type", "tulip_red", "red_tulip"),
        ("red_flower", "flower_type", "tulip_orange", "orange_tulip"),
        ("red_flower", "flower_type", "tulip_white", "white_tulip"),
        ("red_flower", "flower_type", "tulip_pink", "pink_tulip"),
        ("red_flower", "flower_type", "oxeye", "oxeye_daisy"),
        ("red_flower", "flower_type", "cornflower", "cornflower"),
        (
            "red_flower",
            "flower_type",
            "lily_of_the_valley",
            "lily_of_the_valley",
        ),
        (
            "double_plant",
            "double_plant_type",
            "sunflower",
            "sunflower",
        ),
        ("double_plant", "double_plant_type", "syringa", "lilac"),
        ("double_plant", "double_plant_type", "grass", "tall_grass"),
        ("double_plant", "double_plant_type", "fern", "large_fern"),
        ("double_plant", "double_plant_type", "rose", "rose_bush"),
        ("double_plant", "double_plant_type", "paeonia", "peony"),
    ];
    for &(name, key, value, want) in old {
        assert_eq!(plant(&state(name, &[(key, value)])), Some(want), "{value}");
    }
}

#[test]
fn blocks_outside_the_table_never_move() {
    for name in [
        "air",
        "stone",
        "water",
        "reeds",
        "sapling",
        "web",
        "brown_mushroom",
        "kelp",
        "tube_coral",
        "wheat",
        "flower_pot",
        "frame",
        "standing_sign",
    ] {
        let state = state(name, &[]);
        assert_eq!(plant(&state), None, "{name}");
        // The same as without any move (water uses all of its context for its shape).
        let at = context_at(&BedrockRules, &state, [3, 0, 9]);
        assert_eq!(at, context_at(rules(false), &state, [3, 0, 9]), "{name}");
    }
    let short = state("seagrass", &[("sea_grass_type", "default")]);
    assert!(!BedrockRules.needs_context(&short));
}

#[test]
fn both_halves_of_a_tall_plant_move_the_same() {
    let half = |upper| {
        let mut state = state("tall_grass", &[]);
        state
            .properties
            .push(("upper_block_bit".to_string(), PropValue::Int(upper)));
        state
    };
    for x in 0..20 {
        let lower = context_at(&BedrockRules, &half(0), [x, 4, 7]).layer0;
        let upper = context_at(&BedrockRules, &half(1), [x, 5, 7]).layer0;
        assert_eq!(lower, upper);
        assert_eq!(corners(&half(0), lower), corners(&half(1), upper));
    }
}

#[test]
fn a_plant_moves_in_either_layer_and_beside_water() {
    let (grass, water) = (state("short_grass", &[]), state("water", &[]));
    let moved = nudge::number(3, 9) << nudge::SHIFT;
    let still = context_at(&BedrockRules, &water, [3, 1, 9]).layer0;
    let ctx = BedrockRules.context([3, 1, 9], &water, Some(&grass), &air);
    assert_eq!(ctx.layer1, moved);
    assert_eq!(ctx.layer0, still);
    let ctx = BedrockRules.context([3, 1, 9], &grass, Some(&water), &air);
    assert_eq!(ctx.layer0, moved);
    assert_eq!(ctx.layer1, still);
    assert_ne!(corners(&grass, moved), corners(&grass, 0));
}

#[test]
fn a_plant_needs_no_neighbours_so_the_move_has_the_context_to_itself() {
    for name in ["short_grass", "tallgrass", "bamboo", "pointed_dripstone"] {
        let state = state(name, &[]);
        assert!(!needs_neighbours(&state) && BedrockRules.needs_context(&state));
    }
}

#[test]
fn seen_from_above_every_plant_is_in_the_middle() {
    let grass = state("short_grass", &[]);
    assert!(!rules(false).needs_context(&grass));
    assert_eq!(context_at(rules(false), &grass, [3, 0, 9]).layer0, 0);
    assert_ne!(context_at(rules(true), &grass, [3, 0, 9]).layer0, 0);
}
