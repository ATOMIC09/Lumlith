//! The way through a chosen block: from group to group, and block by block inside one.

use std::sync::Arc;

use eframe::egui::Context;
use project::{Sought, Spots};

use super::job::Job;
use super::{Ask, Chosen, Env, Finder, rows};
use crate::world_info::commas;

/// The group of a chosen block that is looked at, and the block in it.
#[derive(Default)]
pub(super) struct Walk {
    group: usize,
    at: usize,
    /// The blocks of the group, nearest first; dropped, and so cancelled, when it is left.
    pub(super) blocks: Option<Job<Vec<[i32; 3]>>>,
}

/// What the card counts.
#[derive(Debug, PartialEq)]
pub(super) struct Counts {
    /// "103 blocks".
    pub(super) total: String,
    /// The groups and then the blocks of one: "Group 1 of 3", and whether its arrows act.
    pub(super) rows: [(String, bool); 2],
}

impl Counts {
    /// Of `total` blocks, block `at` of the group `group` among `groups`: it has `number`
    /// blocks, of which `held` can be stepped through.
    fn new(
        total: u64,
        (group, groups): (usize, usize),
        (at, number, held): (usize, u64, usize),
    ) -> Counts {
        let unit = if total == 1 { "block" } else { "blocks" };
        let row = |what: &str, at: usize, of: u64| {
            format!("{what} {} of {}", commas(at as u64 + 1), commas(of))
        };
        Counts {
            total: format!("{} {unit}", commas(total)),
            rows: [
                (row("Group", group, groups as u64), groups > 1),
                (row("Block", at, number), held > 1),
            ],
        }
    }
}

impl Walk {
    /// The blocks of the group, once they are read.
    pub(super) fn held(&self) -> &[[i32; 3]] {
        let read = self.blocks.as_ref().and_then(|j| j.get());
        read.and_then(|r| r.as_ref().ok())
            .map_or(&[], Vec::as_slice)
    }

    /// The block looked at; until the group is read, its first.
    pub(super) fn block(&self, spots: &Spots) -> Option<[i32; 3]> {
        let first = spots.groups.get(self.group).map(|g| g.nearest);
        self.held().get(self.at).copied().or(first)
    }

    /// What the card counts; `None` when there is no block.
    pub(super) fn counts(&self, spots: &Spots) -> Option<Counts> {
        let group = spots.groups.get(self.group)?;
        Some(Counts::new(
            spots.total,
            (self.group, spots.groups.len()),
            (self.at, group.number, self.held().len()),
        ))
    }
}

impl Finder {
    /// Starts reading the blocks of a group that was reached; true when it did.
    pub(super) fn follow(&mut self, ctx: &Context, env: &Env<'_>) -> bool {
        let Some(Chosen::Block {
            id, spots, walk, ..
        }) = &mut self.chosen
        else {
            return false;
        };
        let Some(Ok(spots)) = spots.get() else {
            return false;
        };
        if walk.blocks.is_some() || spots.groups.is_empty() {
            return false;
        }
        let (world, dim, id) = (Arc::clone(env.world), env.dim, id.clone());
        let (spots, group) = (Arc::clone(spots), walk.group);
        walk.blocks = Some(Job::start(ctx, move |state| {
            world
                .open
                .group_blocks(dim, Sought::Block(&id), &spots, group, state)
        }));
        true
    }

    /// Goes to the next or the previous group, and there to its first block.
    pub(super) fn walk_groups(&mut self, on: bool, asks: &mut Vec<Ask>) {
        let Some(Chosen::Block { spots, walk, .. }) = &mut self.chosen else {
            return;
        };
        let Some(Ok(spots)) = spots.get() else {
            return;
        };
        let group = rows::step(walk.group, spots.groups.len(), on);
        if group == walk.group {
            return;
        }
        *walk = Walk {
            group,
            ..Walk::default()
        };
        if let Some([x, y, z]) = walk.block(spots) {
            asks.push(Ask::GoTo(x, Some(y), z));
        }
    }

    /// Goes to the next or the previous block of the group.
    pub(super) fn walk_blocks(&mut self, on: bool, asks: &mut Vec<Ask>) {
        let Some(Chosen::Block { walk, .. }) = &mut self.chosen else {
            return;
        };
        let at = rows::step(walk.at, walk.held().len(), on);
        if let Some(&[x, y, z]) = walk.held().get(at) {
            walk.at = at;
            asks.push(Ask::GoTo(x, Some(y), z));
        }
    }
}

#[cfg(test)]
mod tests;
