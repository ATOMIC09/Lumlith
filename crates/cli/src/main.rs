//! The `chunkray` command line.

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use bedrock::BedrockWorld;
use bedrock::discover::{default_worlds_dirs, is_inside, list_worlds};
use bedrock::snapshot::{default_snapshot_dir, snapshot_world};
use world::{Dimension, SyntheticWorld, WorldSource};

const USAGE: &str = "\
usage: chunkray worlds [--worlds-dir <dir>]
       chunkray info <world> [--worlds-dir <dir>] [--snapshot-dir <dir>]
  <world>  synthetic:demo, a world folder, or the name of a folder in a worlds folder
  --worlds-dir <dir>    the worlds folder (default: the game's own folders)
  --snapshot-dir <dir>  where snapshot copies are made (default: a cache folder)
";

/// The command line after the command word.
#[derive(Default)]
struct Options {
    positional: Vec<String>,
    worlds_dir: Option<PathBuf>,
    snapshot_dir: Option<PathBuf>,
}

/// Parses options (in any order) and positional arguments; `None` on a bad option.
fn parse_options(args: &[&str], allow_snapshot_dir: bool) -> Option<Options> {
    let mut opts = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match *arg {
            "--worlds-dir" => opts.worlds_dir = Some(PathBuf::from(iter.next()?)),
            "--snapshot-dir" if allow_snapshot_dir => {
                opts.snapshot_dir = Some(PathBuf::from(iter.next()?));
            }
            a if a.starts_with("--") => return None,
            a => opts.positional.push(a.to_string()),
        }
    }
    Some(opts)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        ["worlds", rest @ ..] => match parse_options(rest, false) {
            Some(o) if o.positional.is_empty() => worlds(&o),
            _ => return usage_error(),
        },
        ["info", rest @ ..] => match parse_options(rest, true) {
            Some(o) if o.positional.len() == 1 => info(&o.positional[0], &o),
            _ => return usage_error(),
        },
        _ => return usage_error(),
    };
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Prints the usage text to stderr and fails.
fn usage_error() -> ExitCode {
    eprint!("{USAGE}");
    ExitCode::FAILURE
}

/// The worlds folders to use: the given one, else the game's own.
fn worlds_dirs(opts: &Options) -> Vec<PathBuf> {
    match &opts.worlds_dir {
        Some(dir) => vec![dir.clone()],
        None => default_worlds_dirs(),
    }
}

/// Builds the text printed by `chunkray worlds`.
fn worlds(opts: &Options) -> Result<String, String> {
    let dirs = worlds_dirs(opts);
    if dirs.is_empty() {
        return Err("no game worlds folder found; use --worlds-dir <dir>".to_string());
    }
    let mut out = String::new();
    let mut count = 0;
    for dir in &dirs {
        let found = list_worlds(dir).map_err(|e| e.to_string())?;
        count += found.len();
        for w in found {
            out.push_str(&format!(
                "{}  {}\n",
                w.folder,
                w.name.as_deref().unwrap_or("(no name)")
            ));
        }
    }
    out.push_str(&format!(
        "{count} {}\n",
        if count == 1 { "world" } else { "worlds" }
    ));
    Ok(out)
}

/// True when `dir` looks like a Bedrock world folder.
fn is_world_dir(dir: &Path) -> bool {
    dir.join("level.dat").is_file() && dir.join("db").is_dir()
}

/// A world opened by `open_world`.
enum OpenWorld {
    Synthetic(SyntheticWorld),
    /// A Bedrock world and whether it was read from a snapshot copy.
    Bedrock(Box<BedrockWorld>, bool),
}

/// Finds the world folder for `spec`: a path, or a folder name in a worlds folder.
fn find_world_dir(spec: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(spec);
    if is_world_dir(path) {
        return Some(path.to_path_buf());
    }
    // A bare folder name only; never a path that could leave the worlds folder.
    let mut parts = path.components();
    let bare = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
    if !bare {
        return None;
    }
    dirs.iter().map(|d| d.join(path)).find(|p| is_world_dir(p))
}

/// Opens the world named by `spec`: `synthetic:...` or a Bedrock world.
///
/// A world inside a worlds folder is copied to the snapshot folder first.
fn open_world(spec: &str, opts: &Options) -> Result<OpenWorld, String> {
    if let Some(world) = SyntheticWorld::from_spec(spec) {
        return Ok(OpenWorld::Synthetic(world));
    }
    let dirs = worlds_dirs(opts);
    let Some(dir) = find_world_dir(spec, &dirs) else {
        return Err(format!(
            "'{spec}' is not a world folder (no level.dat and db/)"
        ));
    };
    let (open_dir, copied) = if dirs.iter().any(|d| is_inside(&dir, d)) {
        let root = opts
            .snapshot_dir
            .clone()
            .or_else(default_snapshot_dir)
            .ok_or("no snapshot folder available; use --snapshot-dir <dir>")?;
        (
            snapshot_world(&dir, &root).map_err(|e| e.to_string())?,
            true,
        )
    } else {
        (dir, false)
    };
    let world = BedrockWorld::open(&open_dir).map_err(|e| e.to_string())?;
    Ok(OpenWorld::Bedrock(Box::new(world), copied))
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
fn info(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let (world, bedrock): (&dyn WorldSource, Option<&BedrockWorld>) = match &opened {
        OpenWorld::Synthetic(w) => (w, None),
        OpenWorld::Bedrock(w, _) => (w.as_ref(), Some(w.as_ref())),
    };
    let mut out = format!("world  {spec}\n");
    if let (Some(b), OpenWorld::Bedrock(_, copied)) = (bedrock, &opened) {
        out.push_str(&format!("name   {}\n", b.level_name().unwrap_or("(none)")));
        out.push_str(&format!(
            "source  {}\n",
            if *copied { "snapshot copy" } else { "in place" }
        ));
    }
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
        if let Some(b) = bedrock {
            let s = b.dim_stats(dim);
            out.push_str(&format!(
                "       {} with sub-chunks, {} sub-chunks\n",
                s.with_subchunks, s.subchunk_records
            ));
        }
    }
    out.push_str(&format!("total  {}\n", count_text(total)));
    Ok(out)
}
