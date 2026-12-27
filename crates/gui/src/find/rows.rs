//! What the list under the field "Find" holds: its groups and rows and their texts.

use project::{
    BiomeHeld, BlockHeld, Group, Holdings, SignHeld, TypedPlace, name_rank, parse_place,
};

use crate::pins::Pin;
use crate::world_info::commas;

/// The most places the list of an empty field has.
pub const MOST_PLACES: usize = 10;

/// The height of a row, of a group's heading and of the row that says how many more there are.
pub const ROW: f32 = 34.0;
pub const HEADING: f32 = 28.0;
pub const MORE: f32 = 24.0;
/// The room a line between two groups takes, and that above and below them all.
pub const BETWEEN: f32 = 9.0;
pub const EDGE: f32 = 6.0;

/// What a row stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Biome(BiomeHeld),
    Sign(SignHeld),
    Block(BlockHeld),
    Place(TypedPlace),
    Pin(Pin),
}

/// A row of the list.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub label: String,
    /// What stands at its right end, quietly.
    pub right: Option<String>,
    pub pick: Pick,
}

/// A group of rows; typed coordinates have no heading.
#[derive(Debug, PartialEq)]
pub struct Section {
    pub heading: &'static str,
    pub rows: Vec<Row>,
    pub more: usize,
}

/// The distance over the ground from `near` to the column of x and z, in whole blocks.
pub fn distance([x, z]: [i32; 2], near: [i32; 2]) -> u64 {
    let axis = |a: i32, b: i32| f64::from(a.abs_diff(b));
    axis(x, near[0]).hypot(axis(z, near[1])).round() as u64
}

/// A distance in words.
pub fn blocks_text(distance: u64) -> String {
    let unit = if distance == 1 { "block" } else { "blocks" };
    format!("{} {unit}", commas(distance))
}

/// The row's words for typed coordinates.
fn go_to(place: TypedPlace) -> String {
    let y = place.y.map_or(String::new(), |y| format!(", Y {y}"));
    format!("Go to X {}{y}, Z {}", place.x, place.z)
}

/// The one group of typed coordinates, if the text is some.
pub fn typed(text: &str) -> Option<Section> {
    let place = parse_place(text)?;
    Some(Section {
        heading: "",
        rows: vec![Row {
            label: go_to(place),
            right: None,
            pick: Pick::Place(place),
        }],
        more: 0,
    })
}

/// The group of the places, nearest first: all of them for a blank text, without a heading,
/// else those whose name fits, as blocks are found.
pub fn places(pins: &[Pin], text: &str, near: [i32; 2], most: usize) -> Option<Section> {
    let blank = text.trim().is_empty();
    let mut fit: Vec<(u64, &Pin)> = pins
        .iter()
        .filter(|p| blank || name_rank(&p.name, text.trim()).is_some())
        .map(|p| (distance([p.x, p.z], near), p))
        .collect();
    // Stable, so equals keep their order.
    fit.sort_by_key(|f| f.0);
    let rows: Vec<Row> = fit
        .iter()
        .take(most)
        .map(|&(far, pin)| Row {
            label: pin.name.clone(),
            right: Some(blocks_text(far)),
            pick: Pick::Pin(pin.clone()),
        })
        .collect();
    let more = fit.len() - rows.len();
    (!rows.is_empty()).then_some(Section {
        heading: if blank { "" } else { "Places" },
        rows,
        more,
    })
}

/// At most `most` rows of each group that has hits for `text`, biomes, signs and blocks;
/// `biome` tells how far the nearest column of a biome is, once that is known.
pub fn sections(
    holdings: &Holdings,
    text: &str,
    near: [i32; 2],
    biome: impl Fn(&str) -> Option<u64>,
    most: usize,
) -> Vec<Section> {
    let hits = holdings.search(text.trim(), near);
    let groups = [
        group("Biomes", hits.biomes, most, |b| Row {
            label: b.name.clone(),
            right: biome(&b.id).map(blocks_text),
            pick: Pick::Biome(b),
        }),
        group("Signs", hits.signs, most, |s| Row {
            label: s.text.clone(),
            right: Some(blocks_text(distance([s.pos[0], s.pos[2]], near))),
            pick: Pick::Sign(s),
        }),
        group("Blocks", hits.blocks, most, |b| Row {
            label: b.name.clone(),
            right: Some(commas(b.number)),
            pick: Pick::Block(b),
        }),
    ];
    groups.into_iter().flatten().collect()
}

fn group<T>(
    heading: &'static str,
    hits: Group<T>,
    most: usize,
    row: impl Fn(T) -> Row,
) -> Option<Section> {
    let all = hits.shown.len() + hits.more;
    let rows: Vec<Row> = hits.shown.into_iter().take(most).map(row).collect();
    let more = all - rows.len();
    (!rows.is_empty()).then_some(Section {
        heading,
        rows,
        more,
    })
}

/// The height of the list.
pub fn height(sections: &[Section]) -> f32 {
    let one = |s: &Section| {
        let heading = if s.heading.is_empty() { 0.0 } else { HEADING };
        let more = if s.more > 0 { MORE } else { 0.0 };
        heading + ROW * s.rows.len() as f32 + more
    };
    let lines = BETWEEN * sections.len().saturating_sub(1) as f32;
    2.0 * EDGE + lines + sections.iter().map(one).sum::<f32>()
}

/// The list with as many rows a group as `room` holds, at most `start` and at least one.
pub fn fitted(room: f32, start: usize, make: impl Fn(usize) -> Vec<Section>) -> Vec<Section> {
    let mut most = start;
    loop {
        let made = make(most);
        if most == 1 || height(&made) <= room {
            return made;
        }
        most -= 1;
    }
}

/// The row Up or Down goes to among `count`, around the ends.
pub fn step(row: usize, count: usize, down: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let by = if down { 1 } else { count - 1 };
    (row.min(count - 1) + by) % count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holdings() -> Holdings {
        let block = |name: &str, number| BlockHeld {
            name: name.to_string(),
            ids: vec![format!("minecraft:{name}")],
            number,
        };
        let mut blocks = vec![block("Cherry leaves", 215_299), block("Cherry log", 15_413)];
        blocks.extend((0..6).map(|i| block(&format!("Cherry thing {i}"), 6 - i)));
        Holdings {
            blocks,
            biomes: vec![BiomeHeld {
                name: "Cherry grove".to_string(),
                id: "cherry_grove".to_string(),
                chunks: 3,
            }],
            signs: vec![SignHeld {
                text: "Cherry Street 4".to_string(),
                pos: [96, 70, 0],
            }],
        }
    }

    #[test]
    fn biomes_signs_and_blocks_in_this_order() {
        let found = sections(&holdings(), "cherry ", [0, 0], |_| Some(1240), 5);
        let headings: Vec<_> = found.iter().map(|s| s.heading).collect();
        assert_eq!(headings, ["Biomes", "Signs", "Blocks"]);
        assert_eq!(found[0].rows[0].right.as_deref(), Some("1,240 blocks"));
        assert_eq!(found[1].rows[0].right.as_deref(), Some("96 blocks"));
        assert_eq!(found[2].rows[0].right.as_deref(), Some("215,299"));
        assert_eq!((found[2].rows.len(), found[2].more), (5, 3));
        // A group without hits has no heading.
        let found = sections(&holdings(), "log", [0, 0], |_| None, 5);
        assert_eq!(found.len(), 1);
        assert!(sections(&holdings(), "granite", [0, 0], |_| None, 5).is_empty());
        assert!(sections(&holdings(), "", [0, 0], |_| None, 5).is_empty());
    }

    #[test]
    fn a_low_window_has_fewer_rows_and_says_how_many_more() {
        let make = |most| sections(&holdings(), "cherry", [0, 0], |_| None, most);
        let all = height(&make(5));
        assert_eq!(fitted(all, 5, make)[2].rows.len(), 5);
        let less = fitted(all - 1.0, 5, make);
        assert_eq!((less[2].rows.len(), less[2].more), (4, 4));
        assert_eq!(fitted(0.0, 5, make)[2].rows.len(), 1);
    }

    #[test]
    fn places_are_the_nearest_first_and_ten_at_most() {
        let pin = |name: &str, x| Pin {
            kind: crate::pins::Kind::Saved(0),
            name: name.to_string(),
            x,
            y: None,
            z: 0,
        };
        let mut pins = vec![pin("Old house", 400), pin("Cherry hill", -10)];
        let all = places(&pins, "  ", [0, 0], MOST_PLACES).unwrap();
        let names: Vec<_> = all.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!((all.heading, names), ("", vec!["Cherry hill", "Old house"]));
        assert_eq!(all.rows[1].right.as_deref(), Some("400 blocks"));
        let fit = places(&pins, "hou", [0, 0], 5).unwrap();
        assert_eq!((fit.heading, fit.rows.len()), ("Places", 1));
        assert!(places(&pins, "ouse", [0, 0], 5).is_none());
        pins.extend((0..11).map(|i| pin("Camp", i)));
        let all = places(&pins, "", [0, 0], MOST_PLACES).unwrap();
        assert_eq!((all.rows.len(), all.more), (10, 3));
    }

    #[test]
    fn typed_coordinates_are_one_row() {
        let words = |text| typed(text).map(|s| s.rows[0].label.clone());
        assert_eq!(words("120 -340").as_deref(), Some("Go to X 120, Z -340"));
        assert_eq!(words("1, 2, 3").as_deref(), Some("Go to X 1, Y 2, Z 3"));
        assert_eq!(words("cherry"), None);
    }

    #[test]
    fn distances_and_keys() {
        assert_eq!(distance([3, 4], [0, 0]), 5);
        assert_eq!(blocks_text(1), "1 block");
        assert_eq!(blocks_text(0), "0 blocks");
        assert_eq!((step(0, 3, false), step(2, 3, true)), (2, 0));
        assert_eq!((step(1, 3, true), step(9, 3, true)), (2, 0));
        assert_eq!(step(0, 0, true), 0);
    }
}
