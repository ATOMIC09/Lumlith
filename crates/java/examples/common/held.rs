//! Made-up armor stands, item frames and shelves with shields and tridents, drawn for a look.

use blocks::image::RgbaImage;
use blocks::sheet::{View, draw_model};
use blocks::{Model, Shape};
use java::things::{ARMOR_STAND, DATA, Data, ITEM_FRAME, Item, SHOWS, Shown, shown_to_text};
use java::{GameFiles, build};
use world::{BlockState, PropValue};

use super::{BACKGROUND, blend, texture, write};

const DRAWING: u32 = 384;

/// The viewer of [`View::SouthEast`] stands at this yaw.
const VIEWER: i32 = -25;

/// The cells a thing is gathered from, and how much it is made smaller to be drawn.
struct Room {
    low: [i32; 3],
    high: [i32; 3],
    size: f32,
}

const STAND: Room = Room {
    low: [-1, 0, -1],
    high: [1, 2, 1],
    size: 40.0,
};
const CELL: Room = Room {
    low: [0, 0, 0],
    high: [0, 0, 0],
    size: 16.0,
};

/// The parts of all cells of a room as one model that fits a cell.
fn gather(files: &GameFiles, room: &Room, state: impl Fn([i32; 3]) -> BlockState) -> Model {
    let mut all = Model::air();
    let middle: [f32; 3] =
        std::array::from_fn(|k| (room.low[k] + room.high[k] + 1) as f32 * 16.0 / 2.0);
    for x in room.low[0]..=room.high[0] {
        for y in room.low[1]..=room.high[1] {
            for z in room.low[2]..=room.high[2] {
                let cell = [x, y, z];
                let (_, model) = build::model(files, &state(cell), 0);
                let fit = |p: [f32; 3]| -> [f32; 3] {
                    std::array::from_fn(|k| {
                        (p[k] + cell[k] as f32 * 16.0 - middle[k]) * 16.0 / room.size + 8.0
                    })
                };
                for mut part in model.parts {
                    match &mut part.shape {
                        Shape::Box { min, max, .. } => (*min, *max) = (fit(*min), fit(*max)),
                        Shape::Quad { corners, .. } => *corners = corners.map(fit),
                        Shape::Liquid { .. } => {}
                    }
                    all.parts.push(part);
                }
            }
        }
    }
    all
}

fn state(name: &str, properties: Vec<(&str, String)>) -> BlockState {
    let properties = properties
        .into_iter()
        .map(|(k, v)| (k.to_owned(), PropValue::Str(v)))
        .collect();
    BlockState::new(name.to_owned(), properties)
}

/// A cell that shows a thing of the cell `at`.
fn shows(name: &str, at: [i32; 3], mut properties: Vec<(String, String)>) -> BlockState {
    properties.sort();
    let thing = Shown {
        at,
        name: name.to_owned(),
        properties,
    };
    state(world::AIR, vec![(SHOWS, shown_to_text(&[thing]))])
}

fn owned(list: &[(&str, String)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn item(id: &str) -> Item {
    Item {
        id: id.to_owned(),
        ..Item::default()
    }
}

fn patterned() -> Item {
    let pair = |p: &str, c: &str| (p.to_owned(), c.to_owned());
    Item {
        base: Some("blue".to_owned()),
        patterns: vec![pair("straight_cross", "white"), pair("border", "red")],
        ..item("shield")
    }
}

/// Draws the rows of things into one picture.
pub(crate) fn draw(files: &GameFiles, out: &str) -> Result<(), String> {
    let mut rows: Vec<(String, Vec<Model>)> = Vec::new();
    let shield = || item("shield").to_text();
    let trident = || item("trident").to_text();
    let posed = "[0,0,0,0,0,0,-60,20,-10,-100,-20,10,0,0,0,0,0,0]";
    let stands: [(&str, Vec<(&str, String)>); 4] = [
        (
            "plain shield left, trident right",
            vec![("off", shield()), ("main", trident())],
        ),
        (
            "patterned shield right, trident left",
            vec![("main", patterned().to_text()), ("off", trident())],
        ),
        (
            "posed",
            vec![
                ("main", trident()),
                ("off", patterned().to_text()),
                ("pose", posed.to_owned()),
            ],
        ),
        (
            "small",
            vec![
                ("off", shield()),
                ("main", trident()),
                ("small", "true".to_owned()),
            ],
        ),
    ];
    for (name, mut list) in stands {
        list.extend([("arms", "true".to_owned()), ("base", "true".to_owned())]);
        list.extend(["x", "z"].map(|k| (k, "8".to_owned())));
        // Front, the two sides and the back.
        let drawn = [0, -90, 90, 180].map(|turn| {
            let mut list = list.clone();
            list.push(("yaw", (VIEWER + turn).to_string()));
            gather(files, &STAND, |cell| {
                shows(ARMOR_STAND, cell.map(|v| -v), owned(&list))
            })
        });
        rows.push((format!("{name}: front, sides, back"), drawn.into()));
    }
    let framed = [
        (shield(), "0"),
        (patterned().to_text(), "1"),
        (trident(), "0"),
        (trident(), "2"),
    ]
    .map(|(item, rotation)| {
        let list = [
            ("facing", "south".to_owned()),
            ("item", item),
            ("rotation", rotation.to_owned()),
        ];
        gather(files, &CELL, |_| shows(ITEM_FRAME, [0; 3], owned(&list)))
    });
    rows.push(("frames, rotation 0, 1, 0, 2".to_owned(), framed.into()));
    let data = Data::Shelf {
        items: [
            Some(item("shield")),
            Some(item("trident")),
            Some(patterned()),
        ],
        bottom: false,
    };
    let shelf = |_| {
        let properties = vec![("facing", "south".to_owned()), (DATA, data.to_text())];
        state("minecraft:oak_shelf", properties)
    };
    // Older games have no shelves.
    if !build::model(files, &shelf([0; 3]), 0).1.fallback {
        rows.push(("shelf".to_owned(), vec![gather(files, &CELL, shelf)]));
    }

    let font = files.image("font/ascii")?;
    let (width, height) = (4 * DRAWING, rows.len() as u32 * (DRAWING + 12));
    let mut picture = RgbaImage {
        width,
        height,
        pixels: BACKGROUND.repeat((width * height) as usize),
    };
    for (row, (name, models)) in rows.iter().enumerate() {
        let top = row as u32 * (DRAWING + 12);
        write(&mut picture, &font, (4, top + 2), name);
        for (column, model) in models.iter().enumerate() {
            let drawn = draw_model(model, View::SouthEast, DRAWING, &|key| texture(files, key));
            let left = column as u32 * DRAWING;
            for (at, p) in drawn.as_chunks::<4>().0.iter().enumerate() {
                let (dx, dy) = (at as u32 % DRAWING, at as u32 / DRAWING);
                blend(&mut picture, left + dx, top + 12 + dy, *p);
            }
        }
    }
    std::fs::write(out, picture.encode_png()?).map_err(|e| format!("the picture: {e}"))?;
    println!("version {}: {width} x {height}", files.version().id);
    Ok(())
}
