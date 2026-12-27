use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use eframe::egui::{Rect, pos2};
use project::{Folders, MOST_SPOTS};
use world::Dimension;

use super::*;
use crate::opening::World;

fn world() -> Arc<World> {
    Arc::new(World {
        open: Arc::new(Folders::default().open_world("synthetic:demo").unwrap()),
        named: String::new(),
        key: PathBuf::new(),
        cache: None,
        own: None,
    })
}

fn env(world: &Arc<World>) -> Env<'_> {
    Env {
        world,
        dim: Dimension::Overworld,
        near: [3, -5],
        cut: None,
        highest: 320,
        area: Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 500.0)),
        places: &[],
        readable: true,
    }
}

/// A finder that has chosen the block `id` and has its places.
fn chosen(ctx: &Context, world: &Arc<World>, id: &str) -> Finder {
    let (held, what) = (Arc::clone(world), id.to_string());
    let spots = Job::start(ctx, move |state| {
        let dim = Dimension::Overworld;
        let spots = held.open.spots(dim, Sought::Block(&what), [3, -5], state);
        spots.map(|s| s.map(Arc::new))
    });
    let mut finder = Finder {
        chosen: Some(Chosen::Block {
            id: id.to_string(),
            spots,
            walk: Walk::default(),
            moved: false,
        }),
        ..Finder::default()
    };
    wait(&mut finder, ctx);
    finder
}

fn wait(finder: &mut Finder, ctx: &Context) {
    while finder.poll(ctx) {
        sleep(Duration::from_millis(5));
    }
}

fn parts(finder: &Finder) -> (&Spots, &Walk) {
    let Some(Chosen::Block { spots, walk, .. }) = &finder.chosen else {
        panic!("no block");
    };
    (spots.get().unwrap().as_ref().unwrap(), walk)
}

fn counts(finder: &Finder) -> Counts {
    let (spots, walk) = parts(finder);
    walk.counts(spots).unwrap()
}

fn went(asks: &mut Vec<Ask>) -> [i32; 3] {
    match asks.pop() {
        Some(Ask::GoTo(x, Some(y), z)) => [x, y, z],
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_single_block_has_both_rows_with_arrows_that_rest() {
    let one = Counts::new(1, (0, 1), (0, 1, 1));
    assert_eq!(one.total, "1 block");
    assert_eq!(one.rows[0], ("Group 1 of 1".to_string(), false));
    assert_eq!(one.rows[1], ("Block 1 of 1".to_string(), false));
    let many = Counts::new(12_500, (1, 3), (13, 12_000, 10_000));
    assert_eq!(many.total, "12,500 blocks");
    assert_eq!(many.rows[0], ("Group 2 of 3".to_string(), true));
    assert_eq!(many.rows[1], ("Block 14 of 12,000".to_string(), true));
}

#[test]
fn the_groups_step_round_and_a_group_left_while_read_is_dropped() {
    let (ctx, world) = (Context::default(), world());
    let mut finder = chosen(&ctx, &world, "oak fence");
    let groups = parts(&finder).0.groups.clone();
    assert!(groups.len() > 2, "{}", groups.len());
    let mut asks = Vec::new();

    // Until the group is read the number is said and the arrows of its blocks rest.
    let number = format!("Block 1 of {}", commas(groups[0].number));
    assert_eq!(counts(&finder).rows[1], (number, false));
    finder.walk_blocks(true, &mut asks);
    assert!(asks.is_empty());
    assert!(finder.follow(&ctx, &env(&world)));
    assert!(!finder.follow(&ctx, &env(&world)));

    // Back from the first comes the last; the reading has not been taken over.
    finder.walk_groups(false, &mut asks);
    assert_eq!(went(&mut asks), groups.last().unwrap().nearest);
    assert!(parts(&finder).1.blocks.is_none());
    finder.walk_groups(true, &mut asks);
    assert_eq!(went(&mut asks), groups[0].nearest);
    finder.walk_groups(true, &mut asks);
    assert_eq!(went(&mut asks), groups[1].nearest);

    finder.follow(&ctx, &env(&world));
    wait(&mut finder, &ctx);
    assert_eq!(parts(&finder).1.held().len() as u64, groups[1].number);
    assert_eq!(parts(&finder).1.held()[0], groups[1].nearest);
    let said = counts(&finder);
    assert!(said.rows[0].0.starts_with("Group 2 of "));
}

#[test]
fn more_than_the_most_spots_show_the_group_as_dots_over_the_tint() {
    let (ctx, world) = (Context::default(), world());
    let mut finder = chosen(&ctx, &world, "stone");
    finder.follow(&ctx, &env(&world));
    wait(&mut finder, &ctx);
    let total = parts(&finder).0.total;
    assert!(total > MOST_SPOTS as u64);
    let said = counts(&finder);
    assert_eq!(said.total, format!("{} blocks", commas(total)));
    assert_eq!(said.rows[0], ("Group 1 of 1".to_string(), false));
    assert_eq!(said.rows[1].0, format!("Block 1 of {}", commas(total)));
    // The one group has no other; its blocks step round.
    let mut asks = Vec::new();
    finder.walk_groups(true, &mut asks);
    assert!(asks.is_empty());
    let blocks = parts(&finder).1.held().to_vec();
    finder.walk_blocks(false, &mut asks);
    assert_eq!(went(&mut asks), *blocks.last().unwrap());
    finder.walk_blocks(true, &mut asks);
    assert_eq!(went(&mut asks), blocks[0]);
    finder.walk_blocks(true, &mut asks);
    assert_eq!(went(&mut asks), blocks[1]);
    finder.walk_blocks(false, &mut asks);
    let marks = finder.marks(Dimension::Overworld);
    assert!(!marks.chunks.is_empty());
    assert_eq!(marks.points.len(), MOST_SPOTS);
    assert_eq!(marks.ring, marks.points.first().copied());
}
