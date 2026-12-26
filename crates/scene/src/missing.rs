//! Which blocks of a cell the game has no files for.

use blocks::Context;
use world::BlockState;

use crate::CellModels;

/// Whether `state` is water, which is never named for the block it surrounds.
fn is_water(state: &BlockState) -> bool {
    matches!(
        state.name.as_str(),
        "minecraft:water" | "minecraft:flowing_water"
    )
}

/// The identifiers to name for a cell whose model is a fallback.
///
/// In a cell of two layers that is the layer whose own model is a fallback, never the water
/// around it.
pub fn missing_names<'a>(
    cells: &mut (impl CellModels + ?Sized),
    layer0: &'a BlockState,
    layer1: Option<&'a BlockState>,
) -> Vec<&'a str> {
    let blocks: Vec<&BlockState> = std::iter::once(layer0)
        .chain(layer1)
        .filter(|s| !is_water(s))
        .collect();
    match blocks.len() {
        // Water alone has no files.
        0 => vec![&layer0.name],
        1 => vec![&blocks[0].name],
        _ => {
            let alone: Vec<&str> = blocks
                .iter()
                .filter(|s| cells.model(s, None, Context::default()).fallback)
                .map(|s| s.name.as_str())
                .collect();
            if alone.is_empty() {
                vec![&layer0.name]
            } else {
                alone
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use blocks::ModelId;

    use super::*;
    use crate::{CellModel, CellRules};

    /// Has no files for the blocks of the namespace `new`.
    struct Cells;

    impl CellModels for Cells {
        fn rules(&self) -> &dyn CellRules {
            unimplemented!("not asked for")
        }

        fn model(&mut self, state: &BlockState, _: Option<&BlockState>, _: Context) -> CellModel {
            CellModel {
                id: ModelId(0),
                fallback: state.name.starts_with("new:"),
            }
        }
    }

    #[test]
    fn water_is_never_named_for_what_stands_in_it() {
        let state = |name: &str| BlockState::new(name, vec![]);
        let (water, grass, fern) = (
            state("minecraft:water"),
            state("new:grass"),
            state("minecraft:fern"),
        );
        let names = |a, b| missing_names(&mut Cells, a, b);
        assert_eq!(names(&grass, Some(&water)), ["new:grass"]);
        assert_eq!(names(&water, Some(&grass)), ["new:grass"]);
        assert_eq!(names(&fern, Some(&grass)), ["new:grass"]);
        assert_eq!(names(&grass, None), ["new:grass"]);
        assert_eq!(names(&water, None), ["minecraft:water"]);
    }
}
