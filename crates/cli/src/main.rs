//! The `chunkray` command line.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use bedrock::BedrockWorld;
use bedrock::atlas;
use bedrock::attach;
use bedrock::biomes;
use bedrock::blockdata;
use bedrock::census;
use bedrock::discover::{default_worlds_dirs, is_inside, list_worlds};
use bedrock::models;
use bedrock::neighbours;
use bedrock::packs::{PackStack, default_packs_dir};
use bedrock::scene_cells::BedrockCells;
use bedrock::snapshot::{default_snapshot_dir, snapshot_world};
use bedrock::tints::{self, BiomeTints};
use blocks::{Context, Registry};
use map::BiomeSource;
use scene::{CellModels, RenderBox, Scene};
use trace::{Camera, PathSettings, Settings, Tracer};
use world::{BlockState, Chunk, ChunkPos, Dimension, SyntheticWorld, WorldSource};

mod bench;
mod column_tints;
mod columns;
mod flatmap;
mod map_models;
mod mapcheck;

const USAGE: &str = "\
usage: chunkray worlds [--worlds-dir <dir>]
       chunkray info <world> [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray census <world> [--dim overworld|nether|end|all] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray blocks <world> [--dim overworld|nether|end|all] [--packs-dir <dir>] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray models <world> [--family <f>] [--name <block name>] [--limit <n>] [--dim overworld|nether|end|all] [--packs-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray attach <world> --name <block name> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray neighbours <world> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray icons <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> [--biome <name>] [--packs-dir <dir>] [--verify] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray scene <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> [--probe <x>,<y>,<z>]... [--words] [--packs-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray render <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> --camera <x> <y> <z> --yaw <deg> --pitch <deg> --fov <deg> [--hfov] [--ortho <blocks>] --size <W>x<H> --mode albedo|path [--samples <n>] [--seed <n>] [--threads <n>] [--depth <n>] [--time <ticks>] [--sun-azimuth <deg> --sun-altitude <deg>] [--exposure <stops>] [--tone shoulder|none] [--bits 8|16] [--exr <file>] [--no-aim] [--reference <file.exr>] [--biome <name>] [--gpu [--adapter <text>] [--compare] [--bench counts|times|variants]] [--out <file>] [--packs-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray columns <world> [--dim overworld|nether|end] [--region <rx> <rz>] [--probe <x> <z>]... [--top <y>] [--packs-dir <dir>] [--threads <n>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray map <world> [--dim overworld|nether|end] [--area <x0> <z0> <x1> <z1>] [--blocks-per-pixel <n>] [--pixels-per-block <n>] [--top <y>] [--shade] [--biome-colours] [--empty black|transparent|grey] [--biome <name>] [--sun-azimuth <deg>] [--sun-altitude <deg>] [--no-water-depth] [--cache-dir <dir>] [--no-cache] [--threads <n>] [--gpu [--adapter <text>] [--compare]] [--packs-dir <dir>] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray map-check <world> [--dim overworld|nether|end] (--area <x0> <z0> <x1> <z1> | --all) [--top <y>] [--biome <name>] [--threads <n>] [--packs-dir <dir>] [--worst <n>] [--out-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray packs [--packs-dir <dir>] [--dump <texture>]
       chunkray biomes <world> [--dim overworld|nether|end|all] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       chunkray tints [--biome <name>] [--packs-dir <dir>] [--out <file>]
       chunkray gpu-info [--adapter <text>]
       chunkray gpu-test [--adapter <text>] [--size <W>x<H>] [--out <file>]
  <world>  synthetic:demo, a world folder, or the name of a folder in a worlds folder
  --worlds-dir <dir>    the worlds folder (default: the game's own folders)
  --snapshot-dir <dir>  where snapshot copies are made (default: a cache folder)
  --dim <dim>           census, blocks, models, biomes: the dimension to count (default: all)
  --out <file>          census: the state count table (default: out/census-<world>-<dim>.tsv)
                        blocks: the texture table (default: out/textures-<world>-<dim>.tsv);
                        blocks also writes the model table out/blocks-<world>-<dim>.tsv,
                        the cell pair table out/pairs-<world>-<dim>.tsv, the fallback table
                        out/fallback-<world>-<dim>.tsv and the atlas image out/atlas-<world>-<dim>.png
  --packs-dir <dir>     packs, blocks, models, tints: the game's resource packs folder (default: the game's own folder);
                        tints reads the behaviour packs from its sibling folder behavior_packs
  --family <f>          models: draw the states of this family (default: cube)
  --name <block name>   models: draw all states of this block name instead (with or without minecraft:)
                        attach: the block to check (with or without minecraft:); for each state, the share of its
                        cells that have a solid block on each side (default dimension: overworld)
                        neighbours: stairs (the stored corner against the corner computed from the neighbours),
                        the water and lava cells raised to full height, fences, panes and bars (stored against
                        computed connections), fence gates, and pistons (the side the arm of each base stands on, and the
                        base of each arm, per facing_direction value), and beds (the side of the other half,
                        per direction value) (default dimension: overworld)
  --limit <n>           models: at most n tiles, most blocks first (default: 64)
                        models writes out/models-<family or name>.png and .tsv
  --dump <texture>      packs: write one block texture to out/texture-<name>.png (a key or a short name)
  --box <dim> <x0> <y0> <z0> <x1> <y1> <z1>
                        scene: the render box, max coordinates exclusive; prints the brick counts, the bytes
                        per chunk read and a checksum
  --probe <x>,<y>,<z>   scene: also print the cell at this block (repeat for more)
  --words               scene: also pack the tracer's tables as words for the GPU, check that they unpack to the
                        tracer's own data and print their sizes and a checksum
                        render: the box is half-open as for scene; the render also takes
  --camera <x> <y> <z>  render: the eye position in block coordinates
  --yaw <deg>           render: 0 looks south (+z), 90 west (-x), 180 north (-z), 270 east (+x)
  --pitch <deg>         render: positive looks down
  --fov <deg>           render: the vertical field of view, or the horizontal one with --hfov
  --ortho <blocks>      render: parallel rays; the image height spans this many blocks (--fov is ignored)
  --size <W>x<H>        render: the image size in pixels
  --mode albedo|path    render: albedo is the texture colour of the first surface, no lighting; path is
                        sunlit diffuse surfaces with sky light, shadows and bounced light
  --depth <n>           render, path: bounces after the first hit (default 5)
  --time <ticks>        render, path: the sun's place, tick 0 rises in the east, 6000 overhead, 12000 sets
                        in the west (default 6000)
  --sun-azimuth <deg>   render, path: with --sun-altitude, sets the sun by compass degrees (0 north, 90 east)
                        and height above the horizon instead of --time
  --sun-altitude <deg>  render, path: see --sun-azimuth
  --exposure <stops>    render, path: the light is multiplied by 2^stops (default 0), then the tone curve
  --tone <curve>        render, path: shoulder (default; highlights above 0.8 roll off towards 1) or none (clamp)
  --bits <8|16>         render: PNG depth (default 8)
  --exr <file>          render: also write the linear light (before exposure and tone) as a 32-bit float EXR
  --samples <n>         render: samples per pixel (default 1, the pixel centre; more are jittered)
  --seed <n>            render: the seed of the jitter (default 0)
  --threads <n>         render, columns: the number of threads (default: all cores)
  --area <x0> <z0> <x1> <z1>
                        map: the block area, max exclusive (default: the whole dimension)
  --blocks-per-pixel <n>
                        map: 1, 2, 4, 8 or 16 (default 1)
  --pixels-per-block <n>
                        map: 1, 2, 4, 8 or 16 (default 1); draws the textures; not with --blocks-per-pixel above 1
  --shade               map: slope shading, sun shadows (up to 32 blocks) and water darkened by depth
  --biome-colours       map: one flat colour per numeric biome id, and a table of ids, names and columns
  --empty <mode>        map: colour of columns with no blocks and of missing chunks: black (default),
                        grey, or transparent (the PNG gets an alpha channel)
  --no-water-depth      map, with --shade: leave the water as it is
                        map, with --shade: --sun-azimuth (default 315) and --sun-altitude (default 55) set the sun
  --top <y>             columns, map, map-check: draw as if every block above y were air (the nether
                        is otherwise drawn from under its roof); map-check on the nether needs it
  --cache-dir <dir>     map: the region cache folder (default: out/mapcache/<world folder name>)
  --no-cache            map: neither read nor write the cache
                        map writes a PNG (default out/map-<world>-<dim>.png) and prints the cache and time counts
  --all                 map-check: check every region of the dimension in turn
  --worst <n>           map-check: list this many off columns (default 20)
  --out-dir <dir>       map-check: write a side by side PNG (map, render) of each of the 10 worst columns here
                        map-check renders the area from above (albedo, 16 pixels per block), draws the map
                        of it and prints, per block column, how far the two are apart
  --region <rx> <rz>    columns: scan this region only (default: every region of the dimension); prints the layer
                        counts of the map's columns and a checksum; --probe <x> <z> prints one column's layers
                        render writes a PNG (default out/render.png) and prints its checksum
                        biomes: the id table, one row per numeric biome id (default: out/biomes-<world>-<dim>.tsv);
                        tints: the table of all biomes (default: out/tints.tsv)
  --adapter <text>      gpu-info, gpu-test, render --gpu, map --gpu: the GPU whose name contains the text (default: the best real GPU)
                        gpu-test: runs a compute shader, compares its image with the CPU's, writes a PNG
                        (default size 512x256, default out/gpu-test.png) and prints both checksums
  --no-aim              render, --mode path: no aimed emitter rays (on the CPU and the GPU); a bounce ray that meets
                        an emitter receives its light with weight 1
  --reference <file>    render, --mode path: also print rms_vs_reference, the root mean square of the linear
                        difference (render minus reference) over all pixels and channels, against a linear EXR
                        written by --exr with the same view and size
  --gpu                 map: draw on the GPU (not with --biome-colours), prints
                        gpu_upload_ms, gpu_draw_ms and the image checksum
  --gpu                 render: draw on the GPU; --mode albedo with --samples 1 (column tints and see-through
                        surfaces as on the CPU), prints gpu_upload_ms, gpu_render_ms and the checksum;
                        --mode path with all its options (aimed emitter rays as on the CPU unless --no-aim), finished on the CPU, prints
                        also samples_per_second and batches
  --bench <what>        render, with --mode path --gpu: measure the view instead of writing an image; prints a
                        tab-separated table and writes it to --out (default: out/bench-<what>.tsv). counts: the
                        work of the ray walk per bounce and ray kind (--samples, default 2); times: milliseconds
                        per sample for several depths, with and without aimed and sun shadow rays; variants: times shader
                        variants that each test one cause, against the unchanged shader
  --compare             map, with --gpu: also draw on the CPU; prints compared, off (pixels with a byte
                        that differs), max_diff, off_over_1 (pixels off by more than 1) and writes <out stem>-diff.png when some differ
  --compare             render, with --gpu: also render on the CPU. Albedo: print how many pixels differ (a channel
                        off by more than 2) and write <out stem>-diff.png (the CPU image dimmed; red: differs where
                        the GPU found a see-through surface, yellow: differs elsewhere). Path: print mean_ratio (GPU
                        over CPU mean of linear light), the 8 x 8 blocks whose mean 8-bit value differs by more than
                        4, write <out stem>-diff.png (the GPU image dimmed, off blocks red) and <out stem>-cpu.png
  --biome <name>        tints: the biome whose line is printed; render: the biome whose grass, leaf and water
                        colours tint the render (default: plains for both). map, map-check and render: without it, each
                        block column is tinted by the world's own biomes; with it, one biome for all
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
    /// `--biome` for `tints` and `render`.
    biome: Option<String>,
    /// `--dump` for `packs`: the texture to write as PNG.
    dump: Option<String>,
    /// `--family` for `models`.
    family: Option<String>,
    /// `--name` for `models`.
    name: Option<String>,
    /// `--limit` for `models`.
    limit: Option<usize>,
    /// `--box` for `scene`.
    bbox: Option<(Dimension, [i32; 3], [i32; 3])>,
    /// `--probe` for `scene`, in the order given.
    probes: Vec<[i32; 3]>,
    /// `--camera` for `render`: the eye.
    camera: Option<[f64; 3]>,
    /// `--yaw`, `--pitch` and `--fov` for `render`.
    yaw: Option<f64>,
    pitch: Option<f64>,
    fov: Option<f64>,
    /// `--hfov` for `render`.
    hfov: bool,
    /// `--ortho` for `render`: blocks spanned by the image height.
    ortho: Option<f64>,
    /// `--size` for `render`: width and height.
    size: Option<(u32, u32)>,
    /// `--mode` for `render`.
    mode: Option<String>,
    /// `--samples`, `--seed` and `--threads` for `render`.
    samples: Option<u32>,
    seed: Option<u64>,
    threads: Option<usize>,
    /// `--depth`, `--time`, `--sun-azimuth`, `--sun-altitude` and `--exposure` for `render`.
    depth: Option<u32>,
    time: Option<f64>,
    sun_azimuth: Option<f64>,
    sun_altitude: Option<f64>,
    exposure: Option<f32>,
    /// `--tone`, `--bits` and `--exr` for `render`.
    tone: Option<String>,
    bits: Option<u32>,
    exr: Option<PathBuf>,
    /// `--no-aim` for `render`: no aimed emitter rays, on the CPU and the GPU.
    no_aim: bool,
    /// `--reference` for `render`: a linear EXR to compare the render with.
    reference: Option<PathBuf>,
    /// `--verify` for `icons`.
    verify: bool,
    /// `--words` for `scene`.
    words: bool,
    /// `--region` for `columns`.
    region: Option<[i32; 2]>,
    /// `--probe` for `columns`: block columns (x, z).
    column_probes: Vec<[i32; 2]>,
    /// `--top` for `columns`, `map` and `map-check`: the highest block y drawn.
    top: Option<i32>,
    /// `--area` for `map`.
    area: Option<[i32; 4]>,
    /// `--blocks-per-pixel` for `map`.
    blocks_per_pixel: Option<usize>,
    /// `--pixels-per-block` for `map`.
    pixels_per_block: Option<usize>,
    /// `--cache-dir` for `map`.
    cache_dir: Option<PathBuf>,
    /// `--no-cache` for `map`.
    no_cache: bool,
    /// `--shade` for `map`.
    shade: bool,
    /// `--no-water-depth` for `map`.
    no_water_depth: bool,
    /// `--biome-colours` for `map`.
    biome_colours: bool,
    /// `--empty` for `map`.
    empty: Option<map::Empty>,
    /// `--adapter` for `gpu-info`, `gpu-test` and `render --gpu`.
    adapter: Option<String>,
    /// `--gpu` for `render`.
    gpu: bool,
    /// `--compare` for `render --gpu`.
    compare: bool,
    /// `--bench` for `render --gpu`.
    bench: Option<String>,
    /// `--all` for `map-check`.
    all: bool,
    /// `--worst` for `map-check`.
    worst: Option<usize>,
    /// `--out-dir` for `map-check`.
    out_dir: Option<PathBuf>,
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
    Scene,
    Render,
    Icons,
    Columns,
    Map,
    MapCheck,
    Packs,
    Biomes,
    Tints,
    GpuInfo,
    GpuTest,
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
            "--worlds-dir" if !matches!(command, Command::Packs | Command::Tints) => {
                opts.worlds_dir = Some(PathBuf::from(iter.next()?));
            }
            "--snapshot-dir"
                if !matches!(command, Command::Worlds | Command::Packs | Command::Tints) =>
            {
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
                        | Command::Biomes
                        | Command::Columns
                        | Command::Map
                        | Command::MapCheck
                ) =>
            {
                (opts.dim, opts.dim_name) = match *iter.next()? {
                    // One dimension at a time for `attach` and `neighbours`.
                    "all"
                        if !matches!(
                            command,
                            Command::Attach
                                | Command::Neighbours
                                | Command::Columns
                                | Command::Map
                                | Command::MapCheck
                        ) =>
                    {
                        (None, "all")
                    }
                    "overworld" => (Some(Dimension::Overworld), "overworld"),
                    "nether" => (Some(Dimension::Nether), "nether"),
                    "end" => (Some(Dimension::End), "end"),
                    _ => return None,
                };
            }
            "--out"
                if matches!(
                    command,
                    Command::Census
                        | Command::Blocks
                        | Command::Render
                        | Command::Icons
                        | Command::Map
                        | Command::Biomes
                        | Command::Tints
                        | Command::GpuTest
                ) =>
            {
                opts.out = Some(PathBuf::from(iter.next()?));
            }
            "--packs-dir"
                if matches!(
                    command,
                    Command::Packs
                        | Command::Blocks
                        | Command::Models
                        | Command::Scene
                        | Command::Render
                        | Command::Icons
                        | Command::Columns
                        | Command::Map
                        | Command::MapCheck
                        | Command::Tints
                ) =>
            {
                opts.packs_dir = Some(PathBuf::from(iter.next()?));
            }
            "--biome"
                if matches!(
                    command,
                    Command::Tints
                        | Command::Render
                        | Command::Icons
                        | Command::Map
                        | Command::MapCheck
                ) =>
            {
                opts.biome = Some(iter.next()?.to_string());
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
            "--box" if matches!(command, Command::Scene | Command::Render | Command::Icons) => {
                let dim = match *iter.next()? {
                    "overworld" => Dimension::Overworld,
                    "nether" => Dimension::Nether,
                    "end" => Dimension::End,
                    _ => return None,
                };
                let mut n = [0i32; 6];
                for v in &mut n {
                    *v = iter.next()?.parse().ok()?;
                }
                opts.bbox = Some((dim, [n[0], n[1], n[2]], [n[3], n[4], n[5]]));
            }
            "--probe" if command == Command::Scene => {
                let mut parts = iter.next()?.split(',');
                let mut p = [0i32; 3];
                for v in &mut p {
                    *v = parts.next()?.parse().ok()?;
                }
                if parts.next().is_some() {
                    return None;
                }
                opts.probes.push(p);
            }
            "--camera" if command == Command::Render => {
                let mut p = [0f64; 3];
                for v in &mut p {
                    *v = iter.next()?.parse().ok()?;
                }
                opts.camera = Some(p);
            }
            "--yaw" if command == Command::Render => opts.yaw = Some(iter.next()?.parse().ok()?),
            "--pitch" if command == Command::Render => {
                opts.pitch = Some(iter.next()?.parse().ok()?);
            }
            "--fov" if command == Command::Render => opts.fov = Some(iter.next()?.parse().ok()?),
            "--hfov" if command == Command::Render => opts.hfov = true,
            "--ortho" if command == Command::Render => {
                opts.ortho = Some(iter.next()?.parse().ok()?)
            }
            "--adapter"
                if matches!(
                    command,
                    Command::GpuInfo | Command::GpuTest | Command::Render | Command::Map
                ) =>
            {
                opts.adapter = Some(iter.next()?.to_string());
            }
            "--size" if matches!(command, Command::Render | Command::GpuTest) => {
                let (w, h) = iter.next()?.split_once('x')?;
                opts.size = Some((w.parse().ok()?, h.parse().ok()?));
            }
            "--mode" if command == Command::Render => opts.mode = Some(iter.next()?.to_string()),
            "--samples" if command == Command::Render => {
                opts.samples = Some(iter.next()?.parse().ok()?);
            }
            "--seed" if command == Command::Render => opts.seed = Some(iter.next()?.parse().ok()?),
            "--threads"
                if matches!(
                    command,
                    Command::Render | Command::Columns | Command::Map | Command::MapCheck
                ) =>
            {
                opts.threads = Some(iter.next()?.parse().ok()?);
            }
            "--depth" if command == Command::Render => {
                opts.depth = Some(iter.next()?.parse().ok()?);
            }
            "--time" if command == Command::Render => opts.time = Some(iter.next()?.parse().ok()?),
            "--sun-azimuth" if matches!(command, Command::Render | Command::Map) => {
                opts.sun_azimuth = Some(iter.next()?.parse().ok()?);
            }
            "--sun-altitude" if matches!(command, Command::Render | Command::Map) => {
                opts.sun_altitude = Some(iter.next()?.parse().ok()?);
            }
            "--exposure" if command == Command::Render => {
                opts.exposure = Some(iter.next()?.parse().ok()?);
            }
            "--tone" if command == Command::Render => opts.tone = Some(iter.next()?.to_string()),
            "--bits" if command == Command::Render => opts.bits = Some(iter.next()?.parse().ok()?),
            "--exr" if command == Command::Render => {
                opts.exr = Some(PathBuf::from(iter.next()?));
            }
            "--no-aim" if command == Command::Render => opts.no_aim = true,
            "--reference" if command == Command::Render => {
                opts.reference = Some(PathBuf::from(iter.next()?));
            }
            "--gpu" if matches!(command, Command::Render | Command::Map) => opts.gpu = true,
            "--bench" if command == Command::Render => {
                opts.bench = Some(iter.next()?.to_string());
            }
            "--compare" if matches!(command, Command::Render | Command::Map) => {
                opts.compare = true;
            }
            "--verify" if command == Command::Icons => opts.verify = true,
            "--words" if command == Command::Scene => opts.words = true,
            "--region" if command == Command::Columns => {
                let rx = iter.next()?.parse().ok()?;
                let rz = iter.next()?.parse().ok()?;
                opts.region = Some([rx, rz]);
            }
            "--probe" if command == Command::Columns => {
                let x = iter.next()?.parse().ok()?;
                let z = iter.next()?.parse().ok()?;
                opts.column_probes.push([x, z]);
            }
            "--top" if matches!(command, Command::Columns | Command::Map | Command::MapCheck) => {
                opts.top = Some(iter.next()?.parse().ok()?);
            }
            "--area" if matches!(command, Command::Map | Command::MapCheck) => {
                let mut a = [0i32; 4];
                for v in &mut a {
                    *v = iter.next()?.parse().ok()?;
                }
                opts.area = Some(a);
            }
            "--blocks-per-pixel" if command == Command::Map => {
                opts.blocks_per_pixel = Some(iter.next()?.parse().ok()?);
            }
            "--pixels-per-block" if command == Command::Map => {
                opts.pixels_per_block = Some(iter.next()?.parse().ok()?);
            }
            "--cache-dir" if command == Command::Map => {
                opts.cache_dir = Some(PathBuf::from(iter.next()?));
            }
            "--no-cache" if command == Command::Map => opts.no_cache = true,
            "--shade" if command == Command::Map => opts.shade = true,
            "--no-water-depth" if command == Command::Map => opts.no_water_depth = true,
            "--biome-colours" if command == Command::Map => opts.biome_colours = true,
            "--empty" if command == Command::Map => {
                opts.empty = Some(match *iter.next()? {
                    "black" => map::Empty::Black,
                    "grey" => map::Empty::Grey,
                    "transparent" => map::Empty::Transparent,
                    _ => return None,
                });
            }
            "--all" if command == Command::MapCheck => opts.all = true,
            "--worst" if command == Command::MapCheck => {
                opts.worst = Some(iter.next()?.parse().ok()?);
            }
            "--out-dir" if command == Command::MapCheck => {
                opts.out_dir = Some(PathBuf::from(iter.next()?));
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
        ["scene", rest @ ..] => match parse_options(rest, Command::Scene) {
            Some(o) if o.positional.len() == 1 && o.bbox.is_some() => {
                scene_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["render", rest @ ..] => match parse_options(rest, Command::Render) {
            Some(o)
                if o.positional.len() == 1
                    && o.bbox.is_some()
                    && o.camera.is_some()
                    && o.yaw.is_some()
                    && o.pitch.is_some()
                    && (o.fov.is_some() || o.ortho.is_some())
                    && o.size.is_some()
                    && o.mode.is_some() =>
            {
                render_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["icons", rest @ ..] => match parse_options(rest, Command::Icons) {
            Some(o) if o.positional.len() == 1 && o.bbox.is_some() => {
                icons_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["columns", rest @ ..] => match parse_options(rest, Command::Columns) {
            Some(o) if o.positional.len() == 1 => columns_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["map", rest @ ..] => match parse_options(rest, Command::Map) {
            Some(o) if o.positional.len() == 1 => map_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["map-check", rest @ ..] => match parse_options(rest, Command::MapCheck) {
            Some(o) if o.positional.len() == 1 && o.all != o.area.is_some() => {
                map_check_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["packs", rest @ ..] => match parse_options(rest, Command::Packs) {
            Some(o) if o.positional.is_empty() => packs_command(&o),
            _ => return usage_error(),
        },
        ["biomes", rest @ ..] => match parse_options(rest, Command::Biomes) {
            Some(o) if o.positional.len() == 1 => biomes_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["tints", rest @ ..] => match parse_options(rest, Command::Tints) {
            Some(o) if o.positional.is_empty() => tints_command(&o),
            _ => return usage_error(),
        },
        ["gpu-info", rest @ ..] => match parse_options(rest, Command::GpuInfo) {
            Some(o) if o.positional.is_empty() => gpu::info_text(o.adapter.as_deref()),
            _ => return usage_error(),
        },
        ["gpu-test", rest @ ..] => match parse_options(rest, Command::GpuTest) {
            Some(o) if o.positional.is_empty() => gpu_test_command(&o),
            _ => return usage_error(),
        },
        _ => return usage_error(),
    };
    match result {
        Ok(text) if text.contains("\nequal false\n") => {
            print!("{text}");
            ExitCode::FAILURE
        }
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

/// Builds the text printed by `chunkray biomes` and writes the id table.
fn biomes_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = open_world(spec, opts)?;
    let OpenWorld::Bedrock(world, copied) = &opened else {
        return Err("biomes needs a Bedrock world".to_string());
    };
    let dims = match opts.dim {
        Some(dim) => vec![dim],
        None => world.dimensions(),
    };
    let start = Instant::now();
    let result = biomes::census(world, &dims).map_err(|e| e.to_string())?;
    let time = start.elapsed().as_secs_f64();

    let out_path = opts.out.clone().unwrap_or_else(|| {
        PathBuf::from("out").join(format!(
            "biomes-{}-{}.tsv",
            folder_name(spec),
            opts.dim_name
        ))
    });
    write_file(&out_path, &biomes::table_text(&result))?;

    let dim_names: Vec<&str> = dims.iter().map(|d| dimension_name(*d)).collect();
    let mut out = format!("world  {spec}\n");
    out.push_str(&format!(
        "source  {}\n",
        if *copied { "snapshot copy" } else { "in place" }
    ));
    out.push_str(&format!("dimensions  {}\n", dim_names.join(", ")));
    out.push_str(&format!(
        "chunks  {} listed, {} from 3D data, {} from 2D data, {} without biomes\n",
        result.chunks, result.chunks_3d, result.chunks_2d, result.chunks_without
    ));
    out.push_str(&format!(
        "sub-chunks  {} decoded, {} errors\n",
        result.subchunks, result.errors
    ));
    out.push_str(&format!("time  {time:.2} s\n"));
    out.push_str(&format!(
        "table  {} ({} ids)\n",
        out_path.display(),
        result.ids.len()
    ));
    for r in &result.ids {
        out.push_str(&format!(
            "id {}  {}  {} cells, {} chunks, {} sub-chunks\n",
            r.id,
            bedrock::biome_names::biome_name(r.id).unwrap_or("unknown"),
            r.cells,
            r.chunks,
            r.subchunks
        ));
    }
    for message in &result.error_messages {
        out.push_str(&format!("error  {message}\n"));
    }
    Ok(out)
}

/// Writes `text` to `path`, creating its folder.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Builds the text printed by `chunkray tints` and writes the table of all biomes.
fn tints_command(opts: &Options) -> Result<String, String> {
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let all = BiomeTints::load(&dir, &stack).map_err(|e| e.to_string())?;
    let out_path = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out").join("tints.tsv"));
    write_file(&out_path, &tints::table_text(&all))?;

    let mut out = format!(
        "biomes  {} loaded from {} behaviour packs\n",
        all.len(),
        all.biome_packs.len()
    );
    for (pack, count) in &all.biome_packs {
        out.push_str(&format!("pack  {pack}  {count} biome files\n"));
    }
    for (kind, count) in &all.map_tint_kinds {
        out.push_str(&format!("map tint  {kind}  {count}\n"));
    }
    out.push_str(&format!("table  {}\n", out_path.display()));
    out.push_str("columns  name, temperature, downfall, grass, foliage, dry foliage, water, transparency, notes\n");
    let name = opts.biome.as_deref().unwrap_or("plains");
    match all.get(name) {
        Some(b) => out.push_str(&format!("{}\n", tints::row_text(b))),
        None => return Err(format!("no biome named {name}")),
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

/// Builds the text printed by `chunkray render` and writes the image.
fn render_command(spec: &str, opts: &Options) -> Result<String, String> {
    let (dim, min, max) = opts.bbox.ok_or("render needs --box")?;
    let (width, height) = opts.size.ok_or("render needs --size")?;
    // With --ortho the field of view is ignored, so it may be left out.
    let fov = opts.fov.or(opts.ortho.map(|_| 60.0));
    let (eye, yaw, pitch, fov) = opts
        .camera
        .zip(opts.yaw)
        .zip(opts.pitch)
        .zip(fov)
        .map(|(((eye, yaw), pitch), fov)| (eye, yaw, pitch, fov))
        .ok_or("render needs --camera, --yaw, --pitch and --fov (or --ortho)")?;
    let path_mode = match opts.mode.as_deref() {
        Some("albedo") => false,
        Some("path") => true,
        _ => return Err("--mode must be albedo or path".to_string()),
    };
    let sun = match (opts.sun_azimuth, opts.sun_altitude) {
        (Some(az), Some(alt)) => trace::sun_at_angles(az, alt),
        (None, None) => trace::sun_at_time(opts.time.unwrap_or(6000.0)),
        _ => return Err("--sun-azimuth and --sun-altitude go together".to_string()),
    };
    let tone = match opts.tone.as_deref() {
        None | Some("shoulder") => trace::Tone::Shoulder,
        Some("none") => trace::Tone::None,
        _ => return Err("--tone must be shoulder or none".to_string()),
    };
    let bits = opts.bits.unwrap_or(8);
    if bits != 8 && bits != 16 {
        return Err("--bits must be 8 or 16".to_string());
    }
    let path = PathSettings {
        tone,
        depth: opts.depth.unwrap_or(5),
        sun,
        exposure: opts.exposure.unwrap_or(0.0),
    };
    let camera = Camera {
        eye,
        yaw,
        pitch,
        fov,
        horizontal_fov: opts.hfov,
        width,
        height,
        ortho: opts.ortho,
    };
    camera.validate()?;
    let settings = Settings {
        samples: opts.samples.unwrap_or(1),
        seed: opts.seed.unwrap_or(0),
        threads: opts.threads,
    };
    if settings.samples == 0 || settings.threads == Some(0) {
        return Err("--samples and --threads must be at least 1".to_string());
    }
    if opts.compare && !opts.gpu {
        return Err("--compare needs --gpu".to_string());
    }
    if opts.adapter.is_some() && !opts.gpu {
        return Err("--adapter needs --gpu for render".to_string());
    }
    if (opts.no_aim || opts.reference.is_some()) && !path_mode {
        return Err("--no-aim and --reference need --mode path".to_string());
    }
    if opts.gpu && !path_mode {
        if settings.samples != 1 {
            return Err("--gpu draws only --samples 1 in --mode albedo".to_string());
        }
        if bits != 8 || opts.exr.is_some() {
            return Err(
                "--gpu writes an 8-bit PNG only in --mode albedo (no --bits 16 or --exr)"
                    .to_string(),
            );
        }
    }
    if let Some(what) = opts.bench.as_deref() {
        if !["counts", "times", "variants"].contains(&what) {
            return Err("--bench must be counts, times or variants".to_string());
        }
        if !path_mode || !opts.gpu {
            return Err("--bench needs --mode path and --gpu".to_string());
        }
    }
    let bbox = RenderBox::new(dim, min, max).map_err(|e| e.to_string())?;
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let biome = opts.biome.as_deref().unwrap_or("plains");
    let biome_tints = BiomeTints::load(&dir, &stack).map_err(|e| e.to_string())?;
    let tint_colours = biome_tints.colours(biome)?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };

    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(&stack, &mut registry);
    let (scene, stats) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;
    let keys = atlas::model_image_keys(&registry);
    let packed = atlas::build_atlas(&stack, &keys);
    let mut tracer = Tracer::new(&scene, &registry, &packed.atlas, &tint_colours);
    // Without --biome each column takes its tint from the world's own biomes.
    let mut column_biomes = None;
    if opts.biome.is_none()
        && let OpenWorld::Bedrock(w, _) = &opened
    {
        let (grid, count) = column_tints::column_tints(
            w.as_ref(),
            scene.bbox(),
            &stack,
            &biome_tints,
            &tint_colours,
        )?;
        tracer = tracer.with_column_tints(grid);
        column_biomes = Some(count);
    }
    if opts.no_aim {
        tracer.set_aimed_rays(false);
    }
    let hex = |c: [u8; 3]| tints::hex(c);
    let head = format!(
        "biome  {biome}  grass {} foliage {} birch {} evergreen {} dry {} water {}{}
scene  non_air_cells {}  bricks_stored {}  fallback_cells {}  build_ms {:.1}
emitter_cells  {}
atlas  {} x {}  images {}  missing {}
",
        hex(tint_colours.grass),
        hex(tint_colours.foliage),
        hex(tint_colours.birch),
        hex(tint_colours.evergreen),
        hex(tint_colours.dry_foliage),
        hex(tint_colours.water),
        column_biomes.map_or(String::new(), |n| format!(
            "
column_biomes  {n}"
        )),
        stats.non_air_cells,
        stats.bricks_stored,
        stats.fallback_cells,
        stats.build_time.as_secs_f64() * 1000.0,
        tracer.emitter_cells(),
        packed.atlas.width,
        packed.atlas.height,
        packed.atlas.ids.len(),
        packed.missing.len(),
    );
    let out_path = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out/render.png"));
    if let Some(what) = opts.bench.as_deref() {
        return bench::bench_command(what, &tracer, &camera, &settings, &path, opts);
    }
    if opts.gpu {
        let body = if path_mode {
            gpu_render_path(&tracer, &camera, &settings, &path, opts, &out_path)?
        } else {
            gpu_render(&tracer, &camera, &settings, opts, &out_path)?
        };
        return Ok(format!("{head}{body}"));
    }
    let result = if path_mode {
        trace::render_path(&tracer, &camera, &settings, &path)?
    } else {
        trace::render(&tracer, &camera, &settings)?
    };

    let path = out_path;
    if bits == 16 {
        let im = &result.image;
        trace::write_png16(&path, im.width, im.height, &result.rgb16)?;
    } else {
        trace::write_png(&path, &result.image)?;
    }
    if let Some(exr) = &opts.exr {
        let im = &result.image;
        trace::write_exr(exr, im.width, im.height, &result.linear)?;
    }
    let r = &result.stats;
    let mut reference_line = String::new();
    if let Some(file) = &opts.reference {
        let rms = rms_vs_reference(file, camera.width, camera.height, &result.linear)?;
        reference_line = format!("rms_vs_reference {rms:.6}\n");
    }
    Ok(format!(
        "{head}size  {}x{}
samples  {}
render_ms  {:.1}
samples_per_second  {:.0}
magenta_pixels  {}
see_through_pixels {}
clipped_pixels  {}
checksum {:016x}
{reference_line}out  {}
",
        r.width,
        r.height,
        r.samples,
        r.render_time.as_secs_f64() * 1000.0,
        r.samples_per_second,
        r.magenta_pixels,
        r.see_through_pixels,
        r.clipped_pixels,
        r.checksum,
        path.display(),
    ))
}

/// Draws the albedo image on the GPU (and with `--compare` on the CPU too); returns the text
/// after the scene lines.
fn gpu_render(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    opts: &Options,
    path: &Path,
) -> Result<String, String> {
    let start = Instant::now();
    let words = tracer.pack()?;
    let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
    let device = gpu::Gpu::open(opts.adapter.as_deref())?;
    let adapter = device.adapter.get_info().name;
    let start = Instant::now();
    let on_gpu = gpu::GpuScene::new(&device, &words)?;
    let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
    let params = gpu::CameraParams::new(camera, on_gpu.box_min());
    let start = Instant::now();
    let drawn = gpu::render_albedo(&on_gpu, &params)?;
    let render_ms = start.elapsed().as_secs_f64() * 1000.0;
    let (width, height) = (drawn.width, drawn.height);
    let checksum = fnv(0xcbf2_9ce4_8422_2325, &drawn.rgb);
    let see_through = drawn.see_through.iter().filter(|s| **s).count();
    let image = trace::Image {
        width,
        height,
        rgb: drawn.rgb.clone(),
    };
    trace::write_png(path, &image)?;
    let mut text = format!(
        "gpu_adapter  {adapter}
size  {width}x{height}
pack_ms  {pack_ms:.1}
gpu_upload_ms  {upload_ms:.1}
gpu_pipeline_ms  {:.1}
gpu_render_ms  {render_ms:.1}
gpu_see_through_pixels  {see_through}
checksum {checksum:016x}
out  {}
",
        on_gpu.pipeline_ms,
        path.display()
    );
    if opts.compare {
        let cpu = trace::render(tracer, camera, settings)?;
        let pixels = width as usize * height as usize;
        let (mut off_see, mut off_other) = (0usize, 0usize);
        let mut diff = Vec::with_capacity(pixels * 3);
        for p in 0..pixels {
            let (a, b) = (
                &cpu.image.rgb[p * 3..p * 3 + 3],
                &drawn.rgb[p * 3..p * 3 + 3],
            );
            let off = a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
            if !off {
                diff.extend(a.iter().map(|c| (u16::from(*c) * 3 / 10) as u8));
            } else if drawn.see_through[p] {
                off_see += 1;
                diff.extend([255, 0, 0]);
            } else {
                off_other += 1;
                diff.extend([255, 255, 0]);
            }
        }
        let stem = path.file_stem().map_or_else(
            || "render".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let diff_path = path.with_file_name(format!("{stem}-diff.png"));
        trace::write_png(
            &diff_path,
            &trace::Image {
                width,
                height,
                rgb: diff,
            },
        )?;
        let off = off_see + off_other;
        text.push_str(&format!(
            "cpu_checksum {:016x}
cpu_render_ms  {:.1}
compared {pixels}
off {off}
off_see_through {off_see}
off_other {off_other}
off_other_percent {:.4}
diff  {}
",
            cpu.stats.checksum,
            cpu.stats.render_time.as_secs_f64() * 1000.0,
            off_other as f64 * 100.0 / pixels as f64,
            diff_path.display()
        ));
    }
    Ok(text)
}

/// Draws the path image on the GPU, finishes it on the CPU and writes it (with `--compare` it also
/// renders on the CPU and compares); returns the text after the scene lines.
fn gpu_render_path(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    path_settings: &PathSettings,
    opts: &Options,
    path: &Path,
) -> Result<String, String> {
    let start = Instant::now();
    let words = tracer.pack()?;
    let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
    let device = gpu::Gpu::open(opts.adapter.as_deref())?;
    let adapter = device.adapter.get_info().name;
    let start = Instant::now();
    let mut on_gpu = gpu::GpuScene::new(&device, &words)?;
    on_gpu.set_aimed_rays(!opts.no_aim);
    let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
    let pipeline_ms = on_gpu.prepare_path()?;
    let params = gpu::CameraParams::new(camera, on_gpu.box_min());
    let start = Instant::now();
    let drawn = gpu::render_path(&on_gpu, &params, settings, path_settings)?;
    let render_secs = start.elapsed().as_secs_f64();
    let (width, height) = (drawn.width, drawn.height);
    let finished = trace::finish_path(width, height, &drawn.sums, drawn.samples, path_settings)?;
    let checksum = fnv(0xcbf2_9ce4_8422_2325, &finished.image.rgb);
    let pixels = width as usize * height as usize;
    let magenta = drawn.fallback.iter().filter(|f| **f).count();
    let see_through = drawn.see_through.iter().filter(|s| **s).count();
    let write = |file: &Path, image: &trace::Image, rgb16: &[u16]| -> Result<(), String> {
        if opts.bits == Some(16) {
            trace::write_png16(file, width, height, rgb16)
        } else {
            trace::write_png(file, image)
        }
    };
    write(path, &finished.image, &finished.rgb16)?;
    if let Some(exr) = &opts.exr {
        trace::write_exr(exr, width, height, &finished.linear)?;
    }
    let samples_per_second = pixels as f64 * f64::from(drawn.samples) / render_secs.max(1e-9);
    let reference_line = match &opts.reference {
        Some(file) => format!(
            "rms_vs_reference {:.6}\n",
            rms_vs_reference(file, width, height, &finished.linear)?
        ),
        None => String::new(),
    };
    let mut text = format!(
        "gpu_adapter  {adapter}
size  {width}x{height}
samples  {}
pack_ms  {pack_ms:.1}
gpu_upload_ms  {upload_ms:.1}
gpu_pipeline_ms  {pipeline_ms:.1}
gpu_render_ms  {:.1}
samples_per_second  {samples_per_second:.0}
batches  {}
magenta_pixels  {magenta}
see_through_pixels  {see_through}
clipped_pixels  {}
checksum {checksum:016x}
{reference_line}out  {}
",
        drawn.samples,
        render_secs * 1000.0,
        drawn.batches,
        finished.clipped,
        path.display()
    );
    if opts.compare {
        // The CPU render uses the tracer as it is: aimed emitter rays on.
        let cpu = trace::render_path(tracer, camera, settings, path_settings)?;
        let mean = |linear: &[f32]| -> [f64; 3] {
            let mut m = [0f64; 3];
            for p in linear.as_chunks::<3>().0 {
                for (m, v) in m.iter_mut().zip(p) {
                    *m += f64::from(*v);
                }
            }
            m.map(|v| v / pixels as f64)
        };
        let (cm, gm) = (mean(&cpu.linear), mean(&finished.linear));
        let ratio = [0, 1, 2].map(|k| gm[k] / cm[k]);
        // Blocks of 8 x 8 pixels (the edge ones smaller): the mean of the final 8-bit values.
        let (w, h) = (width as usize, height as usize);
        let (bw, bh) = (w.div_ceil(8), h.div_ceil(8));
        let mut diff = Vec::with_capacity(pixels * 3);
        diff.extend(
            finished
                .image
                .rgb
                .iter()
                .map(|c| (u16::from(*c) * 3 / 10) as u8),
        );
        let mut off_blocks = 0usize;
        for by in 0..bh {
            for bx in 0..bw {
                let (x1, y1) = ((bx * 8 + 8).min(w), (by * 8 + 8).min(h));
                let mut sums = [[0u64; 3]; 2];
                for y in by * 8..y1 {
                    for x in bx * 8..x1 {
                        let at = (y * w + x) * 3;
                        for (acc, c) in sums[0].iter_mut().zip(&cpu.image.rgb[at..at + 3]) {
                            *acc += u64::from(*c);
                        }
                        for (acc, c) in sums[1].iter_mut().zip(&finished.image.rgb[at..at + 3]) {
                            *acc += u64::from(*c);
                        }
                    }
                }
                let n = ((x1 - bx * 8) * (y1 - by * 8)) as f64;
                let off = (0..3).any(|k| (sums[0][k] as f64 - sums[1][k] as f64).abs() / n > 4.0);
                if off {
                    off_blocks += 1;
                    for y in by * 8..y1 {
                        for x in bx * 8..x1 {
                            diff[(y * w + x) * 3] = 255;
                        }
                    }
                }
            }
        }
        let stem = path.file_stem().map_or_else(
            || "render".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let diff_path = path.with_file_name(format!("{stem}-diff.png"));
        let cpu_path = path.with_file_name(format!("{stem}-cpu.png"));
        trace::write_png(
            &diff_path,
            &trace::Image {
                width,
                height,
                rgb: diff,
            },
        )?;
        write(&cpu_path, &cpu.image, &cpu.rgb16)?;
        text.push_str(&format!(
            "cpu_checksum {:016x}
cpu_render_ms  {:.1}
cpu_samples_per_second  {:.0}
mean_ratio {:.5} {:.5} {:.5}
rms_vs_cpu {:.6}
blocks {}
blocks_off {off_blocks}
blocks_off_percent {:.4}
diff  {}
cpu_out  {}
",
            cpu.stats.checksum,
            cpu.stats.render_time.as_secs_f64() * 1000.0,
            cpu.stats.samples_per_second,
            ratio[0],
            ratio[1],
            ratio[2],
            rms_diff(&finished.linear, &cpu.linear),
            bw * bh,
            off_blocks as f64 * 100.0 / (bw * bh) as f64,
            diff_path.display(),
            cpu_path.display()
        ));
    }
    Ok(text)
}

/// The root mean square of `a - b` over all values; 0 for no values.
fn rms_diff(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum();
    (sum / n as f64).sqrt()
}

/// The RMS of `linear` (`width * height * 3` values) against the EXR `file` of the same size.
fn rms_vs_reference(file: &Path, width: u32, height: u32, linear: &[f32]) -> Result<f64, String> {
    let (w, h, reference) = read_exr(file)?;
    if (w, h) != (width, height) {
        return Err(format!(
            "{}: the reference is {w}x{h}, the render {width}x{height}",
            file.display()
        ));
    }
    Ok(rms_diff(linear, &reference))
}

/// Reads the red, green and blue channels (32-bit float) of an EXR written by `--exr`: width,
/// height and `width * height * 3` values, rows from the top. It reads scan line and tiled files
/// with no or run-length compression, one level, which is what `trace::write_exr` writes.
fn read_exr(file: &Path) -> Result<(u32, u32, Vec<f32>), String> {
    let bad = |what: &str| format!("{}: not a supported EXR ({what})", file.display());
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if bytes.len() < 8 || bytes[..4] != [0x76, 0x2f, 0x31, 0x01] {
        return Err(bad("no EXR magic"));
    }
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let i32_at = |at: usize| u32_at(at).map(|v| v as i32);
    let c_string = |at: usize| -> Option<(String, usize)> {
        let len = bytes.get(at..)?.iter().position(|b| *b == 0)?;
        Some((
            String::from_utf8_lossy(&bytes[at..at + len]).into_owned(),
            at + len + 1,
        ))
    };
    // The header: attributes up to an empty name.
    let mut at = 8;
    let (mut window, mut compression, mut tiles) = (None, None, None);
    let mut channels: Vec<(String, u32)> = Vec::new();
    loop {
        let (name, next) = c_string(at).ok_or_else(|| bad("header"))?;
        if name.is_empty() {
            at = next;
            break;
        }
        let (_kind, next) = c_string(next).ok_or_else(|| bad("header"))?;
        let size = u32_at(next).ok_or_else(|| bad("header"))? as usize;
        let data = next + 4;
        match name.as_str() {
            "dataWindow" => {
                window = Some([0, 1, 2, 3].map(|k| i32_at(data + 4 * k).unwrap_or(0)));
            }
            "compression" => compression = bytes.get(data).copied(),
            "tiles" => {
                tiles = Some((
                    u32_at(data).ok_or_else(|| bad("tiles"))? as usize,
                    u32_at(data + 4).ok_or_else(|| bad("tiles"))? as usize,
                    bytes.get(data + 8).copied().unwrap_or(0),
                ));
            }
            "channels" => {
                let mut p = data;
                while let Some((cname, n)) = c_string(p) {
                    if cname.is_empty() {
                        break;
                    }
                    channels.push((cname, u32_at(n).ok_or_else(|| bad("channels"))?));
                    p = n + 16;
                }
            }
            _ => {}
        }
        at = data + size;
    }
    let [x0, y0, x1, y1] = window.ok_or_else(|| bad("no data window"))?;
    let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let compression = compression.ok_or_else(|| bad("no compression"))?;
    if compression > 1 {
        return Err(bad("only no or RLE compression"));
    }
    // Pixel type 2 is 32-bit float; the channels are stored in name order.
    if channels.iter().any(|(_, t)| *t != 2) {
        return Err(bad("only 32-bit float channels"));
    }
    let slot = |name: &str| channels.iter().position(|(n, _)| n == name);
    let (Some(cr), Some(cg), Some(cb)) = (slot("R"), slot("G"), slot("B")) else {
        return Err(bad("no R, G, B channels"));
    };
    let nc = channels.len();
    // The blocks: tiles of the one level, or groups of scan lines.
    let (tw, th, lines) = match tiles {
        Some((tw, th, mode)) => {
            if mode & 15 != 0 {
                return Err(bad("only one level"));
            }
            (tw, th, th)
        }
        None => (w, 1, 1),
    };
    let blocks = if tiles.is_some() {
        w.div_ceil(tw) * h.div_ceil(th)
    } else {
        h
    };
    let mut out = vec![0f32; w * h * 3];
    for i in 0..blocks {
        let offset = bytes
            .get(at + 8 * i..at + 8 * i + 8)
            .ok_or_else(|| bad("offset table"))?;
        let mut p = u64::from_le_bytes(offset.try_into().map_err(|_| bad("offset"))?) as usize;
        let (bx, by, rows_from, cols_from);
        if tiles.is_some() {
            bx = i32_at(p).ok_or_else(|| bad("tile"))? as usize;
            by = i32_at(p + 4).ok_or_else(|| bad("tile"))? as usize;
            p += 16;
            (rows_from, cols_from) = (by * th, bx * tw);
        } else {
            rows_from = (i32_at(p).ok_or_else(|| bad("line"))? - y0) as usize;
            cols_from = 0;
            p += 4;
        }
        let size = u32_at(p).ok_or_else(|| bad("block"))? as usize;
        let data = bytes.get(p + 4..p + 4 + size).ok_or_else(|| bad("block"))?;
        let (cols, rows) = ((w - cols_from).min(tw), (h - rows_from).min(lines));
        let raw_len = cols * rows * nc * 4;
        let raw = if compression == 0 || size == raw_len {
            data.to_vec()
        } else {
            exr_rle(data, raw_len).ok_or_else(|| bad("run-length data"))?
        };
        for row in 0..rows {
            for (c, dest) in [(cr, 0), (cg, 1), (cb, 2)] {
                for col in 0..cols {
                    let at = ((row * nc + c) * cols + col) * 4;
                    let v =
                        f32::from_le_bytes(raw[at..at + 4].try_into().map_err(|_| bad("data"))?);
                    out[((rows_from + row) * w + cols_from + col) * 3 + dest] = v;
                }
            }
        }
    }
    Ok((w as u32, h as u32, out))
}

/// Undoes the run-length coding of an EXR block: the runs, then the byte differences, then the
/// interleaving of the two halves. `None` when the data does not give `len` bytes.
fn exr_rle(data: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(len);
    let mut i = 0;
    while i < data.len() {
        let count = data[i] as i8;
        i += 1;
        if count < 0 {
            let n = -i32::from(count) as usize;
            buf.extend_from_slice(data.get(i..i + n)?);
            i += n;
        } else {
            let value = *data.get(i)?;
            i += 1;
            buf.extend(std::iter::repeat_n(value, count as usize + 1));
        }
    }
    if buf.len() != len {
        return None;
    }
    for t in 1..len {
        buf[t] = buf[t - 1].wrapping_add(buf[t]).wrapping_sub(128);
    }
    let half = len.div_ceil(2);
    let mut out = vec![0u8; len];
    for t in 0..len {
        out[t] = if t % 2 == 0 {
            buf[t / 2]
        } else {
            buf[half + t / 2]
        };
    }
    Some(out)
}

/// Builds the text printed by `chunkray gpu-test`: the GPU smoke image against the CPU one.
fn gpu_test_command(opts: &Options) -> Result<String, String> {
    let (w, h) = opts.size.unwrap_or((512, 256));
    let start = Instant::now();
    let (name, gpu_rgb) = gpu::smoke_named(opts.adapter.as_deref(), w, h)?;
    let ms = start.elapsed().as_millis();
    let cpu_rgb = gpu::smoke_cpu(w, h);
    let gpu_sum = fnv(0xcbf2_9ce4_8422_2325, &gpu_rgb);
    let cpu_sum = fnv(0xcbf2_9ce4_8422_2325, &cpu_rgb);
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out/gpu-test.png"));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    trace::write_png(
        &out,
        &trace::Image {
            width: w,
            height: h,
            rgb: gpu_rgb.clone(),
        },
    )?;
    Ok(format!(
        "adapter {name}
size {w}x{h}
gpu_checksum {gpu_sum:016x}
cpu_checksum {cpu_sum:016x}
equal {}
ms {ms}
wrote {}
",
        gpu_rgb == cpu_rgb,
        out.display()
    ))
}

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Builds the text printed by `chunkray icons`: one top-down icon per model of the box.
fn icons_command(spec: &str, opts: &Options) -> Result<String, String> {
    let (dim, min, max) = opts.bbox.ok_or("icons needs --box")?;
    let bbox = RenderBox::new(dim, min, max).map_err(|e| e.to_string())?;
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let biome = opts.biome.as_deref().unwrap_or("plains");
    let tint_colours = BiomeTints::load(&dir, &stack)
        .map_err(|e| e.to_string())?
        .colours(biome)?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(&stack, &mut registry);
    let (scene, _) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;
    let keys = atlas::model_image_keys(&registry);
    let packed = atlas::build_atlas(&stack, &keys);

    let started = Instant::now();
    let icons: Vec<trace::Icon> = scene
        .models()
        .iter()
        .map(|&m| trace::make_icon(&registry, &packed.atlas, &tint_colours, m))
        .collect();
    let elapsed = started.elapsed();

    let mut checksum = 0xcbf2_9ce4_8422_2325u64;
    for icon in &icons {
        for level in &icon.levels {
            for a in &level.acc {
                for v in a {
                    checksum = fnv(checksum, &v.to_le_bytes());
                }
            }
            for v in &level.left {
                checksum = fnv(checksum, &v.to_le_bytes());
            }
        }
    }
    let count = |f: &dyn Fn(&trace::Icon) -> bool| icons.iter().filter(|i| f(i)).count();
    let empty = count(&|i| i.empty);
    let tilted = count(&|i| i.tilted);
    let floor = count(&|i| i.floor);
    let partial = count(&|i| !i.empty && !i.floor);
    let fallback = count(&|i| i.fallback);

    // The sheet: 32 icons per row, 16 pixels each with a 1-pixel gap, black between.
    let cols = icons.len().clamp(1, 32);
    let rows = icons.len().div_ceil(32).max(1);
    let (width, height) = (cols * 17 - 1, rows * 17 - 1);
    let mut rgb = vec![0u8; width * height * 3];
    for (n, icon) in icons.iter().enumerate() {
        let (x0, y0) = ((n % 32) * 17, (n / 32) * 17);
        for (t, c) in icon.levels[0].over_sky().iter().enumerate() {
            let at = ((y0 + t / 16) * width + x0 + t % 16) * 3;
            rgb[at..at + 3].copy_from_slice(c);
        }
    }
    let path = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("out/icons-{}.png", folder_name(spec))));
    let image = trace::Image {
        width: width as u32,
        height: height as u32,
        rgb,
    };
    trace::write_png(&path, &image)?;

    let mut text = format!(
        "models  {}
empty  {empty}
tilted  {tilted}
floor  {floor}
partial  {partial}
fallback  {fallback}
icons_ms  {:.1}
checksum  {checksum:016x}
",
        icons.len(),
        elapsed.as_secs_f64() * 1000.0,
    );
    if opts.verify {
        // The same one-cell scene seen by the orthographic camera, straight down, one block
        // wide: its 16 x 16 pixels must equal level 0 over the sky.
        let camera = Camera {
            eye: [0.5, 5.0, 0.5],
            yaw: 180.0,
            pitch: 90.0,
            fov: 60.0,
            horizontal_fov: false,
            width: 16,
            height: 16,
            ortho: Some(1.0),
        };
        let (mut compared, mut differ) = (0usize, 0usize);
        for (icon, &model) in icons.iter().zip(scene.models()) {
            if icon.tilted {
                continue;
            }
            let one = Scene::single(model);
            let tracer = Tracer::new(&one, &registry, &packed.atlas, &tint_colours);
            let shot = trace::render(&tracer, &camera, &Settings::default())?;
            let expected = icon.levels[0].over_sky();
            compared += 1;
            differ += shot
                .image
                .rgb
                .as_chunks::<3>()
                .0
                .iter()
                .zip(&expected)
                .filter(|(a, b)| a != b)
                .count();
        }
        text.push_str(&format!(
            "verify  models_compared {compared}  pixels_differ {differ}\n"
        ));
    }
    text.push_str(&format!("out  {}\n", path.display()));
    Ok(text)
}

/// The biomes of an opened world, if it has any.
fn biome_source(opened: &OpenWorld) -> Option<map_models::WorldBiomes<'_>> {
    match opened {
        OpenWorld::Synthetic(_) => None,
        OpenWorld::Bedrock(w, _) => Some(map_models::WorldBiomes(w.as_ref())),
    }
}

/// Where the column scan starts: at `top` when given, else under the roof in the nether and at
/// the top of the column elsewhere.
fn scan_start(dim: Dimension, top: Option<i32>) -> map::ScanStart {
    match (top, dim) {
        (Some(y), _) => map::ScanStart::Cut(y),
        (None, Dimension::Nether) => map::ScanStart::UnderRoof,
        (None, _) => map::ScanStart::Top,
    }
}

/// Builds the text printed by `chunkray columns`.
fn columns_command(spec: &str, opts: &Options) -> Result<String, String> {
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let tint_colours = BiomeTints::load(&dir, &stack)
        .map_err(|e| e.to_string())?
        .colours("plains")?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let request = columns::Request {
        dim,
        region: opts.region,
        probes: opts.column_probes.clone(),
        start: scan_start(dim, opts.top),
        threads: opts.threads,
    };
    let biomes = biome_source(&opened);
    columns::run(
        source,
        &stack,
        tint_colours,
        biomes.as_ref().map(|b| b as &dyn BiomeSource),
        &request,
    )
}

/// Builds the text printed by `chunkray map`.
fn map_command(spec: &str, opts: &Options) -> Result<String, String> {
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let biome_tints = BiomeTints::load(&dir, &stack).map_err(|e| e.to_string())?;
    // Without --biome each column takes its tint from the world's own biomes.
    let tint_colours = biome_tints.colours(opts.biome.as_deref().unwrap_or("plains"))?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let name = folder_name(spec);
    let cache_dir = if opts.no_cache {
        None
    } else {
        Some(
            opts.cache_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from("out/mapcache").join(&name)),
        )
    };
    let shade = if opts.shade {
        let (az, alt) = (
            opts.sun_azimuth.unwrap_or(315.0),
            opts.sun_altitude.unwrap_or(55.0),
        );
        if !(alt > 0.0 && alt <= 90.0) {
            return Err("--sun-altitude must be above 0 and at most 90".to_string());
        }
        Some(flatmap::Shade {
            azimuth: az,
            altitude: alt,
            water_depth: !opts.no_water_depth,
        })
    } else if opts.no_water_depth || opts.sun_azimuth.is_some() || opts.sun_altitude.is_some() {
        return Err("--sun-azimuth, --sun-altitude and --no-water-depth need --shade".to_string());
    } else {
        None
    };
    if opts.biome_colours && (opts.shade || opts.pixels_per_block.is_some_and(|p| p > 1)) {
        return Err("--biome-colours goes with neither --shade nor --pixels-per-block".to_string());
    }
    let gpu = if opts.gpu {
        if opts.biome_colours {
            return Err("map --gpu does not draw --biome-colours".to_string());
        }
        Some(flatmap::GpuOptions {
            adapter: opts.adapter.clone(),
            compare: opts.compare,
        })
    } else if opts.compare || opts.adapter.is_some() {
        return Err("--compare and --adapter need --gpu for map".to_string());
    } else {
        None
    };
    let request = flatmap::Request {
        dim,
        gpu,
        start: scan_start(dim, opts.top),
        area: opts.area,
        shade,
        biome_colours: opts.biome_colours,
        empty: opts.empty.unwrap_or_default(),
        blocks_per_pixel: opts.blocks_per_pixel.unwrap_or(1),
        pixels_per_block: opts.pixels_per_block.unwrap_or(1),
        cache_dir,
        threads: opts.threads,
        out: opts.out.clone().unwrap_or_else(|| {
            PathBuf::from(format!("out/map-{name}-{}.png", dimension_name(dim)))
        }),
    };
    let biomes = biome_source(&opened);
    let per_column = opts.biome.is_none().then_some(&biome_tints);
    flatmap::run(
        source,
        &stack,
        tint_colours,
        (biomes.as_ref().map(|b| b as &dyn BiomeSource), per_column),
        &request,
    )
}

/// Builds the text printed by `chunkray map-check`.
fn map_check_command(spec: &str, opts: &Options) -> Result<String, String> {
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let biome_tints = BiomeTints::load(&dir, &stack).map_err(|e| e.to_string())?;
    // Without --biome each column takes its tint from the world's own biomes.
    let tint_colours = biome_tints.colours(opts.biome.as_deref().unwrap_or("plains"))?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    // The reference looks straight down from the box top, so it cannot start under a roof.
    if dim == Dimension::Nether && opts.top.is_none() {
        return Err(
            "map-check on the nether needs --top <y>: the straight-down reference cannot start under the roof"
                .to_string(),
        );
    }
    let request = mapcheck::Request {
        dim,
        top: opts.top,
        area: opts.area,
        threads: opts.threads,
        worst: opts.worst.unwrap_or(20),
        out_dir: opts.out_dir.clone(),
        cache_dir: PathBuf::from("out/mapcache").join(folder_name(spec)),
    };
    let biomes = biome_source(&opened);
    let column = match &opened {
        OpenWorld::Bedrock(w, _) if opts.biome.is_none() => Some(mapcheck::ColumnTintSource {
            world: w.as_ref(),
            biome_tints: &biome_tints,
        }),
        _ => None,
    };
    mapcheck::run(
        source,
        &stack,
        tint_colours,
        (biomes.as_ref().map(|b| b as &dyn BiomeSource), column),
        &request,
    )
}

/// Builds the text printed by `chunkray scene`.
fn scene_command(spec: &str, opts: &Options) -> Result<String, String> {
    let (dim, min, max) = opts.bbox.ok_or("scene needs --box")?;
    let bbox = RenderBox::new(dim, min, max).map_err(|e| e.to_string())?;
    let dir = opts
        .packs_dir
        .clone()
        .or_else(default_packs_dir)
        .ok_or("no game resource packs folder found; use --packs-dir <dir>")?;
    let stack = PackStack::open(&dir).map_err(|e| e.to_string())?;
    let opened = open_world(spec, opts)?;
    let source: &dyn WorldSource = match &opened {
        OpenWorld::Synthetic(w) => w,
        OpenWorld::Bedrock(w, _) => w.as_ref(),
    };

    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(&stack, &mut registry);
    let (scene, stats) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;

    let ms = |d: std::time::Duration| format!("{:.1}", d.as_secs_f64() * 1000.0);
    let per_chunk = stats.bytes.checked_div(stats.chunks_read).unwrap_or(0);
    let size = scene.size();
    let grid = scene.grid();
    let mut out = format!(
        "world  {spec}
box  {} {} {} {} {} {} {}
size  {} {} {}
grid  {} {} {}
chunks_read  {}
chunks_missing  {}
non_air_cells  {}
bricks  {}
bricks_empty  {}
bricks_uniform  {}
bricks_stored  {}
distinct_keys  {}
scene_models  {}
fallback_cells  {}
bytes  {}
bytes_per_chunk  {per_chunk}
read_ms  {}
build_ms  {}
checksum {:016x}
",
        dimension_name(dim),
        min[0],
        min[1],
        min[2],
        max[0],
        max[1],
        max[2],
        size[0],
        size[1],
        size[2],
        grid[0],
        grid[1],
        grid[2],
        stats.chunks_read,
        stats.chunks_missing,
        stats.non_air_cells,
        stats.bricks,
        stats.bricks_empty,
        stats.bricks_uniform,
        stats.bricks_stored,
        stats.distinct_keys,
        stats.scene_models,
        stats.fallback_cells,
        stats.bytes,
        ms(stats.read_time),
        ms(stats.build_time),
        scene.checksum(),
    );
    out.push_str(&emitter_table(&scene, cells.registry()));
    for &p in &opts.probes {
        out.push_str(&probe_text(source, &scene, &mut cells, p)?);
    }
    if opts.words {
        out.push_str(&words_text(
            &scene,
            cells.registry(),
            &stack,
            &dir,
            &opened,
        )?);
    }
    Ok(out)
}

/// The `--words` lines of `chunkray scene`: the tracer's tables packed as words, checked against
/// the tracer's own data.
fn words_text(
    scene: &Scene,
    registry: &Registry,
    stack: &PackStack,
    dir: &Path,
    opened: &OpenWorld,
) -> Result<String, String> {
    let biome_tints = BiomeTints::load(dir, stack).map_err(|e| e.to_string())?;
    let tint_colours = biome_tints.colours("plains")?;
    let keys = atlas::model_image_keys(registry);
    let packed_atlas = atlas::build_atlas(stack, &keys);
    let mut tracer = Tracer::new(scene, registry, &packed_atlas.atlas, &tint_colours);
    // As in a render, each column takes its tint from the world's own biomes.
    if let OpenWorld::Bedrock(w, _) = opened {
        let (grid, _) = column_tints::column_tints(
            w.as_ref(),
            scene.bbox(),
            stack,
            &biome_tints,
            &tint_colours,
        )?;
        tracer = tracer.with_column_tints(grid);
    }
    let started = Instant::now();
    let packed = match tracer.pack() {
        Ok(p) => p,
        Err(e) => {
            return Ok(format!(
                "fits_default_limits false
pack_error  {e}
"
            ));
        }
    };
    let pack_ms = started.elapsed().as_secs_f64() * 1000.0;
    tracer.check_packed(&packed)?;
    let (w, h, _) = &packed.atlas;
    let pool_bytes: usize = packed.pool_pages.iter().map(|p| p.len() * 4).sum();
    Ok(format!(
        "words_bytes  {}
pool_pages  {}
pool_bytes  {pool_bytes}
atlas  {w}x{h}
models  {}
parts  {}
faces  {}
emitters  {}
fits_default_limits  {}
unpack_equal  true
pack_ms  {pack_ms:.1}
words_checksum  {:016x}
",
        packed.words.len() * 4,
        packed.pool_pages.len(),
        packed.models,
        packed.parts,
        packed.faces,
        packed.emitters,
        packed.fits_default_limits(),
        packed.checksum(),
    ))
}

/// The emitters of a scene: the number of cells whose model gives light, then per light level
/// (highest first) and per block name the cells, sorted by level and name.
fn emitter_table(scene: &Scene, registry: &Registry) -> String {
    let counts = scene.cell_counts();
    let mut rows: std::collections::BTreeMap<(std::cmp::Reverse<u8>, String), u64> =
        std::collections::BTreeMap::new();
    let mut total = 0u64;
    for (i, &id) in scene.models().iter().enumerate() {
        let emits = registry
            .get(id)
            .parts
            .iter()
            .any(|p| p.material.emission > 0.0);
        if !emits || counts[i + 1] == 0 {
            continue;
        }
        total += counts[i + 1];
        for state in registry.states(id) {
            let level = bedrock::light::light_level(state);
            if level > 0 {
                let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
                *rows
                    .entry((std::cmp::Reverse(level), name.to_string()))
                    .or_insert(0) += counts[i + 1];
            }
        }
    }
    let mut out = format!(
        "emitter_cells  {total}
"
    );
    for ((std::cmp::Reverse(level), name), cells) in rows {
        out.push_str(&format!(
            "emitter  level {level:2}  {name}  {cells}
"
        ));
    }
    out
}

/// One `--probe` line: the cell's states read from the world, its context, and what the scene
/// holds there.
fn probe_text(
    source: &dyn WorldSource,
    scene: &Scene,
    cells: &mut BedrockCells<'_>,
    p: [i32; 3],
) -> Result<String, String> {
    let label = format!("probe {},{},{}", p[0], p[1], p[2]);
    let bbox = scene.bbox();
    if !bbox.contains(p[0], p[1], p[2]) {
        return Ok(format!("{label}  outside the box\n"));
    }
    // The chunk of the probe and its eight neighbours, for the context lookups.
    let home = ChunkPos {
        x: p[0].div_euclid(16),
        z: p[2].div_euclid(16),
    };
    let mut chunks: HashMap<ChunkPos, Chunk> = HashMap::new();
    for dz in -1..=1 {
        for dx in -1..=1 {
            let pos = ChunkPos {
                x: home.x + dx,
                z: home.z + dz,
            };
            if let Some(chunk) = source
                .read_chunk(bbox.dim, pos)
                .map_err(|e| e.to_string())?
            {
                chunks.insert(pos, chunk);
            }
        }
    }
    let at = |x: i32, y: i32, z: i32| -> [Option<&BlockState>; 2] {
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let (lx, lz) = (x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
        match chunks.get(&pos) {
            Some(c) => [c.block(0, lx, y, lz), c.block(1, lx, y, lz)],
            None => [None, None],
        }
    };
    let [mut l0, mut l1] = at(p[0], p[1], p[2]);
    let text = |s: Option<&BlockState>| s.map_or("air".to_string(), census::state_text);
    let (text0, text1) = (text(l0), text(l1));
    let id = scene.cell(p[0], p[1], p[2]);
    if l0.is_none() {
        // A cell with only layer 1 is drawn as layer 0.
        (l0, l1) = (l1.take(), None);
    }
    let Some(l0) = l0 else {
        return Ok(format!(
            "{label}  layer0 {text0}  layer1 {text1}  context 0/0  scene_id {id}  family air  fallback no  match {}\n",
            if id == 0 { "yes" } else { "no" }
        ));
    };
    let lookup = |dx: i32, dy: i32, dz: i32| at(p[0] + dx, p[1] + dy, p[2] + dz);
    let rules = cells.rules();
    let mut ctx = Context::NONE;
    if rules.needs_context(l0) || l1.is_some_and(|s| rules.needs_context(s)) {
        ctx = rules.context(l0, l1, &lookup);
        if l1.is_none() {
            ctx.layer1 = 0;
        }
    }
    let expected = cells.model(l0, l1, ctx);
    let model = scene.model_id(id);
    let family = model.map_or("none", |m| cells.registry().family(m).name());
    let fallback = model.is_some_and(|m| cells.registry().get(m).fallback);
    Ok(format!(
        "{label}  layer0 {text0}  layer1 {text1}  context {}/{}  scene_id {id}  family {family}  fallback {}  match {}\n",
        ctx.layer0,
        ctx.layer1,
        if fallback { "yes" } else { "no" },
        if model == Some(expected.id) {
            "yes"
        } else {
            "no"
        },
    ))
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
