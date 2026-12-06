//! The `chunkray` command line.

use std::process::ExitCode;

use world::{Dimension, SyntheticWorld, WorldSource};

const USAGE: &str = "usage: chunkray info <world>\n  <world>  synthetic:demo\n";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["info", spec] => match info(spec) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("error: {message}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprint!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

/// Opens the world named by `spec`.
fn open_world(spec: &str) -> Result<Box<dyn WorldSource>, String> {
    match SyntheticWorld::from_spec(spec) {
        Some(world) => Ok(Box::new(world)),
        None => Err(format!("unknown world '{spec}'")),
    }
}

/// Lowercase name of a dimension.
fn dimension_name(dim: Dimension) -> &'static str {
    match dim {
        Dimension::Overworld => "overworld",
        Dimension::Nether => "nether",
        Dimension::End => "end",
    }
}

/// "1 chunk" or "N chunks".
fn count_text(n: usize) -> String {
    if n == 1 {
        "1 chunk".to_string()
    } else {
        format!("{n} chunks")
    }
}

/// Builds the text printed by `chunkray info`.
fn info(spec: &str) -> Result<String, String> {
    let world = open_world(spec)?;
    let mut out = format!("world  {spec}\n");
    let mut total = 0;
    for dim in world.dimensions() {
        let name = dimension_name(dim);
        let count = world.chunks(dim).map_err(|e| e.to_string())?.len();
        total += count;
        match world.bounds(dim).map_err(|e| e.to_string())? {
            Some(b) => out.push_str(&format!(
                "{name}  {}  x {}..={}  z {}..={}  y {}..{}\n",
                count_text(count),
                b.min.x,
                b.max.x,
                b.min.z,
                b.max.z,
                b.min_y,
                b.max_y
            )),
            None => out.push_str(&format!("{name}  {}\n", count_text(count))),
        }
    }
    out.push_str(&format!("total  {}\n", count_text(total)));
    Ok(out)
}
