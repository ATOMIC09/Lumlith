//! The `chunkray` command line.

use std::process::ExitCode;

use std::path::Path;

use bedrock::BedrockWorld;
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

/// A world opened by `open_world`.
enum OpenWorld {
    Synthetic(SyntheticWorld),
    Bedrock(Box<BedrockWorld>),
}

/// Opens the world named by `spec`: `synthetic:...` or a Bedrock world folder.
fn open_world(spec: &str) -> Result<OpenWorld, String> {
    if let Some(world) = SyntheticWorld::from_spec(spec) {
        return Ok(OpenWorld::Synthetic(world));
    }
    let dir = Path::new(spec);
    if dir.join("level.dat").is_file() && dir.join("db").is_dir() {
        return BedrockWorld::open(dir)
            .map(|w| OpenWorld::Bedrock(Box::new(w)))
            .map_err(|e| e.to_string());
    }
    Err(format!(
        "'{spec}' is not a world folder (no level.dat and db/)"
    ))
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
    let opened = open_world(spec)?;
    let (world, bedrock): (&dyn WorldSource, Option<&BedrockWorld>) = match &opened {
        OpenWorld::Synthetic(w) => (w, None),
        OpenWorld::Bedrock(w) => (w.as_ref(), Some(w.as_ref())),
    };
    let mut out = format!(
        "world  {spec}
"
    );
    if let Some(b) = bedrock {
        out.push_str(&format!(
            "name   {}
",
            b.level_name().unwrap_or("(none)")
        ));
    }
    let mut total = 0;
    for dim in world.dimensions() {
        let name = dimension_name(dim);
        let count = world.chunks(dim).map_err(|e| e.to_string())?.len();
        total += count;
        match world.bounds(dim).map_err(|e| e.to_string())? {
            Some(b) => out.push_str(&format!(
                "{name}  {}  x {}..={}  z {}..={}  y {}..{}
",
                count_text(count),
                b.min.x,
                b.max.x,
                b.min.z,
                b.max.z,
                b.min_y,
                b.max_y
            )),
            None => out.push_str(&format!(
                "{name}  {}
",
                count_text(count)
            )),
        }
        if let Some(b) = bedrock {
            let s = b.dim_stats(dim);
            out.push_str(&format!(
                "       {} with sub-chunks, {} sub-chunks
",
                s.with_subchunks, s.subchunk_records
            ));
        }
    }
    out.push_str(&format!(
        "total  {}
",
        count_text(total)
    ));
    Ok(out)
}
