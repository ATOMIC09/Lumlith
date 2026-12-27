//! Which Bedrock states are plants that stand beside the middle of their block
//! ([`blocks::nudge`]).

use blocks::{Model, nudge};
use world::{BlockState, PropValue};

/// The flower a `red_flower` of an old chunk is, by its `flower_type`; `None` for other blocks
/// and unknown kinds.
pub(crate) fn flower(state: &BlockState) -> Option<&'static str> {
    if state.name.strip_prefix("minecraft:").unwrap_or(&state.name) != "red_flower" {
        return None;
    }
    let kind = state.properties.iter().find_map(|(k, v)| match v {
        PropValue::Str(v) if k == "flower_type" => Some(v.as_str()),
        _ => None,
    })?;
    Some(match kind {
        "poppy" => "poppy",
        "orchid" => "blue_orchid",
        "allium" => "allium",
        "houstonia" => "azure_bluet",
        "tulip_red" => "red_tulip",
        "tulip_orange" => "orange_tulip",
        "tulip_white" => "white_tulip",
        "tulip_pink" => "pink_tulip",
        "oxeye" => "oxeye_daisy",
        "cornflower" => "cornflower",
        "lily_of_the_valley" => "lily_of_the_valley",
        _ => return None,
    })
}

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
        "red_flower" => flower(state).unwrap_or("poppy"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockdata::TextureError;
    use crate::{models, shown_names};

    fn state(name: &str, kind: Option<&str>) -> BlockState {
        let property = |k: &str| ("flower_type".to_string(), PropValue::Str(k.to_string()));
        BlockState {
            name: format!("minecraft:{name}"),
            properties: kind.map(property).into_iter().collect(),
        }
    }

    #[test]
    fn an_old_flower_is_built_and_named_as_its_kind() {
        // The model, and the block whose textures it asked for.
        let built = |state: &BlockState| {
            let asked = std::cell::RefCell::new(Vec::new());
            let built = models::build_with(
                &|name| {
                    asked.borrow_mut().push(name.to_string());
                    Err(TextureError::NoTextures)
                },
                state,
            );
            (built, asked.into_inner())
        };
        for (kind, name, said) in [
            ("poppy", "poppy", "Poppy"),
            ("orchid", "blue_orchid", "Blue orchid"),
            ("allium", "allium", "Allium"),
            ("houstonia", "azure_bluet", "Azure bluet"),
            ("tulip_red", "red_tulip", "Red tulip"),
            ("tulip_orange", "orange_tulip", "Orange tulip"),
            ("tulip_white", "white_tulip", "White tulip"),
            ("tulip_pink", "pink_tulip", "Pink tulip"),
            ("oxeye", "oxeye_daisy", "Oxeye daisy"),
            ("cornflower", "cornflower", "Cornflower"),
            (
                "lily_of_the_valley",
                "lily_of_the_valley",
                "Lily of the valley",
            ),
        ] {
            let old = state("red_flower", Some(kind));
            assert_eq!(flower(&old), Some(name));
            assert_eq!(built(&old), built(&state(name, None)), "{kind}");
            assert_eq!(shown_names::block(&old), said);
        }
    }

    #[test]
    fn small_dripleaf_stays_in_the_middle() {
        assert_eq!(plant(&state("small_dripleaf_block", None)), None);
        assert_eq!(plant(&state("poppy", None)), Some("poppy"));
    }
}
