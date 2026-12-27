//! Which Bedrock states are plants that stand beside the middle of their block
//! ([`blocks::nudge`]).

use blocks::{Model, nudge};
use world::{BlockState, PropValue};

/// The name in the table of moving plants for this state; `None` when the state stays. Older
/// states hold the kind of a plant in a property.
pub(crate) fn plant(state: &BlockState) -> Option<&str> {
    let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    let kind = |key: &str| {
        state.properties.iter().find_map(|(k, v)| match v {
            PropValue::Str(v) if k == key => Some(v.as_str()),
            _ => None,
        })
    };
    let name = match name {
        "tallgrass" => "short_grass",
        "seagrass" => match kind("sea_grass_type") {
            Some("double_bot" | "double_top") => "tall_seagrass",
            _ => return None,
        },
        "double_plant" => match kind("double_plant_type") {
            Some("syringa") => "lilac",
            Some("grass") => "tall_grass",
            Some("fern") => "large_fern",
            Some("rose") => "rose_bush",
            Some("paeonia") => "peony",
            _ => "sunflower",
        },
        "yellow_flower" => "dandelion",
        "red_flower" => match kind("flower_type") {
            Some("orchid") => "blue_orchid",
            Some("allium") => "allium",
            Some("houstonia") => "azure_bluet",
            Some("tulip_red") => "red_tulip",
            Some("tulip_orange") => "orange_tulip",
            Some("tulip_white") => "white_tulip",
            Some("tulip_pink") => "pink_tulip",
            Some("oxeye") => "oxeye_daisy",
            Some("cornflower") => "cornflower",
            Some("lily_of_the_valley") => "lily_of_the_valley",
            _ => "poppy",
        },
        "small_dripleaf_block" => "small_dripleaf",
        other => other,
    };
    nudge::range(name).map(|_| name)
}

/// Moves the model of a plant state by the move of this number; 0, a state that stays and a
/// stand-in for an unknown block leave it.
pub(crate) fn apply(model: &mut Model, state: &BlockState, number: u32) {
    if model.fallback {
        return;
    }
    if let Some(name) = plant(state) {
        nudge::apply(model, name, number);
    }
}
