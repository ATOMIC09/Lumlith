//! A sheet of made-up armor stands, item frames and a shelf with shields, tridents and maps, for
//! a look (ignored; needs `LUMLITH_PACKS` and writes to the file `LUMLITH_SHEET`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use bedrock::atlas::load_texture;
use bedrock::details::{self, Details, Sources, block_details};
use bedrock::entities::{ArmorStand, BannerPattern, BlockEntity, BlockEntityKind, Item};
use bedrock::font::Font;
use bedrock::models::build_model;
use bedrock::packs::{PackStack, RgbaImage, read_latest};
use blocks::sheet::{Texture, View, draw_model};
use blocks::{Model, Part, Shape};
use world::{BlockState, PropValue};

const DRAWING: u32 = 384;
/// The viewer of the drawings stands at this yaw.
const VIEWER: f32 = -25.0;
/// A picture of the game that stands for a map's own.
const MAP: &str = "textures/blocks/glazed_terracotta_blue";

fn item(name: &str) -> Item {
    Item {
        name: format!("minecraft:{name}"),
        damage: 0,
        count: 1,
        block: None,
        map_id: (name == "filled_map").then_some(1),
        custom_colour: None,
        trim: None,
        enchanted: false,
        cloth: None,
    }
}

fn patterned() -> Item {
    let pattern = |code: &str, colour| BannerPattern {
        code: code.to_string(),
        colour,
    };
    Item {
        cloth: Some((4, vec![pattern("sc", 15), pattern("bo", 1)])),
        ..item("shield")
    }
}

/// Parts in 1/16 block, `size` of them filling a cell, the point `middle` in its middle.
fn fitted(parts: Vec<Part>, middle: [f32; 3], size: f32) -> Model {
    let mut model = Model::air();
    for mut part in parts {
        let fit = |p: [f32; 3]| std::array::from_fn(|a| (p[a] - middle[a]) * 16.0 / size + 8.0);
        match &mut part.shape {
            Shape::Box { min, max, .. } => (*min, *max) = (fit(*min), fit(*max)),
            Shape::Quad { corners, .. } => *corners = corners.map(fit),
            Shape::Liquid { .. } => {}
        }
        model.parts.push(part);
    }
    model
}

#[test]
#[ignore = "writes a picture"]
fn draw_the_sheet() {
    let dir = PathBuf::from(std::env::var_os("LUMLITH_PACKS").expect("LUMLITH_PACKS"));
    let out = std::env::var_os("LUMLITH_SHEET").expect("LUMLITH_SHEET");
    let stack = PackStack::open(&dir).unwrap();
    let mut font = Font::from_packs(&dir, &stack);
    let read = |path: &str| read_latest(&dir, &stack, path);
    let mut sources = Sources {
        font: &mut font,
        has_image: &|key| stack.files.contains_key(key),
        read: &read,
        image: &|key| load_texture(&stack, key).ok(),
        map: &|_| Some(MAP.to_string()),
        block_model: &|state| build_model(&stack, state),
    };
    let mut images: BTreeMap<String, RgbaImage> = BTreeMap::new();
    let mut rows: Vec<Vec<Model>> = Vec::new();

    let posed = 8;
    let stands: [(Option<Item>, Option<Item>, i32); 5] = [
        (Some(item("trident")), Some(item("shield")), 0),
        (Some(patterned()), Some(item("trident")), 0),
        (Some(item("filled_map")), Some(item("filled_map")), 0),
        (Some(item("trident")), Some(patterned()), posed),
        (Some(patterned()), Some(item("trident")), 4),
    ];
    for (main_hand, off_hand, pose) in stands {
        // Front, the two sides and the back.
        let row = [0.0, -90.0, 90.0, 180.0].map(|turn| {
            let stand = ArmorStand {
                pos: [0.5, 0.0, 0.5],
                yaw: VIEWER + turn,
                armor: [None, None, None, None],
                main_hand: main_hand.clone(),
                off_hand: off_hand.clone(),
                pose,
            };
            let mut found = Details::default();
            details::armor_stands(&[stand], &read, &sources, &mut found, || false);
            assert!(found.missing.is_empty(), "{:?}", found.missing);
            images.append(&mut found.images);
            fitted(found.list.remove(0).parts, [8.0, 16.0, 8.0], 40.0)
        });
        rows.push(row.into());
    }

    let mut shown = |state: BlockState, kind: BlockEntityKind, images: &mut BTreeMap<_, _>| {
        let model = build_model(&stack, &state).1;
        let states = [state];
        let entity = BlockEntity { pos: [0; 3], kind };
        let mut found = block_details(
            std::slice::from_ref(&entity),
            |_| Some((&states[..], &model)),
            &mut sources,
            || false,
        );
        assert!(found.missing.is_empty(), "{:?}", found.missing);
        images.append(&mut found.images);
        let mut parts = model.parts.clone();
        parts.extend(found.list.remove(0).parts);
        fitted(parts, [8.0; 3], 16.0)
    };
    let framed = [
        (item("shield"), 0.0),
        (patterned(), 45.0),
        (item("trident"), 0.0),
        (item("filled_map"), 0.0),
    ];
    let row = framed.map(|(item, rotation)| {
        let state = BlockState::new(
            "minecraft:frame",
            vec![("facing_direction".to_string(), PropValue::Int(3))],
        );
        let kind = BlockEntityKind::Frame {
            glow: false,
            item: Some(item),
            rotation,
        };
        shown(state, kind, &mut images)
    });
    rows.push(row.into());
    let shelves = [
        [item("shield"), item("filled_map"), item("trident")],
        [patterned(), item("trident"), item("shield")],
    ];
    let row = shelves.map(|slots| {
        let state = BlockState::new(
            "minecraft:oak_shelf",
            vec![(
                "minecraft:cardinal_direction".to_string(),
                PropValue::Str("south".to_string()),
            )],
        );
        let items = Box::new(slots.map(Some));
        shown(state, BlockEntityKind::Shelf { items }, &mut images)
    });
    rows.push(row.into());

    let (width, height) = (4 * DRAWING, rows.len() as u32 * DRAWING);
    let mut picture = [120u8, 125, 130, 255].repeat((width * height) as usize);
    let texture = |key: &str| {
        let image = images.get(key).cloned();
        let image = image.or_else(|| load_texture(&stack, key).ok())?;
        Some(Texture {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        })
    };
    for (row, models) in rows.iter().enumerate() {
        for (column, model) in models.iter().enumerate() {
            let drawn = draw_model(model, View::SouthEast, DRAWING, &texture);
            for (at, p) in drawn.as_chunks::<4>().0.iter().enumerate() {
                let x = column as u32 * DRAWING + at as u32 % DRAWING;
                let y = row as u32 * DRAWING + at as u32 / DRAWING;
                let to = ((y * width + x) * 4) as usize;
                if p[3] > 127 {
                    picture[to..to + 3].copy_from_slice(&p[..3]);
                }
            }
        }
    }
    let picture = RgbaImage {
        width,
        height,
        pixels: picture,
    };
    std::fs::write(out, picture.encode_png().unwrap()).unwrap();
}
