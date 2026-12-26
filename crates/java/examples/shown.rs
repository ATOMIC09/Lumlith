//! Draws the cells of a box of a world that show more than their block, each with its place:
//! `cargo run --release -p java --example shown -- <game folder> <world folder>
//! <x> <y> <z> <x> <y> <z> <out.png>`, both corners included, in the overworld.
//!
//! `... --example shown -- <game folder or jar> --held <out.png>` draws made-up armor stands,
//! item frames and shelves with shields and tridents instead.

#[allow(dead_code)] // Only opening the game is used.
mod common;
#[path = "common/held.rs"]
mod held;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

use blocks::image::RgbaImage;
use blocks::sheet::{Texture, View, draw_model};
use java::things::{DATA, SHOWS};
use java::{GameFiles, JavaWorld, build};
use world::{BlockState, ChunkPos, Dimension, PropValue, WorldSource};

/// The side of one drawing and of its place with the text under it.
const DRAWING: u32 = 192;
const PLACE: (u32, u32) = (196, 224);
const COLUMNS: u32 = 8;
const BACKGROUND: [u8; 4] = [120, 124, 128, 255];
const USAGE: &str = "usage: shown <game folder> <world folder> <x> <y> <z> <x> <y> <z> <out.png>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// True for a cell that shows more than the block itself.
fn shows(state: &BlockState) -> bool {
    let has = |key| state.properties.iter().any(|(k, _)| k == key);
    has(SHOWS) || (state.name.ends_with("_shelf") && has(DATA))
}

/// The view that sees the front: things that face north or west from the north-west.
fn view(state: &BlockState) -> View {
    let away = state.properties.iter().any(|(k, v)| {
        let PropValue::Str(v) = v else { return false };
        k == SHOWS && (v.contains("\"north\"") || v.contains("\"west\""))
    });
    if away {
        View::NorthWest
    } else {
        View::SouthEast
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if let [game, mode, out] = args
        && mode == "--held"
    {
        return held::draw(&common::open(&PathBuf::from(game))?, out);
    }
    let [game, world, corners @ .., out] = args else {
        return Err(USAGE.to_owned());
    };
    let corners: Vec<i32> = corners
        .iter()
        .map(|c| c.parse().map_err(|_| USAGE.to_owned()))
        .collect::<Result<_, _>>()?;
    let [x0, y0, z0, x1, y1, z1] = corners[..] else {
        return Err(USAGE.to_owned());
    };
    let world = JavaWorld::open(&PathBuf::from(world)).map_err(|e| e.to_string())?;
    let files = common::open(&PathBuf::from(game))?.with_maps(world.maps_folder());

    let mut chunks = HashMap::new();
    let mut cells = Vec::new();
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let pos = ChunkPos {
                    x: x.div_euclid(16),
                    z: z.div_euclid(16),
                };
                if let std::collections::hash_map::Entry::Vacant(slot) = chunks.entry(pos) {
                    let chunk = world.read_chunk(Dimension::Overworld, pos);
                    slot.insert(chunk.map_err(|e| e.to_string())?);
                }
                let Some(chunk) = &chunks[&pos] else {
                    continue;
                };
                let section = chunk
                    .sections
                    .iter()
                    .find(|s| i32::from(s.y) == y.div_euclid(16));
                let Some(layer) = section.and_then(|s| s.layers.first()) else {
                    continue;
                };
                let at =
                    (y.rem_euclid(16) * 256 + z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize;
                let index = usize::from(layer.indices.get(at).copied().unwrap_or(0));
                let state = &layer.palette[index];
                if shows(state) {
                    cells.push(([x, y, z], state.clone()));
                }
            }
        }
    }

    let font = files.image("font/ascii")?;
    let rows = (cells.len() as u32).div_ceil(COLUMNS).max(1);
    let (width, height) = (COLUMNS * PLACE.0, rows * PLACE.1);
    let mut picture = RgbaImage {
        width,
        height,
        pixels: BACKGROUND.repeat((width * height) as usize),
    };
    for (i, ([x, y, z], state)) in cells.iter().enumerate() {
        let (_, model) = build::model(&files, state, 0);
        let drawn = draw_model(&model, view(state), DRAWING, &|key| texture(&files, key));
        let left = i as u32 % COLUMNS * PLACE.0;
        let top = i as u32 / COLUMNS * PLACE.1;
        for (at, p) in drawn.as_chunks::<4>().0.iter().enumerate() {
            let (dx, dy) = (at as u32 % DRAWING, at as u32 / DRAWING);
            blend(&mut picture, left + dx + 2, top + dy, *p);
        }
        let name = state.name.trim_start_matches("minecraft:");
        let name = name.trim_start_matches("lumlith:");
        for (line, text) in [format!("{x} {y} {z}"), name.to_owned()].iter().enumerate() {
            let at = (left + 2, top + DRAWING + 2 + line as u32 * 9);
            write(&mut picture, &font, at, text);
        }
    }
    std::fs::write(out, picture.encode_png()?).map_err(|e| format!("the picture: {e}"))?;
    println!(
        "version {}: {} cells, {width} x {height}",
        files.version().id,
        cells.len()
    );
    Ok(())
}

fn texture(files: &GameFiles, key: &str) -> Option<Texture> {
    let image = files.texture(key).ok()?;
    Some(Texture {
        width: image.width,
        height: image.height,
        pixels: image.pixels,
    })
}

/// Lays a pixel with alpha over the picture.
fn blend(picture: &mut RgbaImage, x: u32, y: u32, p: [u8; 4]) {
    if x >= picture.width || y >= picture.height {
        return;
    }
    let at = (y * picture.width + x) as usize * 4;
    let a = u32::from(p[3]);
    for (k, &new) in p.iter().take(3).enumerate() {
        let old = u32::from(picture.pixels[at + k]);
        picture.pixels[at + k] = ((u32::from(new) * a + old * (255 - a)) / 255) as u8;
    }
}

/// Writes with the game's own letters: 16 by 16 of them in the font picture.
fn write(picture: &mut RgbaImage, font: &RgbaImage, (x, y): (u32, u32), text: &str) {
    let cell = font.width / 16;
    let mut pen = x;
    for c in text.chars().filter(char::is_ascii) {
        let code = u32::from(c);
        for dy in 0..cell {
            for dx in 0..cell {
                let from = ((code / 16 * cell + dy) * font.width + code % 16 * cell + dx) * 4;
                if font.pixels[from as usize + 3] > 0 {
                    blend(picture, pen + dx, y + dy, [255; 4]);
                }
            }
        }
        pen += 6;
    }
}
