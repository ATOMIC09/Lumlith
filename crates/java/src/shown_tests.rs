use super::*;
use crate::items::tests::game;
use crate::testing::TempDir;
use crate::things::shown_to_text;

fn air(things: &[Shown]) -> BlockState {
    let text = PropValue::Str(shown_to_text(things));
    BlockState::new(world::AIR, vec![(SHOWS.to_owned(), text)])
}

fn frame(at: [i32; 3]) -> Shown {
    let item = r#"{"colour":null,"id":"stone","map":null}"#;
    Shown {
        at,
        name: ITEM_FRAME.to_owned(),
        properties: vec![
            ("facing".to_owned(), "south".to_owned()),
            ("item".to_owned(), item.to_owned()),
        ],
    }
}

#[test]
fn a_cell_of_air_has_only_what_shows_in_it() {
    let dir = TempDir::new("shown");
    let files = game(&dir);
    let own = || panic!("air has no block of its own");
    let (family, model) = joined(&files, &air(&[frame([0; 3])]), 0, own);
    assert_eq!(family, Family::Special);
    assert!(!model.parts.is_empty());
    assert!(!model.fallback);
    // Wholly outside: left out.
    let (family, model) = joined(&files, &air(&[frame([1, 0, 0])]), 0, own);
    assert_eq!((family, model), (Family::Air, Model::air()));
}

#[test]
fn a_block_from_the_next_cell_is_moved_and_what_cannot_be_built_is_left_out() {
    let dir = TempDir::new("shown-blocks");
    let files = game(&dir);
    let thing = |name: &str, at| Shown {
        at,
        name: name.to_owned(),
        properties: Vec::new(),
    };
    let things = [
        thing("minecraft:creeper_head", [0, -1, 0]),
        thing("minecraft:unheard_of", [0; 3]),
    ];
    let own = || (Family::Cube, Model::air());
    // A head of the cell below stays below.
    let (_, model) = joined(&files, &air(&things), 0, own);
    assert!(model.parts.is_empty());
    // Beside its own block it joins the block's parts.
    let mut state = air(&[thing("minecraft:creeper_head", [0; 3])]);
    state.name = "minecraft:stone".into();
    let (family, model) = joined(&files, &state, 0, own);
    assert_eq!(family, Family::Cube);
    assert!(!model.parts.is_empty());
}
