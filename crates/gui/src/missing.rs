//! The blocks an opened world shows that the game has no files for: what was found, and what the
//! panel says of them.

use std::collections::{BTreeMap, BTreeSet};

use project::Edition;
use world::{Dimension, RegionPos};

pub mod panel;

/// The most names the panel lists.
pub const MOST_NAMES: usize = 12;

/// What was found while drawing, for as long as the world is open.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    /// Per identifier: the columns of each region of the map that show it.
    map: BTreeMap<String, BTreeMap<(Dimension, RegionPos), u64>>,
    /// Per identifier seen in 3D or isometric: the cells of the box that had most.
    other: BTreeMap<String, u64>,
}

impl Tally {
    /// Takes in what a painted region shows. A region painted again, also at another height,
    /// counts once, with the most columns it had.
    pub fn region(&mut self, dim: Dimension, region: RegionPos, found: &[(String, u64)]) {
        for (name, columns) in found {
            let regions = self.map.entry(name.clone()).or_default();
            let held = regions.entry((dim, region)).or_default();
            *held = (*held).max(*columns);
        }
    }

    /// Takes in what a box of 3D has, in cells.
    pub fn cells(&mut self, found: &[(String, u64)]) {
        for (name, cells) in found {
            let held = self.other.entry(name.clone()).or_default();
            *held = (*held).max(*cells);
        }
    }

    /// Takes in what the isometric view shows.
    pub fn seen<'a>(&mut self, names: impl IntoIterator<Item = &'a String>) {
        for name in names {
            self.other.entry(name.clone()).or_default();
        }
    }

    /// How many kinds of blocks are missing.
    pub fn count(&self) -> usize {
        let only = self.other.keys().filter(|n| !self.map.contains_key(*n));
        self.map.len() + only.count()
    }

    /// The identifiers, most common first: by the columns of the map that show them, then those
    /// the map has not seen, by cells.
    pub fn ordered(&self) -> Vec<&str> {
        let columns = self
            .map
            .iter()
            .map(|(name, regions)| (name, regions.values().sum::<u64>()));
        let only = self
            .other
            .iter()
            .filter(|(name, _)| !self.map.contains_key(*name))
            .map(|(name, &cells)| (name, cells));
        sorted(columns.collect())
            .into_iter()
            .chain(sorted(only.collect()))
            .map(|(name, _)| name.as_str())
            .collect()
    }
}

/// The largest count first; equal ones by identifier.
fn sorted(mut list: Vec<(&String, u64)>) -> Vec<(&String, u64)> {
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    list
}

/// What the groups depend on besides the names.
#[derive(Clone, Debug)]
pub struct Game {
    /// The edition of the world.
    pub edition: Edition,
    /// For a Java world saved by a newer version than the game used: that game's version.
    pub older: Option<String>,
    /// A snapshot saved the world.
    pub snapshot: bool,
}

/// Whether a world of data version `world` is newer than a game of `game`.
pub fn is_newer(world: i32, game: u32) -> bool {
    i64::from(world) > i64::from(game)
}

/// One group of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// What is wrong with them.
    pub heading: String,
    /// What helps, under the names.
    pub says: Option<&'static str>,
    /// Each name with its place in the order of all names.
    pub names: Vec<(usize, String)>,
}

/// What helps against blocks a newer game has.
const START_NEWEST: &str =
    "Start the newest Minecraft once in the launcher, then open this world again.";

/// The groups of `ordered`, only those that have blocks; `name` is the game's name for one.
pub fn groups(ordered: &[&str], game: &Game, name: impl Fn(&str) -> String) -> Vec<Group> {
    let group = |heading: String, says| Group {
        heading,
        says,
        names: Vec::new(),
    };
    let older = game.older.as_deref();
    let mods = match game.edition {
        Edition::Java => "mods",
        Edition::Bedrock => "add-ons",
    };
    let mut groups = [
        group(
            format!("Not in your game (Java {})", older.unwrap_or_default()),
            (!game.snapshot).then_some(START_NEWEST),
        ),
        group(format!("Lumlith can't draw blocks from {mods} yet"), None),
        group("Lumlith doesn't know these blocks yet".to_string(), None),
    ];
    for (place, &identifier) in ordered.iter().enumerate() {
        let vanilla = identifier
            .split_once(':')
            .is_none_or(|(space, _)| space == "minecraft");
        let at = match (vanilla, older) {
            (false, _) => 1,
            (true, Some(_)) => 0,
            (true, None) => 2,
        };
        let mut shown = name(identifier);
        // Without a name of the game's.
        if shown.contains(':') {
            shown = from_identifier(identifier);
        }
        groups[at].names.push((place, shown));
    }
    groups.into_iter().filter(|g| !g.names.is_empty()).collect()
}

/// A name made from an identifier: `minecraft:leaf_litter` is "Leaf litter".
pub fn from_identifier(identifier: &str) -> String {
    let id = identifier.split_once(':').map_or(identifier, |(_, id)| id);
    let words = id.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// How many names each group lists when there is room for `rows` rows: at most [`MOST_NAMES`]
/// in all, the most common first, but at least one of each group. A group that does not list all
/// has one row more, which says how many it leaves out.
pub fn listed(groups: &[Group], rows: usize) -> Vec<usize> {
    let all: BTreeSet<usize> = groups
        .iter()
        .flat_map(|g| g.names.iter().map(|n| n.0))
        .collect();
    let mut most = all.len().min(MOST_NAMES);
    loop {
        // One of each group, then the rest in the order of all names.
        let firsts: BTreeSet<usize> = groups.iter().map(|g| g.names[0].0).collect();
        let rest = all.difference(&firsts);
        let chosen: BTreeSet<usize> = firsts
            .iter()
            .chain(rest.take(most.saturating_sub(firsts.len())))
            .copied()
            .collect();
        let shown: Vec<usize> = groups
            .iter()
            .map(|g| g.names.iter().filter(|n| chosen.contains(&n.0)).count())
            .collect();
        let more = shown
            .iter()
            .zip(groups)
            .filter(|(s, g)| **s < g.names.len());
        if shown.iter().sum::<usize>() + more.count() <= rows || most <= groups.len() {
            return shown;
        }
        most -= 1;
    }
}

#[cfg(test)]
mod tests;
