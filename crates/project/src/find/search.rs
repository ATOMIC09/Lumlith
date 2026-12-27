//! What a typed text finds, and coordinates typed as text.

use super::{BiomeHeld, BlockHeld, Holdings, SignHeld, fold};

/// The most hits of a group that [`Holdings::search`] gives.
pub const HIT_LIMIT: usize = 5;

/// The best hits of one kind and how many there are besides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group<T> {
    /// The best, at most [`HIT_LIMIT`].
    pub shown: Vec<T>,
    /// The hits that are not shown.
    pub more: usize,
}

/// The hits of a search, in groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hits {
    /// Biomes, the most widespread first within a rank.
    pub biomes: Group<BiomeHeld>,
    /// Signs, the nearest first within a rank.
    pub signs: Group<SignHeld>,
    /// Blocks, the most frequent first within a rank.
    pub blocks: Group<BlockHeld>,
}

/// How well a text fits: the whole of it, its beginning, or a part.
fn rank(text: &str, typed: &str) -> u8 {
    match text.strip_prefix(typed) {
        Some("") => 0,
        Some(_) => 1,
        None => 2,
    }
}

/// The rank of a name whose words begin with every typed word, as blocks are found: 0 for the
/// whole name, 1 for its beginning, 2 else; `None` for a name that does not fit or a blank text.
pub fn name_rank(name: &str, typed: &str) -> Option<u8> {
    let typed = fold(typed);
    let typed = typed.as_str();
    if typed.is_empty() {
        return None;
    }
    let name = fold(name);
    let begins = |word: &str| name.split(' ').any(|w| w.starts_with(word));
    typed.split(' ').all(begins).then(|| rank(&name, typed))
}

/// The best of the ranked hits, which come in the order that decides among equals.
fn group<'a, T: Clone + 'a, K: Ord + Copy>(hits: impl Iterator<Item = (K, &'a T)>) -> Group<T> {
    let mut hits: Vec<(K, &T)> = hits.collect();
    // Stable, so equals keep their order.
    hits.sort_by_key(|h| h.0);
    let more = hits.len().saturating_sub(HIT_LIMIT);
    let shown = hits.into_iter().take(HIT_LIMIT).map(|h| h.1.clone());
    Group {
        shown: shown.collect(),
        more,
    }
}

impl Holdings {
    /// The hits of a typed text; nothing for a blank one. Small and capital letters are the
    /// same, and so are `_` and a space. `near` is x and z, for the signs.
    pub fn search(&self, text: &str, near: [i32; 2]) -> Hits {
        let typed = fold(text);
        let typed = typed.as_str();
        let wanted = !typed.is_empty();
        let blocks = self.blocks.iter().filter(|_| wanted);
        let biomes = self.biomes.iter().filter(|_| wanted);
        let signs = self.signs.iter().filter(|_| wanted);
        let distance = |[x, _, z]: [i32; 3]| {
            let square = |a: i32, b: i32| u64::from(a.abs_diff(b)).pow(2);
            square(x, near[0]).saturating_add(square(z, near[1]))
        };
        Hits {
            biomes: group(biomes.filter_map(|b| Some((name_rank(&b.name, typed)?, b)))),
            signs: group(signs.filter_map(|s| {
                let text = fold(&s.text);
                let found = text.contains(typed);
                found.then(|| ((rank(&text, typed), distance(s.pos)), s))
            })),
            blocks: group(blocks.filter_map(|b| Some((name_rank(&b.name, typed)?, b)))),
        }
    }
}

/// A place typed as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedPlace {
    /// East.
    pub x: i32,
    /// Up, when three numbers were typed.
    pub y: Option<i32>,
    /// South.
    pub z: i32,
}

/// Reads `x z` or `x y z`, whole numbers parted by spaces or commas; `None` for anything else.
pub fn parse_place(text: &str) -> Option<TypedPlace> {
    let numbers = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<i32>().ok())
        .collect::<Option<Vec<i32>>>()?;
    match numbers[..] {
        [x, z] => Some(TypedPlace { x, y: None, z }),
        [x, y, z] => Some(TypedPlace { x, y: Some(y), z }),
        _ => None,
    }
}
