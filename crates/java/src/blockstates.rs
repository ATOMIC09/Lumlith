//! The block state files: which models a state is drawn with.

use std::sync::Arc;

use serde_json::{Map, Value};
use world::BlockState;

use crate::GameFiles;
use crate::state::{property, short_name};

/// The most slots a multipart state can have; far above what the game's weights ask for.
const MAX_SLOTS: u32 = 1 << 16;

/// One model a state may be drawn with, and how it is turned.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Choice {
    pub(crate) model: String,
    /// The turns about x, y and z in degrees.
    pub(crate) turn: [i32; 3],
    pub(crate) uvlock: bool,
    pub(crate) weight: u32,
}

/// The condition of a multipart entry.
#[derive(Debug, PartialEq)]
pub(crate) enum When {
    /// Every property has one of its values; with no property it always holds.
    All(Vec<(String, Vec<String>)>),
    Or(Vec<When>),
    And(Vec<When>),
}

impl When {
    fn holds(&self, state: &BlockState) -> bool {
        match self {
            When::All(wanted) => wanted.iter().all(|(key, values)| {
                property(state, key).is_some_and(|v| values.contains(&v.into()))
            }),
            When::Or(any) => any.iter().any(|w| w.holds(state)),
            When::And(all) => all.iter().all(|w| w.holds(state)),
        }
    }
}

/// A variant key: the properties that must be equal, with the choices.
type Variant = (Vec<(String, String)>, Vec<Choice>);

/// The content of one block state file.
#[derive(Debug, PartialEq)]
pub(crate) enum Definition {
    Variants(Vec<Variant>),
    Multipart(Vec<(When, Vec<Choice>)>),
}

/// The definition of the state's block; `None` when the file is missing or damaged.
pub(crate) fn definition(files: &GameFiles, state: &BlockState) -> Option<Arc<Definition>> {
    let name = short_name(state);
    files.parsed.definitions.get(name, || {
        let path = format!("assets/minecraft/blockstates/{name}.json");
        parse(&files.json(&path).ok()?).map(Arc::new)
    })
}

impl Definition {
    /// True when `test` holds for a model any state of the block may use.
    pub(crate) fn any_model(&self, test: impl Fn(&str) -> bool) -> bool {
        let lists: Vec<&Vec<Choice>> = match self {
            Definition::Variants(list) => list.iter().map(|v| &v.1).collect(),
            Definition::Multipart(list) => list.iter().map(|v| &v.1).collect(),
        };
        lists.into_iter().flatten().any(|c| test(&c.model))
    }

    /// The lists of choices that apply to the state: one for a variant, any number for a
    /// multipart; `None` when no variant matches.
    pub(crate) fn lists(&self, state: &BlockState) -> Option<Vec<&[Choice]>> {
        match self {
            Definition::Variants(variants) => variants
                .iter()
                .find(|(wanted, _)| {
                    wanted.iter().all(|(k, v)| match property(state, k) {
                        Some(have) => have == v.as_str(),
                        // The world reader takes `waterlogged` out of the state; only the
                        // sea pickle's file asks for it, and a pickle counts as wet.
                        None => k == "waterlogged" && v == "true",
                    })
                })
                .map(|(_, choices)| vec![choices.as_slice()]),
            Definition::Multipart(parts) => Some(
                parts
                    .iter()
                    .filter(|(when, _)| when.holds(state))
                    .map(|(_, choices)| choices.as_slice())
                    .collect(),
            ),
        }
    }

    /// How many different numbers [`Definition::picked`] tells apart for the state.
    ///
    /// For a variant it is the length of its list. For a multipart one number stands for all
    /// lists: a slot among the least common multiple of their total weights.
    pub(crate) fn count(&self, state: &BlockState) -> u32 {
        let Some(lists) = self.lists(state) else {
            return 1;
        };
        if lists.iter().all(|list| list.len() < 2) {
            return 1;
        }
        match self {
            Definition::Variants(_) => lists[0].len() as u32,
            Definition::Multipart(_) => {
                lists
                    .iter()
                    .filter(|list| list.len() > 1)
                    .fold(1, |slots, list| {
                        let total = total_weight(list);
                        let multiple =
                            u64::from(slots) / gcd(slots, total) as u64 * u64::from(total);
                        multiple.min(u64::from(MAX_SLOTS)) as u32
                    })
            }
        }
    }

    /// How a random number chooses among the state's looks.
    pub(crate) fn looks(&self, state: &BlockState) -> Looks {
        let count = self.count(state);
        if count < 2 {
            return Looks::One;
        }
        match (self, self.lists(state)) {
            (Definition::Variants(_), Some(lists)) => {
                let mut end = 0;
                Looks::Weighted(
                    lists[0]
                        .iter()
                        .map(|c| {
                            end += c.weight;
                            end
                        })
                        .collect(),
                )
            }
            _ => Looks::Even(count),
        }
    }

    /// The choices of the state at this number, one per list that applies.
    pub(crate) fn picked(&self, state: &BlockState, number: u32) -> Vec<&Choice> {
        let count = self.count(state);
        let number = number % count;
        let lists = self.lists(state).unwrap_or_default();
        lists
            .into_iter()
            .map(|list| {
                let at = match self {
                    Definition::Variants(_) => number as usize % list.len(),
                    Definition::Multipart(_) => {
                        weighted(list, u64::from(number % total_weight(list)))
                    }
                };
                &list[at]
            })
            .collect()
    }
}

/// How a state chooses among its looks, worked out so that choosing reads no file content.
#[derive(Debug)]
pub(crate) enum Looks {
    One,
    /// This many, all as likely.
    Even(u32),
    /// The choices of one list: the sum of the weights up to and with each.
    Weighted(Box<[u32]>),
}

impl Looks {
    /// The number of the look that a random `hash` picks.
    pub(crate) fn number(&self, hash: u64) -> u32 {
        match self {
            Looks::One => 0,
            Looks::Even(count) => (hash % u64::from(*count)) as u32,
            Looks::Weighted(ends) => {
                let slot = hash % u64::from(ends[ends.len() - 1]);
                ends.partition_point(|&end| u64::from(end) <= slot) as u32
            }
        }
    }
}

fn total_weight(list: &[Choice]) -> u32 {
    list.iter().map(|c| c.weight).sum()
}

/// The index of the choice in whose share `slot` (below the total weight) lies.
fn weighted(list: &[Choice], slot: u64) -> usize {
    let mut end = 0;
    for (i, choice) in list.iter().enumerate() {
        end += u64::from(choice.weight);
        if slot < end {
            return i;
        }
    }
    0
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The definition a block state file describes.
pub(crate) fn parse(json: &Value) -> Option<Definition> {
    if let Some(variants) = json.get("variants") {
        let mut list = Vec::new();
        for (key, value) in variants.as_object()? {
            let wanted = key
                .split(',')
                .filter_map(|pair| pair.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            list.push((wanted, choices(value)?));
        }
        Some(Definition::Variants(list))
    } else {
        let mut list = Vec::new();
        for part in json.get("multipart")?.as_array()? {
            let when = match part.get("when") {
                Some(when) => condition(when.as_object()?, 0)?,
                None => When::All(Vec::new()),
            };
            list.push((when, choices(part.get("apply")?)?));
        }
        Some(Definition::Multipart(list))
    }
}

/// A `when` object; nesting is cut at 32 as parent chains are.
fn condition(object: &Map<String, Value>, depth: u32) -> Option<When> {
    if depth > 32 {
        return None;
    }
    let nested = |value: &Value| {
        value
            .as_array()?
            .iter()
            .map(|v| condition(v.as_object()?, depth + 1))
            .collect::<Option<Vec<_>>>()
    };
    if let Some(value) = object.get("OR") {
        return Some(When::Or(nested(value)?));
    }
    if let Some(value) = object.get("AND") {
        return Some(When::And(nested(value)?));
    }
    let mut wanted = Vec::new();
    for (key, value) in object {
        let text = match value {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            _ => return None,
        };
        wanted.push((key.clone(), text.split('|').map(str::to_string).collect()));
    }
    Some(When::All(wanted))
}

/// One choice or a list of them; an empty list is damage.
fn choices(value: &Value) -> Option<Vec<Choice>> {
    let one = |v: &Value| {
        let turn = |key: &str| {
            let degrees = v.get(key).and_then(Value::as_i64).unwrap_or(0);
            degrees.rem_euclid(360) as i32
        };
        let weight = v.get("weight").and_then(Value::as_u64).unwrap_or(1);
        Some(Choice {
            model: v.get("model")?.as_str()?.to_string(),
            turn: [turn("x"), turn("y"), turn("z")],
            uvlock: v.get("uvlock").and_then(Value::as_bool).unwrap_or(false),
            weight: weight.clamp(1, 1000) as u32,
        })
    };
    let list: Vec<Choice> = match value.as_array() {
        Some(list) => list.iter().map(one).collect::<Option<_>>()?,
        None => vec![one(value)?],
    };
    (!list.is_empty()).then_some(list)
}
