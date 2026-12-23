//! Double chests: two chests side by side that name each other are one large chest.

use std::collections::BTreeMap;

use blocks::{Face, Model};
use world::BlockState;

use super::{Detail, short_name};
use crate::entities::{BlockEntity, BlockEntityKind};
use crate::models::{cardinal_front, double_chest_half, face_offset, is_double_chest};

/// The other half of every chest of a pair, from whichever half records it.
pub(crate) fn pairs(entities: &[BlockEntity]) -> BTreeMap<[i32; 3], [i32; 3]> {
    let mut partner = BTreeMap::new();
    for entity in entities {
        let BlockEntityKind::Chest {
            pair: Some([x, z]), ..
        } = entity.kind
        else {
            continue;
        };
        let at = entity.pos;
        let other = [x, at[1], z];
        if (at[0].abs_diff(x) + at[2].abs_diff(z)) != 1 {
            continue;
        }
        partner.entry(at).or_insert(other);
        partner.entry(other).or_insert(at);
    }
    partner
}

/// The chest state of a cell and what kind it is (oxidation and wax aside).
fn chest(states: &[BlockState]) -> Option<(&BlockState, &str)> {
    let state = states.iter().find(|s| is_double_chest(short_name(s)))?;
    let name = short_name(state);
    let kind = if name.ends_with("copper_chest") {
        "copper_chest"
    } else {
        name
    };
    Some((state, kind))
}

/// The front of the chests of a pair and whether the one at `pos` is its left half, when the two
/// make a large chest. `here` are the block states of `pos` and `there` those of `other`; `None`
/// for a cell that is not known, which is taken to fit.
pub(crate) fn left_half(
    pos: [i32; 3],
    other: [i32; 3],
    here: &[BlockState],
    there: Option<&[BlockState]>,
) -> Option<(Face, bool)> {
    let (state, kind) = chest(here)?;
    let front = cardinal_front(state)?;
    if let Some(states) = there {
        let (there, other_kind) = chest(states)?;
        if other_kind != kind || cardinal_front(there) != Some(front) {
            return None;
        }
    }
    // The viewer in front has this on the right.
    let (x, _, z) = face_offset(front);
    let right = [z, 0, -x];
    let towards: [i32; 3] = std::array::from_fn(|a| other[a] - pos[a]);
    let left = if towards == right {
        true
    } else if towards == right.map(|v| -v) {
        false
    } else {
        return None;
    };
    debug_assert!(!matches!(front, Face::Up | Face::Down));
    Some((front, left))
}

/// The half of the large chest at `pos`, whose other half is at `other`. `cell` gives the block
/// states of a cell of the scene; the other half may lie outside it.
pub(super) fn half<'a>(
    pos: [i32; 3],
    other: [i32; 3],
    cell: &impl Fn([i32; 3]) -> Option<(&'a [BlockState], &'a Model)>,
) -> Option<Detail> {
    let here = cell(pos)?.0;
    let (front, left) = left_half(pos, other, here, cell(other).map(|c| c.0))?;
    let (state, _) = chest(here)?;
    Some(Detail {
        cell: pos,
        replace: true,
        parts: double_chest_half(short_name(state), front, left)?.parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::PropValue;

    fn entity(pos: [i32; 3], pair: Option<[i32; 2]>) -> BlockEntity {
        BlockEntity {
            pos,
            kind: BlockEntityKind::Chest { pair, lead: true },
        }
    }

    fn state(name: &str, front: &str) -> BlockState {
        BlockState::new(
            format!("minecraft:{name}"),
            vec![(
                "minecraft:cardinal_direction".to_string(),
                PropValue::Str(front.to_string()),
            )],
        )
    }

    #[test]
    fn a_pair_is_found_from_the_one_half_that_names_the_other() {
        let found = pairs(&[entity([4, 0, 5], Some([5, 5])), entity([5, 0, 5], None)]);
        assert_eq!(found[&[4, 0, 5]], [5, 0, 5]);
        assert_eq!(found[&[5, 0, 5]], [4, 0, 5]);
        // A partner that is not beside it is not believed.
        assert!(pairs(&[entity([4, 0, 5], Some([9, 5]))]).is_empty());
    }

    #[test]
    fn each_half_is_left_or_right_as_the_front_tells() {
        let model = Model::air();
        for (front, other, left) in [
            ("south", [1, 0, 0], true),
            ("south", [-1, 0, 0], false),
            ("north", [1, 0, 0], false),
            ("north", [-1, 0, 0], true),
            ("east", [0, 0, -1], true),
            ("east", [0, 0, 1], false),
            ("west", [0, 0, 1], true),
            ("west", [0, 0, -1], false),
        ] {
            let states = [state("chest", front)];
            let got = half([0; 3], other, &|_| Some((&states[..], &model))).unwrap();
            let expected = double_chest_half("chest", cardinal_front(&states[0]).unwrap(), left);
            assert_eq!(got.parts, expected.unwrap().parts, "{front} {other:?}");
            assert!(got.replace);
        }
    }

    #[test]
    fn unlike_chests_stay_single() {
        let model = Model::air();
        let plain = [state("chest", "south")];
        let trapped = [state("trapped_chest", "south")];
        let turned = [state("chest", "north")];
        for other in [&trapped[..], &turned[..]] {
            let cell = |p: [i32; 3]| {
                Some(if p[0] == 0 {
                    (&plain[..], &model)
                } else {
                    (other, &model)
                })
            };
            assert_eq!(half([0; 3], [1, 0, 0], &cell), None);
        }
        // Waxed and unwaxed copper chests of any age make one.
        let a = [state("copper_chest", "south")];
        let b = [state("waxed_exposed_copper_chest", "south")];
        let cell = |p: [i32; 3]| Some((if p[0] == 0 { &a[..] } else { &b[..] }, &model));
        assert!(half([0; 3], [1, 0, 0], &cell).is_some());
    }
}
