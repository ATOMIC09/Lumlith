//! Draws block models with their names on one picture, in the plains' colours:
//! `cargo run --release -p java --example sheet -- <game folder> <out.png>
//! [--names a,b,c | --states <file of lines `name key=value ...`>] [--size <pixels>]`.
//! A line may end in ` data=<text of the block's data>`.

mod common;

use std::path::PathBuf;
use std::process::ExitCode;

use blocks::image::RgbaImage;
use blocks::sheet::{Texture, View, draw_model};
use java::things::DATA;
use java::{GameFiles, build};
use world::{BlockState, PropValue};

/// The side of one drawing when none is given.
const DRAWING: u32 = 128;
/// The widest sheet, in pixels.
const WIDEST: u32 = 1848;
const BACKGROUND: [u8; 4] = [120, 124, 128, 255];
/// The most states of one named block that are drawn.
const MOST: usize = 200;

/// The states drawn when no names are given: `name` or `name key=value ...`.
const DEFAULT: &str = include_str!("sheet_states.txt");

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let mut drawing = DRAWING;
    if let Some(at) = args.iter().position(|a| a == "--size")
        && let Some(size) = args.get(at + 1).and_then(|v| v.parse().ok())
    {
        drawing = size;
        args.drain(at..at + 2);
    }
    let (Some(game), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!(
            "usage: sheet <game folder> <out.png> [--names a,b,c | --states <file>] [--size n]"
        );
        return ExitCode::FAILURE;
    };
    let wanted = match (args.get(2).map(String::as_str), args.get(3)) {
        (Some("--names"), Some(names)) => Wanted::Names(names),
        (Some("--states"), Some(file)) => match std::fs::read_to_string(file) {
            Ok(lines) => Wanted::Lines(lines),
            Err(e) => {
                eprintln!("{file}: {e}");
                return ExitCode::FAILURE;
            }
        },
        (None, _) => Wanted::Lines(DEFAULT.to_string()),
        _ => {
            eprintln!(
                "usage: sheet <game folder> <out.png> [--names a,b,c | --states <file>] [--size n]"
            );
            return ExitCode::FAILURE;
        }
    };
    match run(PathBuf::from(game), PathBuf::from(out), wanted, drawing) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Which states to draw: blocks by name, or one state per line.
enum Wanted<'a> {
    Names(&'a str),
    Lines(String),
}

fn run(game: PathBuf, out: PathBuf, wanted: Wanted<'_>, drawing: u32) -> Result<(), String> {
    // A drawing's place has the name under it.
    let place = (drawing + 4, drawing + 32);
    let columns = (WIDEST / place.0).max(1);
    let files = common::open(&game)?;
    let states: Vec<BlockState> = match wanted {
        Wanted::Names(names) => names
            .split(',')
            .flat_map(|name| common::states(&files, name).into_iter().take(MOST))
            .collect(),
        Wanted::Lines(lines) => lines
            .lines()
            .filter_map(|line| line_state(&files, line))
            .collect(),
    };
    let font = files.image("font/ascii")?;
    let rows = (states.len() as u32).div_ceil(columns).max(1);
    let (width, height) = (columns * place.0, rows * place.1);
    let mut picture = RgbaImage {
        width,
        height,
        pixels: BACKGROUND.repeat((width * height) as usize),
    };
    let mut fallbacks = 0;
    for (i, state) in states.iter().enumerate() {
        let (_, model) = build::model(&files, state, 0);
        fallbacks += usize::from(model.fallback);
        let drawn = draw_model(&model, View::SouthEast, drawing, &|key| {
            texture(&files, key)
        });
        let left = i as u32 % columns * place.0;
        let top = i as u32 / columns * place.1;
        for (at, p) in drawn.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (at as u32 % drawing, at as u32 / drawing);
            blend(&mut picture, left + x + 2, top + y, *p);
        }
        for (line, text) in label(state).iter().enumerate() {
            write(
                &mut picture,
                &font,
                (left + 2, top + drawing + 2 + line as u32 * 9),
                text,
            );
        }
    }
    std::fs::write(&out, picture.encode_png()?).map_err(|e| format!("the picture: {e}"))?;
    println!(
        "version {}: {} states, {fallbacks} fallbacks, {width} x {height}",
        files.version().id,
        states.len()
    );
    Ok(())
}

/// The state of a line: of the block's states with the named values, the one with the most of
/// the other properties off.
fn line_state(files: &GameFiles, line: &str) -> Option<BlockState> {
    let (line, data) = match line.split_once(" data=") {
        Some((line, data)) => (line, Some(data)),
        None => (line, None),
    };
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let wanted: Vec<(String, PropValue)> = words
        .filter_map(|w| w.split_once('='))
        .map(|(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
        .collect();
    let off = |v: &PropValue| matches!(v, PropValue::Str(s) if s == "false" || s == "none");
    let found = common::states(files, name)
        .into_iter()
        .filter(|s| {
            // A named property the block's file does not mention puts no limit.
            wanted
                .iter()
                .all(|(k, v)| s.properties.iter().all(|p| p.0 != *k || p.1 == *v))
        })
        .rev()
        .max_by_key(|s| s.properties.iter().filter(|p| off(&p.1)).count());
    let mut state = found.unwrap_or_else(|| common::state(name, &[]));
    state
        .properties
        .retain(|p| wanted.iter().all(|w| w.0 != p.0));
    state.properties.extend(wanted);
    if let Some(data) = data {
        state
            .properties
            .push((DATA.to_string(), PropValue::Str(data.to_string())));
    }
    Some(BlockState::new(state.name, state.properties))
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

/// The name and the properties, cut into lines that fit under a drawing.
fn label(state: &BlockState) -> Vec<String> {
    let name = state.name.trim_start_matches("minecraft:");
    let properties: Vec<String> = state
        .properties
        .iter()
        .filter(|(k, _)| k != DATA)
        .filter_map(|(k, v)| match v {
            PropValue::Str(v) if v != "false" && v != "none" => Some(format!("{k}={v}")),
            _ => None,
        })
        .collect();
    let mut lines = Vec::new();
    for text in [name.to_string(), properties.join(" ")] {
        let letters: Vec<char> = text.chars().collect();
        lines.extend(letters.chunks(21).map(|c| c.iter().collect::<String>()));
    }
    lines.truncate(3);
    lines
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
