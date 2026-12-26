//! The texts of the rows, which rows a world has, and when its chunks are counted.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use project::{Counts, Edition, Facts, OpenWorld, Places};
use world::Dimension;

use super::rows::{Counted, Known, Row, Value, last_two, rows, size};
use super::*;

fn counts() -> Counts {
    Counts {
        chunks: vec![(Dimension::Overworld, 3698)],
        blocks: 148_842_077,
        kinds: 274,
        biomes: 1,
    }
}

fn labels(rows: &[Row]) -> Vec<&str> {
    let label = |row: &Row| match row {
        Row::Heading(words) | Row::Fact(words, _) => *words,
        Row::Line => "-",
        Row::Copy => "Copy",
    };
    rows.iter().map(label).collect()
}

fn value<'a>(rows: &'a [Row], label: &str) -> Option<&'a Value> {
    rows.iter().find_map(|row| match row {
        Row::Fact(l, value) if *l == label => value.as_ref(),
        _ => None,
    })
}

fn known<'a>(
    edition: Option<Edition>,
    facts: Option<&'a Facts>,
    counted: Counted<'a>,
    dims: &'a [Dimension],
) -> Known<'a> {
    Known {
        edition,
        facts,
        textures: None,
        counted,
        dims,
        card: "A card",
    }
}

const DRAWN_WITH: [&str; 7] = [
    "-",
    "Drawn with",
    "Textures",
    "Folder",
    "Graphics card",
    "Lumlith",
    "Copy",
];

fn with_drawn_with<'a>(world: &[&'a str]) -> Vec<&'a str> {
    world.iter().copied().chain(DRAWN_WITH).collect()
}

#[test]
fn sizes_and_folders_are_written_out() {
    assert_eq!(size(0), "0.0 MB");
    assert_eq!(size(247_252_000), "235.8 MB");
    assert_eq!(size(1023 << 20), "1,023.0 MB");
    assert_eq!(size(1024 << 20), "1.0 GB");
    assert_eq!(size(1_395_864_371), "1.3 GB");
    let folder: PathBuf = ["top", "saves", "A world"].iter().collect();
    let expected: PathBuf = ["saves", "A world"].iter().collect();
    assert_eq!(last_two(&folder), expected.to_string_lossy());
    assert_eq!(last_two(Path::new("alone")), "alone");
    let fits = |words: &str| words.chars().count() <= 6;
    assert_eq!(cut_in_front("abcdef", fits), "abcdef");
    assert_eq!(cut_in_front("abcdefgh", fits), "…defgh");
}

#[test]
fn a_java_world_has_all_its_rows() {
    let mut facts = Facts::default();
    facts.edition = Some(Edition::Java);
    facts.saved_by = Some("26.4.1".to_string());
    facts.size = Some(1 << 20);
    facts.folder = Some(["saves", "A world"].iter().collect());
    facts.mods = vec!["Fabric", "Quilt"];
    let counts = counts();
    let dims = [Dimension::Overworld, Dimension::Nether];
    let all = rows(&known(
        facts.edition,
        Some(&facts),
        Counted::Done(&counts),
        &dims,
    ));
    let world = [
        "World",
        "Saved by",
        "Folder",
        "Size",
        "Mods",
        "Overworld",
        "Nether",
        "Blocks",
        "Biomes",
    ];
    assert_eq!(labels(&all), with_drawn_with(&world));
    let said = |label| match value(&all, label) {
        Some(Value::Said(words)) => words.as_str(),
        other => panic!("{label}: {other:?}"),
    };
    assert_eq!(said("Saved by"), "Java 26.4.1");
    assert_eq!(said("Mods"), "Fabric, Quilt");
    assert_eq!(said("Overworld"), "3,698 chunks");
    assert_eq!(said("Nether"), "0 chunks");
    assert_eq!(said("Blocks"), "148,842,077 of 274 kinds");
    assert_eq!(said("Biomes"), "1 kind");
    assert_eq!(said("Graphics card"), "A card");

    // While counting, and after a count that failed.
    let running = rows(&known(
        facts.edition,
        Some(&facts),
        Counted::Running(43),
        &dims,
    ));
    let counting = Value::Quiet("Counting, 43 %".to_string());
    for label in ["Overworld", "Nether", "Blocks", "Biomes"] {
        assert_eq!(value(&running, label), Some(&counting), "{label}");
    }
    let failed = rows(&known(facts.edition, Some(&facts), Counted::Failed, &dims));
    let world = ["World", "Saved by", "Folder", "Size", "Mods"];
    assert_eq!(labels(&failed), with_drawn_with(&world));
}

#[test]
fn rows_every_world_has_keep_their_places_while_they_are_read() {
    let dims = [Dimension::Overworld];
    let waiting = rows(&known(
        Some(Edition::Bedrock),
        None,
        Counted::Running(0),
        &dims,
    ));
    let world = [
        "World",
        "Saved by",
        "Folder",
        "Size",
        "Overworld",
        "Blocks",
        "Biomes",
    ];
    assert_eq!(labels(&waiting), with_drawn_with(&world));
    // What turns out not to be known has no row.
    let mut facts = Facts::default();
    facts.edition = Some(Edition::Bedrock);
    facts.folder = Some(PathBuf::from("w"));
    facts.size = Some(1);
    let read = rows(&known(
        facts.edition,
        Some(&facts),
        Counted::Running(0),
        &dims,
    ));
    let world = ["World", "Folder", "Size", "Overworld", "Blocks", "Biomes"];
    assert_eq!(labels(&read), with_drawn_with(&world));
}

#[test]
fn the_synthetic_world_has_no_version_and_no_folder() {
    let facts = Facts::default();
    let dims = [Dimension::Overworld];
    let all = rows(&known(None, Some(&facts), Counted::Running(0), &dims));
    let world = ["World", "Overworld", "Blocks", "Biomes"];
    assert_eq!(labels(&all), with_drawn_with(&world));
}

#[test]
fn all_rows_fit_into_the_smallest_window() {
    let mut facts = Facts::default();
    facts.saved_by = Some("26.4.1".to_string());
    facts.size = Some(1);
    facts.folder = Some(PathBuf::from("w"));
    facts.mods = vec!["Fabric"];
    let dims = [Dimension::Overworld, Dimension::Nether, Dimension::End];
    let all = rows(&known(
        Some(Edition::Java),
        Some(&facts),
        Counted::Running(0),
        &dims,
    ));
    // Under a name button that ends 40 points down, in a window 500 high.
    let room = 500.0 - 8.0 - 44.0;
    let row = row_height(&all, room);
    assert!(height(&all, row) <= room + 0.01, "{row}");
    assert!((18.0..ROW).contains(&row), "{row}");
    assert_eq!(row_height(&all, 1000.0), ROW);
}

fn synthetic() -> Arc<OpenWorld> {
    let places = Places::default();
    Arc::new(places.open_world("synthetic:demo").unwrap())
}

fn wait<T: Send + Sync + 'static>(later: &Later<T>) -> Option<&T> {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(answer) = later.get() {
            return answer;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_count_starts_once_and_a_dropped_panel_stops_it() {
    let (ctx, world, packs) = (Context::default(), synthetic(), SharedPacks::default());
    let mut info = WorldInfo::new(&world, None);
    assert!(info.data.count.is_none(), "not before the panel is opened");
    info.start(&ctx, &world, &packs);
    let state = Arc::clone(&info.data.count.as_ref().unwrap().state);
    info.start(&ctx, &world, &packs);
    assert!(Arc::ptr_eq(
        &state,
        &info.data.count.as_ref().unwrap().state
    ));
    let count = info.data.count.as_ref().unwrap();
    assert!(wait(&count.counts).is_some_and(|c| c.blocks > 0));
    assert_eq!(count.percent(), 100);
    drop(info);
    // A cancelled state counts nothing.
    assert_eq!(world.count(1, &state).unwrap(), None);
}

#[test]
fn a_world_read_again_is_counted_anew() {
    let (ctx, world, packs) = (Context::default(), synthetic(), SharedPacks::default());
    let mut info = WorldInfo::new(&world, None);
    info.toggle();
    info.start(&ctx, &world, &packs);
    // The same world on a new screen keeps its count.
    let same = WorldInfo::new(&world, Some(info.keep()));
    assert!(same.data.count.is_some() && same.panel.is_open());
    let other = WorldInfo::new(&synthetic(), Some(same.keep()));
    assert!(other.data.count.is_none() && other.panel.is_open());
}
