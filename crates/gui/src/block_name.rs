//! What is under the pointer: the words for a column, and the asking for them.

use eframe::egui;
use map::PaletteEntry;
use project::{Column, Packs};
use world::{BlockState, PropValue};

use crate::map_worker::{MapWorker, NameAsk};

/// Seconds the name before stays while the new one has not come.
const STAYS: f64 = 0.1;
/// Seconds an unanswered question keeps a script waiting.
const GIVEN_UP: f64 = 5.0;

/// What kind of block an id is, where two ids count as one.
fn kind(id: &str) -> &str {
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    if name == "flowing_water" {
        "water"
    } else {
        name
    }
}

/// Whether what lies under a block of this id is seen through it.
fn see_through(id: &str) -> bool {
    let name = kind(id);
    matches!(name, "water" | "ice" | "frosted_ice") || name.contains("glass")
}

/// Whether the block reaches the top of its cell, so that water in the cell does not cover it.
fn above_water(state: &BlockState) -> bool {
    state
        .properties
        .iter()
        .any(|(name, value)| match (name.as_str(), value) {
            // Bedrock's slab, then Java's slab and Java's stairs or trapdoor.
            ("minecraft:vertical_half" | "type" | "half", PropValue::Str(half)) => half == "top",
            ("upside_down_bit", PropValue::Bool(on)) => *on,
            ("upside_down_bit", PropValue::Int(on)) => *on != 0,
            _ => false,
        })
}

/// The states of what the cells hold, in the order they are seen.
fn blocks<'a>(
    cells: impl IntoIterator<Item = (&'a BlockState, Option<&'a BlockState>)>,
) -> impl Iterator<Item = &'a BlockState> {
    cells.into_iter().flat_map(|(block, second)| {
        // A waterlogged block: the water lies over it.
        let water = second
            .filter(|s| kind(&s.name) == "water" && kind(&block.name) != "water")
            .filter(|_| !above_water(block));
        // An air cell that only shows parts of a block beside it has no name.
        let block = Some(block).filter(|b| !b.is_only_parts());
        water.into_iter().chain(block)
    })
}

/// The words for a column whose cells are given top first, each with its two layers: the top
/// block, and what is seen under it where it can be seen through. `None` for an empty column.
pub fn column_text<'a>(
    packs: &Packs,
    cells: impl IntoIterator<Item = (&'a BlockState, Option<&'a BlockState>)>,
) -> Option<String> {
    let mut blocks = blocks(cells);
    let top = blocks.next()?;
    let under = see_through(&top.name)
        .then(|| blocks.find(|b| kind(&b.name) != kind(&top.name)))
        .flatten();
    let top = packs.block_name(top);
    Some(match under {
        Some(under) => format!("{top} over {}", packs.block_name(under)),
        None => top,
    })
}

/// [`column_text`] of the cells of a map column.
pub fn of_cells(packs: &Packs, cells: &[PaletteEntry]) -> Option<String> {
    column_text(packs, cells.iter().map(|c| (&c.layer0, c.layer1.as_ref())))
}

/// What the status bar says of a column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The words for its blocks.
    pub block: String,
    /// The name of its biome, where known.
    pub biome: Option<String>,
}

impl Named {
    /// Block and biome of a map column; `None` for an empty one.
    pub fn of_column(packs: &Packs, column: &Column) -> Option<Named> {
        Some(Named {
            block: of_cells(packs, &column.cells)?,
            biome: column.biome.and_then(|id| packs.biome_name(id.into())),
        })
    }

    /// The texts the bar may show, the fullest first.
    pub fn texts(&self) -> impl Iterator<Item = String> {
        let both = self.biome.as_ref().map(|b| format!("{}, {b}", self.block));
        both.into_iter().chain([self.block.clone()])
    }
}

/// The cells a ray of the isometric view meets, the nearest first, as far as the name needs.
#[derive(Default)]
pub struct Ray(Vec<(BlockState, Option<BlockState>)>);

impl Ray {
    /// Takes the next cell of the ray; false once the name needs no more.
    pub fn take(&mut self, block: &BlockState, second: Option<&BlockState>) -> bool {
        // More of the same changes nothing, and deep water is many of them.
        let same = |(a, b): &(BlockState, Option<BlockState>)| a == block && b.as_ref() == second;
        if self.0.last().is_some_and(same) {
            return true;
        }
        self.0.push((block.clone(), second.cloned()));
        let mut blocks = blocks(self.cells());
        match blocks.next() {
            Some(top) => see_through(&top.name) && blocks.all(|b| kind(&b.name) == kind(&top.name)),
            // Nothing with a name yet.
            None => true,
        }
    }

    /// [`column_text`] of the cells taken.
    pub fn text(&self, packs: &Packs) -> Option<String> {
        column_text(packs, self.cells())
    }

    fn cells(&self) -> impl Iterator<Item = (&BlockState, Option<&BlockState>)> {
        self.0.iter().map(|(a, b)| (a, b.as_ref()))
    }
}

/// The asking for the name under the pointer, without waiting for it.
#[derive(Default)]
pub struct Names {
    /// The question for the column under the pointer and when it first was that column.
    asked: Option<(NameAsk, f64)>,
    /// The steps of the worker when it was last asked.
    steps: u64,
    /// The newest answer.
    answer: Option<(NameAsk, Option<Named>)>,
    /// What is on screen.
    shown: Option<Named>,
}

impl Names {
    /// Takes the worker's answer.
    pub fn answer(&mut self, ask: NameAsk, named: Option<Named>) {
        self.answer = Some((ask, named));
    }

    /// What to show for the column of `ask` under the pointer, `None` for no column.
    /// `steps` counts the worker's steps: after one, a column not at hand is asked again.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        worker: &MapWorker,
        ask: Option<NameAsk>,
        steps: u64,
    ) -> Option<Named> {
        let now = ctx.input(|i| i.time);
        let (send, shown) = self.next(ask, steps, now);
        if let Some(ask) = send {
            worker.ask_name(ask);
        }
        if ask.is_some() && self.found().is_none() && shown.is_some() {
            ctx.request_repaint_after_secs(STAYS as f32);
        }
        shown
    }

    /// The answer for the column asked about.
    fn found(&self) -> Option<&Named> {
        let (ask, _) = self.asked?;
        let (of, named) = self.answer.as_ref()?;
        (*of == ask).then_some(named.as_ref()).flatten()
    }

    /// What to ask now and what to show.
    fn next(
        &mut self,
        ask: Option<NameAsk>,
        steps: u64,
        now: f64,
    ) -> (Option<NameAsk>, Option<Named>) {
        let Some(ask) = ask else {
            (self.asked, self.shown) = (None, None);
            return (None, None);
        };
        let new = self.asked.is_none_or(|(had, _)| had != ask);
        if new {
            self.asked = Some((ask, now));
        }
        let again = !new && self.found().is_none() && steps != self.steps;
        let send = (new || again).then(|| {
            self.steps = steps;
            ask
        });
        let since = self.asked.map_or(0.0, |(_, at)| now - at);
        match self.found() {
            Some(named) => self.shown = Some(named.clone()),
            None if since >= STAYS => self.shown = None,
            None => {}
        }
        (send, self.shown.clone())
    }

    /// Whether an answer is still to come.
    pub fn waiting(&self, now: f64) -> bool {
        self.asked.is_some_and(|(ask, at)| {
            now - at < GIVEN_UP && self.answer.as_ref().is_none_or(|a| a.0 != ask)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use project::Folders;
    use world::Dimension;

    use super::*;

    /// Packs of a folder that holds no game file: names need none.
    fn packs() -> Packs {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "lumlith-names-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("vanilla")).unwrap();
        let folders = Folders {
            packs_dir: Some(dir.clone()),
            ..Folders::default()
        };
        let packs = folders.open_packs().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        packs
    }

    fn state(name: &str) -> BlockState {
        BlockState::new(format!("minecraft:{name}"), vec![])
    }

    fn text(cells: &[(&str, Option<&str>)]) -> Option<String> {
        let states: Vec<_> = cells
            .iter()
            .map(|&(a, b)| (state(a), b.map(state)))
            .collect();
        column_text(&packs(), states.iter().map(|(a, b)| (a, b.as_ref())))
    }

    fn said(cells: &[(&str, Option<&str>)]) -> String {
        text(cells).unwrap()
    }

    #[test]
    fn says_what_is_seen_under_water_and_glass() {
        assert_eq!(said(&[("water", None), ("sand", None)]), "Water over Sand");
        assert_eq!(said(&[("water", None)]), "Water");
        let stacked = [("glass", None), ("glass", None), ("stone", None)];
        assert_eq!(said(&stacked), "Glass over Stone");
        let pane = [("red_stained_glass_pane", None), ("water", None)];
        assert_eq!(said(&pane), "Red stained glass pane over Water");
        assert_eq!(said(&[("ice", None), ("water", None)]), "Ice over Water");
        // Not seen through.
        for top in ["oak_leaves", "packed_ice", "pink_petals", "stone"] {
            assert_eq!(said(&[(top, None), ("sand", None)]), said(&[(top, None)]));
        }
        assert_eq!(text(&[]), None);
    }

    #[test]
    fn water_lies_over_a_waterlogged_block() {
        let logged = [("seagrass", Some("water")), ("sand", None)];
        assert_eq!(said(&logged), "Water over Seagrass");
        let flowing = [("flowing_water", None), ("water", None), ("gravel", None)];
        assert_eq!(said(&flowing), "Water over Gravel");
        // Flowing water in water, and water in flowing water, are one water.
        let same = [
            ("flowing_water", Some("water")),
            ("water", Some("flowing_water")),
        ];
        assert_eq!(said(&same), "Water");
        let slab = BlockState::new(
            "minecraft:oak_slab",
            vec![(
                "minecraft:vertical_half".into(),
                PropValue::Str("top".into()),
            )],
        );
        let water = state("water");
        let text = column_text(&packs(), [(&slab, Some(&water))]);
        assert_eq!(text.as_deref(), Some("Oak slab"));
        // Java's names for the same.
        for (name, value) in [("type", "top"), ("half", "top")] {
            let at_top = BlockState::new(
                "minecraft:oak_slab",
                vec![(name.into(), PropValue::Str(value.into()))],
            );
            let text = column_text(&packs(), [(&at_top, Some(&water))]);
            assert_eq!(text.as_deref(), Some("Oak slab"), "{name}");
        }
    }

    #[test]
    fn blocks_are_said_under_the_names_players_know() {
        assert_eq!(said(&[("water", None), ("web", None)]), "Water over Cobweb");
        assert_eq!(said(&[("web", Some("water"))]), "Water over Cobweb");
        let grass = [("glass", None), ("grass", None)];
        assert_eq!(said(&grass), "Glass over Grass block");
    }

    #[test]
    fn says_the_biome_after_the_block() {
        let column = |cells: &[&str], biome| Column {
            cells: cells
                .iter()
                .map(|name| PaletteEntry {
                    layer0: state(name),
                    layer1: None,
                    ctx: Default::default(),
                    class: map::Class::Floor,
                })
                .collect(),
            biome,
        };
        let texts = |cells: &[&str], biome| {
            Named::of_column(&packs(), &column(cells, biome)).map(|n| n.texts().collect::<Vec<_>>())
        };
        let grass = ["grass"];
        let both = ["Grass block, Plains", "Grass block"].map(String::from);
        assert_eq!(texts(&grass, Some(1)), Some(both.to_vec()));
        let block = Some(vec!["Grass block".to_string()]);
        // No biome, and one the table of ids does not have.
        assert_eq!(texts(&grass, None), block);
        assert_eq!(texts(&grass, Some(60_000)), block);
        assert_eq!(texts(&[], Some(1)), None);
    }

    #[test]
    fn an_answer_for_another_column_does_not_show_its_biome() {
        let ask = |x| NameAsk {
            dim: Dimension::Overworld,
            cut: None,
            at: [x, 0],
        };
        let late = Named {
            block: "Sand".into(),
            biome: Some("Desert".into()),
        };
        let mut names = Names::default();
        names.next(Some(ask(1)), 0, 0.0);
        names.next(Some(ask(2)), 0, 1.0);
        names.answer(ask(1), Some(late));
        assert_eq!(names.next(Some(ask(2)), 0, 1.01), (None, None));
    }

    #[test]
    fn a_ray_is_followed_through_water_to_what_lies_under_it() {
        let mut ray = Ray::default();
        for _ in 0..3 {
            assert!(ray.take(&state("water"), None));
        }
        assert!(!ray.take(&state("sand"), None));
        assert_eq!(ray.text(&packs()).as_deref(), Some("Water over Sand"));
        let mut ray = Ray::default();
        assert!(!ray.take(&state("stone"), None));
        assert_eq!(ray.text(&packs()).as_deref(), Some("Stone"));
        let mut ray = Ray::default();
        assert!(!ray.take(&state("seagrass"), Some(&state("water"))));
        assert_eq!(ray.text(&packs()).as_deref(), Some("Water over Seagrass"));
        // Nothing under the water.
        let mut ray = Ray::default();
        assert!(ray.take(&state("water"), None));
        assert_eq!(ray.text(&packs()).as_deref(), Some("Water"));
        assert_eq!(Ray::default().text(&packs()), None);
        // An air cell with another block's parts is passed by.
        let mut ray = Ray::default();
        assert!(ray.take(&BlockState::new(world::AIR, vec![]), None));
        assert!(!ray.take(&state("stone"), None));
        assert_eq!(ray.text(&packs()).as_deref(), Some("Stone"));
    }

    #[test]
    fn the_old_name_stays_a_moment_and_an_unknown_column_is_asked_again() {
        let ask = |x| NameAsk {
            dim: Dimension::Overworld,
            cut: None,
            at: [x, 0],
        };
        let mut names = Names::default();
        assert_eq!(names.next(Some(ask(1)), 3, 0.0), (Some(ask(1)), None));
        assert!(names.waiting(0.0));
        let sand = Some(Named {
            block: "Sand".into(),
            biome: Some("Desert".into()),
        });
        names.answer(ask(1), sand.clone());
        assert_eq!(names.next(Some(ask(1)), 3, 0.01), (None, sand.clone()));
        assert!(!names.waiting(0.01));
        // Another column: the old name for 0.1 s.
        assert_eq!(
            names.next(Some(ask(2)), 3, 1.0),
            (Some(ask(2)), sand.clone())
        );
        assert_eq!(names.next(Some(ask(2)), 3, 1.05), (None, sand.clone()));
        assert_eq!(names.next(Some(ask(2)), 3, 1.2), (None, None));
        // Not at hand: asked again only after a step of the worker.
        names.answer(ask(2), None);
        assert_eq!(names.next(Some(ask(2)), 3, 1.3), (None, None));
        assert_eq!(names.next(Some(ask(2)), 4, 1.4), (Some(ask(2)), None));
        // A cut is another question, and leaving the map forgets the name.
        let cut = NameAsk {
            cut: Some(60),
            ..ask(2)
        };
        assert_eq!(names.next(Some(cut), 4, 1.5).0, Some(cut));
        assert_eq!(names.next(None, 4, 1.6), (None, None));
    }
}
