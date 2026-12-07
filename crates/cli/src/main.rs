//! The `chunkray` command line.

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use bedrock::BedrockWorld;
use bedrock::atlas;
use bedrock::attach;
use bedrock::blockdata;
use bedrock::census;
use bedrock::discover::{default_worlds_dirs, is_inside, list_worlds};
use bedrock::models;
use bedrock::neighbours;
use bedrock::packs::{PackStack, default_packs_dir};
use bedrock::snapshot::{default_snapshot_dir, snapshot_world};
use world::{Dimension, SyntheticWorld, WorldSource};

const USAGE: &str = "\
usage: chunkray worlds [--worlds-dir <dir>]
       chunkray info <world> [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray census <world> [--dim overworld|nether|end|all] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray blocks <world> [--dim overworld|nether|end|all] [--packs-dir <dir>] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray models <world> [--family <f>] [--name <block name>] [--limit <n>] [--dim overworld|nether|end|all] [--packs-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray attach <world> --name <block name> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray neighbours <world> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray packs [--packs-dir <dir>] [--dump <texture>]
  <world>  synthetic:demo, a world folder, or the name of a folder in a worlds folder
  --worlds-dir <dir>    the worlds folder (default: the game's own folders)
  --snapshot-dir <dir>  where snapshot copies are made (default: a cache folder)
  --dim <dim>           census, blocks, models: the dimension to count (default: all)
  --out <file>          census: the state count table (default: out/census-<world>-<dim>.tsv)
                        blocks: the texture table (default: out/textures-<world>-<dim>.tsv);
                        blocks also writes the model table out/blocks-<world>-<dim>.tsv,
                        the cell pair table out/pairs-<world>-<dim>.tsv, the fallback table
                        out/fallback-<world>-<dim>.tsv and the atlas image out/atlas-<world>-<dim>.png
  --packs-dir <dir>     packs, blocks, models: the game's resource packs folder (default: the game's own folder)
  --family <f>          models: draw the states of this family (default: cube)
  --name <block name>   models: draw all states of this block name instead (with or without minecraft:)
                        attach: the block to check (with or without minecraft:); for each state, the share of its
                        cells that have a solid block on each side (default dimension: overworld)
                        neighbours: stairs (the stored corner against the corner computed from the neighbours),
                        the water and lava cells raised to full height, fences, panes and bars (stored against
                        computed connections) and fence gates (default dimension: overworld)
  --limit <n>           models: at most n tiles, most blocks first (default: 64)
                        models writes out/models-<family or name>.png and .tsv
  --dump <texture>      packs: write one block texture to out/texture-<name>.png (a key or a short name)
";

/// The command line after the command word.
#[derive(Default)]
struct Options {
    positional: Vec<String>,
    worlds_dir: Option<PathBuf>,
    snapshot_dir: Option<PathBuf>,
    /// `--dim` for `census`: `None` means all dimensions.
    dim: Option<Dimension>,
    /// The `--dim` text (`all` when not given), for file names.
    dim_name: &'static str,
    out: Option<PathBuf>,
    packs_dir: Option<PathBuf>,
    /// `--dump` for `packs`: the texture to write as PNG.
    dump: Option<String>,
    /// `--family` for `models`.
    family: Option<String>,
    /// `--name` for `models`.
    name: Option<String>,
    /// `--limit` for `models`.
    limit: Option<usize>,
}

/// The command a command line is parsed for; it decides which options are allowed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Worlds,
    Info,
    Census,
    Blocks,
    Models,
    Attach,
    Neighbours,
    Packs,
}

/// Parses options (in any order) and positional arguments; `None` on a bad option.
fn parse_options(args: &[&str], command: Command) -> Option<Options> {
    let mut opts = Options {
        dim_name: "all",
        ..Options::default()
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match *arg {
            "--worlds-dir" if command != Command::Packs => {
                opts.worlds_dir = Some(PathBuf::from(iter.next()?));
            }
            "--snapshot-dir" if !matches!(command, Command::Worlds | Command::Packs) => {
                opts.snapshot_dir = Some(PathBuf::from(iter.next()?));
            }
            "--dim"
                if matches!(
                    command,
                    Command::Census
                        | Command::Blocks
                        | Command::Models
                        | Command::Attach
                        | Command::Neighbours
                ) =>
            {
                (opts.dim, opts.dim_name) = match *iter.next()? {
                    // One dimension at a time for `attach` and `neighbours`.
                    "all" if !matches!(command, Command::Attach | Command::Neighbours) => {
                        (None, "all")
                    }
                    "overworld" => (Some(Dimension::Overworld), "overworld"),
                    "nether" => (Some(Dimension::Nether), "nether"),
                    "end" => (Some(Dimension::End), "end"),
                    _ => return None,
                };
            }
            "--out" if matches!(command, Command::Census | Command::Blocks) => {
                opts.out = Some(PathBuf::from(iter.next()?));
            }
            "--packs-dir"
                if matches!(command, Command::Packs | Command::Blocks | Command::Models) =>
            {
                opts.packs_dir = Some(PathBuf::from(iter.next()?));
            }
            "--family" if command == Command::Models => {
                opts.family = Some(iter.next()?.to_string());
            }
            "--name" if matches!(command, Command::Models | Command::Attach) => {
                opts.name = Some(iter.next()?.to_string());
            }
            "--limit" if command == Command::Models => {
                opts.limit = Some(iter.next()?.parse().ok()?);
            }
            "--dump" if command == Command::Packs => {
                opts.dump = Some(iter.next()?.to_string());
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
        ["worlds", rest @ ..] => match parse_options(rest, Command::Worlds) {
            Some(o) if o.positional.is_empty() => worlds(&o),
            _ => return usage_error(),
        },
        ["info", rest @ ..] => match parse_options(rest, Command::Info) {
            Some(o) if o.positional.len() == 1 => info(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["census", rest @ ..] => match parse_options(rest, Command::Census) {
            Some(o) if o.positional.len() == 1 => census_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["blocks", rest @ ..] => match parse_options(rest, Command::Blocks) {
            Some(o) if o.positional.len() == 1 => blocks_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["models", rest @ ..] => match parse_options(rest, Command::Models) {
            Some(o) if o.positional.len() == 1 => models_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["attach", rest @ ..] => match parse_options(rest, Command::Attach) {
            Some(o) if o.positional.len() == 1 && o.name.is_some() => {
                attach_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["neighbours", rest @ ..] => match parse_options(rest, Command::Neighbours) {
            Some(o) if o.positional.len() == 1 => neighbours_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["packs", rest @ ..] => match parse_options(rest, Command::Packs) {
            Some(o) if o.positional.is_empty() => packs_command(&o),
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

/// The name of the world folder, for file names.
fn folder_name(spec: &str) -> String {
    let path = Path::new(spec);
    let full = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    full.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("world")
        .to_string()
}

/// Builds the text printed by `chunkray census` and writes the state count table.
fn census_command(spec: &str, opts: &Options) -> Result<String, String> {
    let start = Instant::now();
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, copied) = &opened else {
        return Err("census needs a Bedrock world".to_string());
    };
    let open_time = start.elapsed().as_secs_f64();
    let dims = match opts.dim {
        Some(dim) => vec![dim],
        None => world.dimensions(),
    };

    let scan_start = Instant::now();
    let result = census::run(world, &dims).map_err(|e| e.to_string())?;
    let scan_time = scan_start.elapsed().as_secs_f64();
    let total_time = open_time + scan_time;

    let out_path = opts.out.clone().unwrap_or_else(|| {
        PathBuf::from("out").join(format!(
            "census-{}-{}.tsv",
            folder_name(spec),
            opts.dim_name
        ))
    });
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&out_path, census::table_text(&result))
        .map_err(|e| format!("{}: {e}", out_path.display()))?;

    let dim_names: Vec<&str> = dims.iter().map(|d| dimension_name(*d)).collect();
    let (n0, n1) = (result.non_air(0), result.non_air(1));
    let mut out = format!("world  {spec}\n");
    out.push_str(&format!(
        "source  {}\n",
        if *copied { "snapshot copy" } else { "in place" }
    ));
    out.push_str(&format!("dimensions  {}\n", dim_names.join(", ")));
    out.push_str(&format!(
        "chunks  {} listed, {} with sub-chunks\n",
        result.chunks, result.chunks_with_subchunks
    ));
    out.push_str(&format!(
        "sub-chunks  {} decoded, {} bad, {} bad table blocks\n",
        result.subchunks, result.bad_subchunks, result.bad_blocks
    ));
    out.push_str(&format!(
        "blocks  layer 0 {n0} non-air, layer 1 {n1} non-air, total {}\n",
        n0 + n1
    ));
    out.push_str(&format!(
        "states  {} distinct (layer 0 non-air {}, layer 1 non-air {})\n",
        result.distinct_states(),
        result.distinct_non_air(0),
        result.distinct_non_air(1)
    ));
    out.push_str(&format!(
        "time  open {open_time:.2} s, scan {scan_time:.2} s, total {total_time:.2} s, {:.0} chunks/s\n",
        result.chunks_with_subchunks as f64 / total_time.max(1e-9)
    ));
    out.push_str(&format!(
        "table  {} ({} rows)\n",
        out_path.display(),
        result.states.len()
    ));
    for message in result.errors.iter().take(10) {
        out.push_str(&format!("error  {message}\n"));
    }
    Ok(out)
}

/// Builds the text printed by `chunkray blocks` and writes the texture table.
fn blocks_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, copied) = &opened else {
        return Err("blocks needs a Bedrock world".to_string());
    };
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let dims = match opts.dim {
        Some(dim) => vec![dim],
        None => world.dimensions(),
    };
    let result = census::run(world, &dims).map_err(|e| e.to_string())?;
    let rows = blockdata::coverage(&stack, &result);
    let s = blockdata::summarize(&rows);
    let (model_rows, mut registry) =
        models::coverage_models(&|name| blockdata::block_entry(&stack, name), &result);
    let ms = models::summarize(&model_rows);

    let out_path = opts.out.clone().unwrap_or_else(|| {
        PathBuf::from("out").join(format!(
            "textures-{}-{}.tsv",
            folder_name(spec),
            opts.dim_name
        ))
    });
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&out_path, blockdata::table_text(&rows))
        .map_err(|e| format!("{}: {e}", out_path.display()))?;
    let blocks_path = PathBuf::from("out").join(format!(
        "blocks-{}-{}.tsv",
        folder_name(spec),
        opts.dim_name
    ));
    std::fs::create_dir_all("out").map_err(|e| format!("out: {e}"))?;
    std::fs::write(&blocks_path, models::table_text(&model_rows))
        .map_err(|e| format!("{}: {e}", blocks_path.display()))?;
    let pair_counts = census::pairs(world, &dims).map_err(|e| e.to_string())?;
    let pair_rows = models::pair_rows_in(
        &|name| blockdata::block_entry(&stack, name),
        &pair_counts,
        &mut registry,
    );
    let pairs_path =
        PathBuf::from("out").join(format!("pairs-{}-{}.tsv", folder_name(spec), opts.dim_name));
    std::fs::write(&pairs_path, models::pairs_table_text(&pair_rows))
        .map_err(|e| format!("{}: {e}", pairs_path.display()))?;
    let fallback_path = PathBuf::from("out").join(format!(
        "fallback-{}-{}.tsv",
        folder_name(spec),
        opts.dim_name
    ));
    std::fs::write(&fallback_path, models::fallback_table_text(&model_rows))
        .map_err(|e| format!("{}: {e}", fallback_path.display()))?;

    // The atlas of every texture the models of the world use.
    let atlas_start = Instant::now();
    let keys = atlas::model_image_keys(&registry);
    let packed = atlas::build_atlas(&stack, &keys);
    let atlas_time = atlas_start.elapsed();
    let atlas_path =
        PathBuf::from("out").join(format!("atlas-{}-{}.png", folder_name(spec), opts.dim_name));
    let png = atlas::level0_image(&packed.atlas).encode_png()?;
    std::fs::write(&atlas_path, png).map_err(|e| format!("{}: {e}", atlas_path.display()))?;

    let dim_names: Vec<&str> = dims.iter().map(|d| dimension_name(*d)).collect();
    let mut out = format!("world  {spec}\n");
    out.push_str(&format!(
        "source  {}\n",
        if *copied { "snapshot copy" } else { "in place" }
    ));
    out.push_str(&format!("dimensions  {}\n", dim_names.join(", ")));
    out.push_str(&format!("names  {} non-air\n", s.names));
    out.push_str(&format!(
        "resolved  exact {}, camelCase {}, alias {}, unknown {} ({} states, {} blocks)\n",
        s.exact, s.camel_case, s.alias, s.unknown, s.unknown_states, s.unknown_blocks
    ));
    out.push_str(&format!(
        "errors  missing terrain keys {}, missing images {}, other {}\n",
        s.missing_terrain, s.missing_images, s.other_errors
    ));
    out.push_str(&format!(
        "face forms  one key {}, up/down/side {}, six keys {}\n",
        s.one, s.three, s.six
    ));
    out.push_str(&format!("multi-variant names  {}\n", s.multi_variant));
    out.push_str(&format!(
        "table  {} ({} rows)\n",
        out_path.display(),
        rows.len()
    ));
    for row in &rows {
        if let Err(e) = &row.result {
            out.push_str(&format!(
                "failed  {}  {} blocks  {e}\n",
                row.name, row.blocks
            ));
        }
    }
    out.push_str(&models_text(&model_rows, &ms));
    out.push_str(&pairs_text(&pair_rows, &pairs_path));
    out.push_str(&format!(
        "fallback table  {} ({} states)
",
        fallback_path.display(),
        ms.fallback_states
    ));
    out.push_str(&format!(
        "atlas  {} x {}, {} textures packed, {} mip levels, {} missing textures, {} ms
",
        packed.atlas.width,
        packed.atlas.height,
        packed.atlas.places.len(),
        packed.atlas.level_count(),
        packed.missing.len(),
        atlas_time.as_millis()
    ));
    out.push_str(&format!(
        "atlas image  {}
",
        atlas_path.display()
    ));
    for key in &packed.missing {
        out.push_str(&format!(
            "missing texture  {key}
"
        ));
    }
    let share = if ms.non_air_blocks == 0 {
        0.0
    } else {
        ms.fallback_blocks as f64 * 100.0 / ms.non_air_blocks as f64
    };
    out.push_str(&format!(
        "M2 proof  missing textures {}, fallback states {} ({} blocks, {share:.2}% of non-air)
",
        packed.missing.len(),
        ms.fallback_states,
        ms.fallback_blocks
    ));
    Ok(out)
}

/// The cell pair part of the `blocks` output: totals and the 10 pairs with most cells.
fn pairs_text(rows: &[models::PairRow], path: &Path) -> String {
    let s = models::summarize_pairs(rows);
    let mut out = format!(
        "cell pairs  {} distinct, {} cells
",
        s.pairs, s.cells
    );
    out.push_str(&format!(
        "pairs with a real model  {} pairs, {} cells
",
        s.real_pairs, s.real_cells
    ));
    out.push_str(&format!(
        "pairs with a fallback  {} pairs, {} cells
",
        s.fallback_pairs, s.fallback_cells
    ));
    out.push_str(&format!(
        "pairs table  {}
",
        path.display()
    ));
    for r in rows.iter().take(10) {
        out.push_str(&format!(
            "pair  {}  {}  {} cells  {}
",
            r.layer0,
            r.layer1,
            r.cells,
            if r.fallback { "fallback" } else { "model" }
        ));
    }
    out
}

/// The model part of the `blocks` output: totals, one line per family, the biggest fallbacks.
fn models_text(rows: &[models::StateRow], s: &models::Summary) -> String {
    let share = if s.non_air_blocks == 0 {
        0.0
    } else {
        s.real_blocks as f64 * 100.0 / s.non_air_blocks as f64
    };
    let mut out = format!("distinct models  {}\n", models::distinct_models(rows));
    out.push_str(&format!(
        "real models  {} states, {} blocks, {share:.2}% of {} non-air blocks\n",
        s.real_states, s.real_blocks, s.non_air_blocks
    ));
    out.push_str(&format!(
        "fallback  {} states, {} blocks\n",
        s.fallback_states, s.fallback_blocks
    ));
    out.push_str(&format!(
        "build errors  {} states, {} blocks\n",
        s.error_states, s.error_blocks
    ));
    for f in &s.families {
        out.push_str(&format!(
            "family  {}  {} states  {} blocks  {}\n",
            f.family.name(),
            f.states,
            f.blocks,
            f.kind()
        ));
    }
    for row in models::sorted_rows(rows)
        .into_iter()
        .filter(|r| r.fallback)
        .take(20)
    {
        out.push_str(&format!(
            "fallback state  {}  {} blocks  {}\n",
            row.state,
            row.blocks,
            row.family.name()
        ));
    }
    out
}

/// Builds the text printed by `chunkray models` and writes the model sheet and its index table.
fn models_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, _) = &opened else {
        return Err("models needs a Bedrock world".to_string());
    };
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let dims = match opts.dim {
        Some(dim) => vec![dim],
        None => world.dimensions(),
    };
    let result = census::run(world, &dims).map_err(|e| e.to_string())?;
    let selection = match (&opts.name, &opts.family) {
        (Some(name), _) => models::SheetSelection::Name(name.clone()),
        (None, Some(family)) => models::SheetSelection::Family(family.clone()),
        (None, None) => models::SheetSelection::Family("cube".to_string()),
    };
    let sheet = models::model_sheet(&stack, &result, &selection, opts.limit.unwrap_or(64))?;

    let png_name = format!("out/models-{}.png", selection.label());
    let table_name = format!("out/models-{}.tsv", selection.label());
    std::fs::create_dir_all("out").map_err(|e| format!("out: {e}"))?;
    std::fs::write(&png_name, &sheet.png).map_err(|e| format!("{png_name}: {e}"))?;
    std::fs::write(&table_name, &sheet.table).map_err(|e| format!("{table_name}: {e}"))?;
    Ok(format!(
        "tiles  {}
image  {png_name}
table  {table_name}
",
        sheet.tiles
    ))
}

/// Builds the text printed by `chunkray attach`.
fn attach_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, _) = &opened else {
        return Err("attach needs a Bedrock world".to_string());
    };
    let name = opts.name.as_deref().unwrap_or_default();
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let result = attach::attach(world, dim, name).map_err(|e| e.to_string())?;
    let label = if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    };
    Ok(attach::table_text(&label, &result))
}

/// Builds the text printed by `chunkray neighbours`.
fn neighbours_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, _) = &opened else {
        return Err("neighbours needs a Bedrock world".to_string());
    };
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let result = neighbours::run(world, dim).map_err(|e| e.to_string())?;
    Ok(neighbours::table_text(&result))
}

/// Builds the text printed by `chunkray packs`.
fn packs_command(opts: &Options) -> Result<String, String> {
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;

    let prefix = "textures/blocks/";
    let (mut png, mut tga, mut nested, mut sets) = (0usize, 0usize, 0usize, 0usize);
    for (key, entry) in &stack.files {
        let Some(rest) = key.strip_prefix(prefix) else {
            continue;
        };
        match entry.ext.as_str() {
            "png" | "tga" => {
                if entry.ext == "png" {
                    png += 1;
                } else {
                    tga += 1;
                }
                if rest.contains('/') {
                    nested += 1;
                }
            }
            "json" if key.ends_with(".texture_set") => sets += 1,
            _ => {}
        }
    }

    let first = stack.packs.first().map_or("", |p| p.name.as_str());
    let last = stack.packs.last().map_or("", |p| p.name.as_str());
    let mut out = format!("packs  {} ({first} .. {last})\n", stack.packs.len());
    out.push_str(&format!(
        "archives  {} read, {} errors\n",
        stack.archives_read,
        stack.archive_errors.len()
    ));
    out.push_str(&format!("blocks.json  {} entries\n", stack.blocks.len()));
    out.push_str(&format!("terrain  {} keys\n", stack.terrain.len()));
    out.push_str(&format!("flipbooks  {}\n", stack.flipbooks.len()));
    out.push_str(&format!(
        "block images  {} (png {png}, tga {tga}, {nested} in subfolders)\n",
        png + tga
    ));
    out.push_str(&format!("texture sets  {sets}\n"));

    let report = stack.decode_block_images();
    out.push_str(&format!(
        "images decoded  {} ({} errors); 16 x 16 {}, larger squares {}, strips {}, other {}\n",
        report.decoded,
        report.errors.len(),
        report.small,
        report.larger_squares,
        report.strips,
        report.other
    ));
    for (key, message) in report.errors.iter().take(10) {
        out.push_str(&format!("error  {key}: {message}\n"));
    }
    if let Some(texture) = &opts.dump {
        out.push_str(&dump_texture(&stack, texture)?);
    }
    Ok(out)
}

/// Writes one block texture to `out/texture-<last key part>.png` and describes it.
fn dump_texture(stack: &PackStack, texture: &str) -> Result<String, String> {
    let key = if texture.contains('/') {
        texture.to_string()
    } else {
        format!("textures/blocks/{texture}")
    };
    if !stack.files.contains_key(&key) {
        return Err(format!("no texture with key {key}"));
    }
    let image = stack.image(&key).map_err(|e| e.to_string())?;
    let png = image.encode_png()?;
    let name = key.rsplit('/').next().unwrap_or("texture");
    let path = PathBuf::from("out").join(format!("texture-{name}.png"));
    std::fs::create_dir_all("out").map_err(|e| format!("out: {e}"))?;
    std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(format!(
        "dump  {key}  {} x {}  {}\n",
        image.width,
        image.height,
        path.display()
    ))
}
