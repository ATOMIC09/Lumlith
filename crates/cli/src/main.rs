//! The `lumlith` command line.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use bedrock::BedrockWorld;
use bedrock::atlas;
use bedrock::attach;
use bedrock::biomes;
use bedrock::blockdata;
use bedrock::census;
use bedrock::models;
use bedrock::neighbours;
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use bedrock::tints;
use blocks::{Context, Registry};
use map::BiomeSource;
use project::{
    Axis, Cells, Device, Edition, Folders, GpuStats, JobState, Lens, LoadedScene, MapJob, MapShade,
    OpenWorld, Outputs, Packs, PngDepth, RenderJob, RenderResult, SceneBox, SceneCamera, SceneFile,
    SceneImage, SceneMode, SceneRender, Sun, dimension_name, folder_name, scan_start,
};
use scene::{CellModels, RenderBox, Scene};
use trace::{Camera, Settings, Tracer};
use world::{BlockState, Chunk, ChunkPos, Dimension, WorldSource};

/// Said by a command that only reads Bedrock's data when it is given other game files.
const ONLY_BEDROCK: &str = "only for Bedrock worlds";

mod bench;
mod columns;
mod compare;
mod cutbench;
mod cuttiles;
mod entitylist;
mod factlines;
mod fancy;
mod findlist;
mod flatmap;
mod isocheck;
mod isodraw;
mod isoregions;
mod isoscan;
mod isotiles;
mod isowhole;
mod mapcheck;
mod maptiles;

const USAGE: &str = "\
usage: lumlith worlds [--java-dir <dir>] [--worlds-dir <dir>]
       lumlith info <world> [--count [--threads <n>]] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith census <world> [--dim overworld|nether|end|all] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith blocks <world> [--dim overworld|nether|end|all] [--packs-dir <dir>] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith models <world> [--family <f>] [--name <block name>] [--limit <n>] [--dim overworld|nether|end|all] [--packs-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith find <world> <text> [--dim overworld|nether|end] [--near <x> <z>] [--block <name>] [--biome <name>] [--limit <n>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith entities <world> [--dim overworld|nether|end|all] [--box <dim> <x0> <y0> <z0> <x1> <y1> <z1>] [--kind <k>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith attach <world> --name <block name> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith neighbours <world> [--dim overworld|nether|end] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith icons <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> [--biome <name>] [--packs-dir <dir>] [--verify] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith scene <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> [--probe <x>,<y>,<z>]... [--words] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith render <world> --box <dim> <x0> <y0> <z0> <x1> <y1> <z1> --camera <x> <y> <z> --yaw <deg> --pitch <deg> --fov <deg> [--hfov] [--ortho <blocks>] [--blur <0..100>] [--sharp-at <x> <y> <z>] [--360] --size <W>x<H> --mode albedo|path|quick|fancy|vibrant [--game-brightness <0..100>] [--samples <n>] [--seed <n>] [--threads <n>] [--depth <n>] [--time <ticks>] [--sun-azimuth <deg> --sun-altitude <deg>] [--exposure <stops>] [--tone shoulder|none] [--fog <blocks>] [--sunbeams <0..100>] [--bits 8|16] [--exr <file>] [--no-aim] [--clean] [--no-clean] [--no-clouds] [--clouds-above] [--cloud-height <y>] [--reference <file.exr>] [--biome <name>] [--gpu [--adapter <text>] [--compare] [--bench counts|times|variants|session]] [--save-scene <file>] [--out <file>] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith render --scene <file> [--out <file>] [--exr <file>] [--threads <n>] [--no-clean] [--reference <file.exr>] [--gpu [--adapter <text>] [--compare] [--bench counts|times|variants|session]] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith columns <world> [--dim overworld|nether|end] [--region <rx> <rz>] [--probe <x> <z>]... [--top <y>] [--bench cuts] [--packs-dir <dir>] [--threads <n>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith map <world> [--dim overworld|nether|end] [--area <x0> <z0> <x1> <z1>] [--blocks-per-pixel <n>] [--pixels-per-block <n>] [--top <y>] [--shade] [--biome-colours] [--empty black|transparent|grey] [--biome <name>] [--sun-azimuth <deg>] [--sun-altitude <deg>] [--water-depth <0 to 1>] [--no-water-depth] [--cache-dir <dir>] [--no-cache] [--threads <n>] [--gpu [--adapter <text>] [--compare] [--tiles]] [--packs-dir <dir>] [--out <file>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith map-check <world> [--dim overworld|nether|end] (--area <x0> <z0> <x1> <z1> | --all) [--top <y>] [--biome <name>] [--threads <n>] [--packs-dir <dir>] [--worst <n>] [--out-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith iso-scan <world> [--dim overworld|nether|end] [--area <x0> <z0> <x1> <z1>] [--top <y>] [--margin <n>] [--cache-dir <dir>] [--side <yaw>] [--threads <n>] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith iso-check <world> [--dim overworld|nether|end] --area <x0> <z0> <x1> <z1> [--top <y>] [--margin <n>] [--from-cache --cache-dir <dir>] [--side <yaw>] [--pixels-per-block <n>] [--gpu] [--out <dir>] [--threads <n>] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith iso <world> (--area <x0> <z0> <x1> <z1> | --center <x> <z> --size <w> <h> | --whole) --yaw 45|135|225|315 (--pixels-per-block <n> | --blocks-per-pixel <n>) [--samples <n>|quick|fancy|vibrant[:<n>]] [--rays <n>] [--time <ticks>] [--sun-turn <degrees>] [--flat] [--cache-dir <dir>] [--tiles [--budget <MB>] [--pan <pixels>] [--compare] [--no-clean] [--top <y>] [--ceiling <y>]] --out <file> [--dim overworld|nether|end] [--threads <n>] [--packs-dir <dir>] [--java-dir <dir>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith packs [--packs-dir <dir>] [--dump <texture>]
       lumlith biomes <world> [--dim overworld|nether|end|all] [--out <file>] [--worlds-dir <dir>] [--snapshot-dir <dir>]
       lumlith tints [--biome <name>] [--packs-dir <dir>] [--out <file>]
       lumlith gpu-info [--adapter <text>]
       lumlith gpu-test [--adapter <text>] [--size <W>x<H>] [--out <file>]
  <world>  synthetic:demo, a Bedrock or Java world folder, or the name of a folder in a worlds folder
           or in the Java game's saves folder, or a .mcworld or .zip file or a world in one
           (backups.zip/New World)
  --count               info: also count the chunks that hold blocks, the blocks, their kinds and the biomes
                        (on all cores, or --threads)
  --worlds-dir <dir>    the worlds folder (default: the game's own folders)
  --snapshot-dir <dir>  where snapshot copies are made (default: a cache folder); Java worlds are read in place
  --java-dir <dir>      the Java game's folder or one of its jars (default: .minecraft); a Java world is drawn with
                        the newest installed release of 1.14 or newer
                        find: prints the biomes, signs and blocks of one dimension (default: overworld) that
                        the text finds, nearest to --near (default: the spawn point); with --block or --biome
                        (no text needed) the total, the chunks, with --block the groups of blocks that stand
                        close together (number and nearest block), the time and the first --limit
                        positions; --limit (default: 10) holds for the groups too
                        entities: counts block entities and armor stands by kind; with --box (max exclusive) or
                        --kind it also prints one line per value
  --kind <k>            entities: this kind only, by its stored id (such as Sign or Bed) or ArmorStand
  --dim <dim>           census, blocks, models, biomes, entities: the dimension to count (default: all)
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
  --blur <0..100>       render, path or quick: a lens that blurs what is not at the sharp distance; a point
                        infinitely far becomes a disc of up to 8% of the picture's height (default 0: off).
                        With blur quick light takes 256 rays per pixel
  --sharp-at <x> <y> <z>  render: a point the sharp plane of --blur goes through; without it, or behind the
                        eye, what the middle of the picture shows (the sky: everything sharp)
  --360                 render: the full sphere around the eye; --size must be W x W/2; --pitch and --fov do
                        not count
  --view <name|number>  render: with --scene, one of the views saved in the file (numbers from 1)
  --mode <mode>         render: albedo, path, quick, fancy or vibrant; albedo is the texture colour of the first surface, no lighting; path is
                        sunlit diffuse surfaces with sky light, shadows and bounced light; quick (GPU only,
                        also with --scene) is lit by the sun, sky and glow, without noise: the mean of
                        --samples rays per pixel, 1 to 16 (default 16); 1 goes through the pixel's centre.
                        --save-scene writes it as the look Preview, which --scene draws this way by itself;
                        fancy (GPU only, also with --scene) is the game's own light without shaders: a fixed
                        shade per side, soft corners and lamp light by levels, no shadows, 16 rays;
                        --save-scene writes it as the look Fancy, which --scene draws this way by itself;
                        vibrant (GPU only, also with --scene) is path tracing with another sky, light, water and
                        mood; it takes what path takes, but --compare and --bench
  --game-brightness <n> render, --mode fancy: the game's brightness setting, 0 to 100 (default 50)
  --whole               iso: all land of the dimension as one picture, drawn by tiles and written as it goes;
                        with it only the look, --top, --budget and --no-clean of --tiles go
  --samples fancy       iso: the game's own light, at its middle brightness; draws by tiles
  --samples vibrant     iso: path traced samples in the look Vibrant, 64 or vibrant:<n>; draws by tiles
  --rays <n>            iso, in quick light and the game's own: rays per pixel, 1 to 16 (default 16)
  --flat                iso: flat light, the plain colours of the blocks with a fixed shade per side; no sun,
                        shadow or night, and no samples
  --sun-turn <degrees>  iso: turns the sun of --time by whole degrees, clockwise seen from above
  --depth <n>           render, path: bounces after the first hit (default 5)
  --time <ticks>        render, path: the sun's place, 6000 overhead (default), 18000 underfoot; at 0 and
                        12000 it stands 12 degrees high in the east and in the west, sunset is near 12790
  --sun-azimuth <deg>   render, path: with --sun-altitude, sets the sun by compass degrees (0 north, 90 east)
                        and height above the horizon instead of --time
  --sun-altitude <deg>  render, path: see --sun-azimuth
  --exposure <stops>    render, path: the light is multiplied by 2^stops (default 0), then the tone curve
  --tone <curve>        render, path: shoulder (default; highlights above 0.8 roll off towards 1) or none (clamp)
  --fog <blocks>        render, path or quick: the distance fades into the colour of the horizon, nothing
                        else is left from this many blocks on (default 0: no fog)
  --sunbeams <0..100>   render, path: how strongly the light of the sun or the moon shows in the air
                        (default: the scene file's, else 0)
  --bits <8|16>         render: PNG depth (default 8)
  --exr <file>          render: also write the linear light (before exposure and tone) as a 32-bit float EXR
  --save-scene <file>   render: also write the world and the view to a scene file
  --scene <file>        render: draw the world and the view of a scene file, in its look; it takes the place of <world>
                        and of the options that set the view, so only those of its form can be added
  --samples <n>         render: samples per pixel (default 1, the pixel centre; more are jittered)
  --seed <n>            render: the seed of the jitter (default 0)
  --threads <n>         render, columns: the number of threads (default: all cores)
  --area <x0> <z0> <x1> <z1>
                        map: the block area, max exclusive (default: the whole dimension)
  --blocks-per-pixel <n>
                        map: 1, 2, 4, 8 or 16 (default 1)
  --pixels-per-block <n>
                        map: 1, 2, 4, 8, 16, 32, 64, 128 or 256 (default 1); draws the textures; not with --blocks-per-pixel above 1
  --shade               map: slope shading, sun shadows (up to 32 blocks) and water darkened by depth
  --biome-colours       map: one flat colour per numeric biome id, and a table of ids, names and columns
  --empty <mode>        map: colour of columns with no blocks and of missing chunks: black (default),
                        grey, or transparent (the PNG gets an alpha channel)
  --water-depth <0 to 1>
                        map, with --shade: how much water is darkened by its depth (default 1)
  --no-water-depth      map, with --shade: leave the water as it is, as --water-depth 0
                        map, with --shade: --sun-azimuth (default 315) and --sun-altitude (default 55) set the sun
  --ceiling <y>         iso --tiles: the rays meet nothing above y, but the regions are those of the whole
                        world; what was never read of one shows grey
  --top <y>             columns, map, map-check, iso-scan, iso-check, iso --tiles: draw as if every block above y were air (the nether
                        is otherwise drawn from under its roof); map-check on the nether needs it
  --cache-dir <dir>     map: the region cache folder (default: out/mapcache/<world folder name>)
  --no-cache            map: neither read nor write the cache
                        map writes a PNG (default out/map-<world>-<dim>.png) and prints the cache and time counts
  --all                 map-check: check every region of the dimension in turn
  --worst <n>           map-check: list this many off columns (default 20)
  --out-dir <dir>       map-check: write a side by side PNG (map, render) of each of the 10 worst columns here
                        map-check renders the area from above (albedo, 16 pixels per block), draws the map
                        of it and prints, per block column, how far the two are apart
                        iso-scan: per region of 512 x 512 blocks that touches --area (default: all), the
                        stored bricks that rays looking down at pitch 30 from yaw 45, 135, 225 or 315 can see
                        iso-check: draws --area (albedo, parallel rays, the four yaws) with all bricks and with
                        the hidden ones black, and counts the pixels that differ; a ray that meets a block
                        of the margin before the area is left out and listed apart
  --cache-dir <dir>     iso-scan: load the regions the folder has and store the others there;
                        iso-check: the folder for --from-cache
  --side <yaw>          iso-scan: scan for the view from 45, 135, 225 or 315 only (no --cache-dir);
                        iso-check: draw that side from regions scanned for it (no --from-cache)
  --from-cache          iso-check: draw from region files (made when missing), which may lie side by side,
                        with the biomes' tints; the area must lie on multiples of 8
  --margin <n>          iso-scan, iso-check: blocks read around a region or the area, for what rays meet before
                        they get there (default 32, rounded up to a multiple of 8)
                        iso-check: --pixels-per-block is 1 to 256, a power of two (default 1), --out a folder for
                        the pictures
  --region <rx> <rz>    columns: scan this region only (default: every region of the dimension); prints the layer
                        counts of the map's columns and a checksum; --probe <x> <z> prints one column's layers;
                        --bench cuts measures instead (memory and time of new height cuts from kept regions)
                        render writes a PNG (default out/render.png) and prints its checksum
                        biomes: the id table, one row per numeric biome id (default: out/biomes-<world>-<dim>.tsv);
                        tints: the table of all biomes (default: out/tints.tsv)
  --adapter <text>      gpu-info, gpu-test, render --gpu, map --gpu: the GPU whose name contains the text (default: the best real GPU)
                        gpu-test: runs a compute shader, compares its image with the CPU's, writes a PNG
                        (default size 512x256, default out/gpu-test.png) and prints both checksums
  --no-clouds           render: no clouds in the sky, in the End no purple glow; also without it there are no
                        clouds in the Nether or with parallel rays
  --clouds-above        render: with the camera above the clouds there are clouds only with this or with
                        the scene file's clouds_above
  --cloud-height <y>    render: the height of the clouds, -64 to 2048 (default: the scene file's, else 192)
  --no-aim              render, --mode path: no aimed emitter rays (on the CPU and the GPU); a bounce ray that meets
                        an emitter receives its light with weight 1
  --clean               render, --mode path --gpu: take the noise out of the PNG and print the filter's
                        times; the EXR keeps the light as rendered, --reference measures the cleaned light
  --no-clean            render: keep the noise; a scene file's picture has it taken out with --gpu
  --reference <file>    render, --mode path: also print rms_vs_reference, the root mean square of the linear
                        difference (render minus reference) over all pixels and channels, against a linear EXR
                        written by --exr with the same view and size
  --gpu                 map: draw on the GPU (not with --biome-colours), prints
                        gpu_upload_ms, gpu_draw_ms and the image checksum
  --tiles               map, with --gpu: draw the map through the tiles the window uses, to check and time them
                        iso: the same for the isometric view; --budget is the graphics memory in MB
                        (default 1536), --pan moves the view by that many pixels ten times, --compare
                        draws each tile again with all regions loaded and counts the pixels that differ
  --no-clean            iso --tiles, with --samples: leave the noise in the tiles (the noise filter is on
                        otherwise, and off with --compare)
  --gpu                 render: draw on the GPU; --mode albedo with --samples 1 (column tints and see-through
                        surfaces as on the CPU), prints gpu_upload_ms, gpu_render_ms and the checksum;
                        --mode path with all its options (aimed emitter rays as on the CPU unless --no-aim), finished on the CPU, prints
                        also samples_per_second and batches
  --bench <what>        render, with --mode path --gpu: measure the view instead of writing an image; prints a
                        tab-separated table and writes it to --out (default: out/bench-<what>.tsv). counts: the
                        work of the ray walk per bounce and ray kind (--samples, default 2); times: milliseconds
                        per sample for several depths, with and without aimed and sun shadow rays; variants: times shader
                        variants that each test one cause, against the unchanged shader; session: adds --samples
                        samples (default 64) in batches of rows and by time, with the longest batch and the speed,
                        compared with the plain render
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
    /// `--java-dir`: the Java game's folder or a jar of it.
    java_dir: Option<PathBuf>,
    /// `--biome` for `tints` and `render`.
    biome: Option<String>,
    /// `--dump` for `packs`: the texture to write as PNG.
    dump: Option<String>,
    /// `--family` for `models`.
    family: Option<String>,
    /// `--name` for `models`.
    name: Option<String>,
    /// `--kind` for `entities`.
    kind: Option<String>,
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
    /// `--blur`, `--sharp-at`, `--360` and `--view` for `render`.
    blur: Option<f64>,
    sharp_at: Option<[f64; 3]>,
    panorama: bool,
    view: Option<String>,
    /// `--size` for `render`: width and height.
    size: Option<(u32, u32)>,
    /// `--mode` for `render`.
    mode: Option<String>,
    /// `--game-brightness`, `--fancy-params` and `--facts` for `render --mode fancy`.
    game_brightness: Option<u32>,
    fancy_params: Option<PathBuf>,
    facts: Option<PathBuf>,
    /// `--samples`, `--seed` and `--threads` for `render`.
    samples: Option<u32>,
    /// `--samples quick`, `--samples fancy` and `--samples vibrant[:<n>]` for `iso`.
    quick: bool,
    fancy: bool,
    vibrant: bool,
    /// `--rays` for `iso` in quick light.
    rays: Option<u32>,
    seed: Option<u64>,
    threads: Option<usize>,
    /// `--depth`, `--time`, `--sun-azimuth`, `--sun-altitude` and `--exposure` for `render`.
    depth: Option<u32>,
    time: Option<f64>,
    sun_azimuth: Option<f64>,
    sun_altitude: Option<f64>,
    exposure: Option<f32>,
    /// `--fog` for `render`: the distance of the full fog in blocks.
    fog: Option<f32>,
    /// `--sunbeams` for `render`, of 100.
    sunbeams: Option<f32>,
    /// `--tone`, `--bits` and `--exr` for `render`.
    tone: Option<String>,
    bits: Option<u32>,
    exr: Option<PathBuf>,
    /// `--no-aim` for `render`: no aimed emitter rays, on the CPU and the GPU.
    no_aim: bool,
    /// `--no-clouds` for `render`.
    no_clouds: bool,
    /// `--clouds-above` for `render`.
    clouds_above: bool,
    /// `--cloud-height` for `render`.
    cloud_height: Option<f64>,
    /// `--clean` for `render`: the noise filter.
    clean: bool,
    /// `--no-clean` for `render`: not the noise filter, whatever the scene file says.
    no_clean: bool,
    /// `--reference` for `render`: a linear EXR to compare the render with.
    reference: Option<PathBuf>,
    /// `--scene` for `render`: the scene file to draw.
    scene: Option<PathBuf>,
    /// `--save-scene` for `render`: the scene file to write.
    save_scene: Option<PathBuf>,
    /// The first option of `render` that a scene file sets itself.
    set_by_scene: Option<String>,
    /// `--count` for `info`.
    count: bool,
    /// `--near` for `find`: x and z.
    near: Option<[i32; 2]>,
    /// `--block` for `find`.
    block: Option<String>,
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
    /// `--water-depth` for `map`.
    water_depth: Option<f32>,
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
    /// `--tiles` for `map --gpu` and `iso`.
    tiles: bool,
    /// `--whole` for `iso`.
    whole: bool,
    /// `--budget`, `--pan` and `--compare` of `iso --tiles`.
    iso_tiles: isotiles::Tiled,
    /// `--bench` for `render --gpu`.
    bench: Option<String>,
    /// `--all` for `map-check`.
    all: bool,
    /// `--worst` for `map-check`.
    worst: Option<usize>,
    /// `--out-dir` for `map-check`.
    out_dir: Option<PathBuf>,
    /// `--margin` for `iso-scan` and `iso-check`.
    margin: Option<u32>,
    /// `--side` for `iso-scan` and `iso-check`.
    side: Option<f64>,
    /// `--from-cache` for `iso-check`.
    from_cache: bool,
    /// `--gpu-regions` for `iso-check`.
    gpu_regions: bool,
    /// `--center` for `iso`: the block column (x, z) in the middle of the picture.
    centre: Option<[i32; 2]>,
    /// `--flat` for `iso`: flat light.
    flat: bool,
    /// `--sun-turn` for `iso`, in degrees.
    sun_turn: Option<u16>,
}

/// The command a command line is parsed for; it decides which options are allowed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Worlds,
    Info,
    Census,
    Blocks,
    Entities,
    Find,
    Models,
    Attach,
    Neighbours,
    Scene,
    Render,
    Icons,
    Columns,
    Map,
    MapCheck,
    IsoScan,
    IsoCheck,
    Iso,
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
    let quick_mode = args.windows(2).any(|w| w == ["--mode", "quick"]);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        // The options that say how and where to draw may go with `--scene`; all others may not.
        let with_scene = [
            "--scene",
            "--view",
            "--out",
            "--exr",
            "--threads",
            "--gpu",
            "--adapter",
            "--compare",
            "--no-clean",
            "--reference",
            "--bench",
            "--packs-dir",
            "--java-dir",
            "--worlds-dir",
            "--snapshot-dir",
            "--game-brightness",
            "--fancy-params",
            "--facts",
        ];
        if command == Command::Render
            && opts.set_by_scene.is_none()
            && arg.starts_with("--")
            && !with_scene.contains(arg)
            // Quick light and the game's own light are ways to draw, so they may go with a scene
            // file.
            && !(*arg == "--mode" && matches!(iter.clone().next(), Some(&"quick" | &"fancy")))
            && !(*arg == "--samples" && quick_mode)
        {
            opts.set_by_scene = Some(arg.to_string());
        }
        match *arg {
            "--scene" if command == Command::Render => {
                opts.scene = Some(PathBuf::from(iter.next()?));
            }
            "--save-scene" if command == Command::Render => {
                opts.save_scene = Some(PathBuf::from(iter.next()?));
            }
            "--worlds-dir" if !matches!(command, Command::Packs | Command::Tints) => {
                opts.worlds_dir = Some(PathBuf::from(iter.next()?));
            }
            "--snapshot-dir"
                if !matches!(command, Command::Worlds | Command::Packs | Command::Tints) =>
            {
                opts.snapshot_dir = Some(PathBuf::from(iter.next()?));
            }
            "--java-dir"
                if matches!(
                    command,
                    Command::Worlds
                        | Command::Info
                        | Command::Find
                        | Command::Scene
                        | Command::Render
                        | Command::Columns
                        | Command::Map
                        | Command::MapCheck
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
                ) =>
            {
                opts.java_dir = Some(PathBuf::from(iter.next()?));
            }
            "--center" if command == Command::Iso => {
                let x = iter.next()?.parse().ok()?;
                let z = iter.next()?.parse().ok()?;
                opts.centre = Some([x, z]);
            }
            "--size" if command == Command::Iso => {
                let w = iter.next()?.parse().ok()?;
                let h = iter.next()?.parse().ok()?;
                opts.size = Some((w, h));
            }
            "--yaw" if command == Command::Iso => opts.yaw = Some(iter.next()?.parse().ok()?),
            "--samples" if command == Command::Iso => {
                let value = iter.next()?;
                if *value == "quick" {
                    opts.quick = true;
                } else if *value == "fancy" {
                    opts.fancy = true;
                } else if let Some(rest) = value.strip_prefix("vibrant") {
                    opts.vibrant = true;
                    opts.samples = Some(match rest.strip_prefix(':') {
                        Some(n) => n.parse().ok().filter(|&n| n > 0)?,
                        None if rest.is_empty() => project::ISO_SAMPLES,
                        None => return None,
                    });
                } else {
                    opts.samples = Some(value.parse().ok()?);
                }
            }
            "--rays" if command == Command::Iso => opts.rays = Some(iter.next()?.parse().ok()?),
            "--time" if command == Command::Iso => opts.time = Some(iter.next()?.parse().ok()?),
            "--flat" if command == Command::Iso => opts.flat = true,
            "--sun-turn" if command == Command::Iso => {
                opts.sun_turn = Some(iter.next()?.parse().ok()?);
            }
            "--gpu-regions" if command == Command::IsoCheck => opts.gpu_regions = true,
            "--dim"
                if matches!(
                    command,
                    Command::Census
                        | Command::Blocks
                        | Command::Entities
                        | Command::Find
                        | Command::Models
                        | Command::Attach
                        | Command::Neighbours
                        | Command::Biomes
                        | Command::Columns
                        | Command::Map
                        | Command::MapCheck
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
                ) =>
            {
                (opts.dim, opts.dim_name) = match *iter.next()? {
                    // One dimension at a time for `attach` and `neighbours`.
                    "all"
                        if !matches!(
                            command,
                            Command::Find
                                | Command::Attach
                                | Command::Neighbours
                                | Command::Columns
                                | Command::Map
                                | Command::MapCheck
                                | Command::IsoScan
                                | Command::IsoCheck
                                | Command::Iso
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
                        | Command::IsoCheck
                        | Command::Iso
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
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
                        | Command::Tints
                ) =>
            {
                opts.packs_dir = Some(PathBuf::from(iter.next()?));
            }
            "--biome"
                if matches!(
                    command,
                    Command::Tints
                        | Command::Find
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
            "--limit" if matches!(command, Command::Models | Command::Find) => {
                opts.limit = Some(iter.next()?.parse().ok()?);
            }
            "--near" if command == Command::Find => {
                let x = iter.next()?.parse().ok()?;
                let z = iter.next()?.parse().ok()?;
                opts.near = Some([x, z]);
            }
            "--block" if command == Command::Find => {
                opts.block = Some(iter.next()?.to_string());
            }
            "--kind" if command == Command::Entities => {
                opts.kind = Some(iter.next()?.to_string());
            }
            "--box"
                if matches!(
                    command,
                    Command::Scene | Command::Render | Command::Icons | Command::Entities
                ) =>
            {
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
            "--blur" if command == Command::Render => opts.blur = Some(iter.next()?.parse().ok()?),
            "--sharp-at" if command == Command::Render => {
                let mut p = [0f64; 3];
                for v in &mut p {
                    *v = iter.next()?.parse().ok()?;
                }
                opts.sharp_at = Some(p);
            }
            "--360" if command == Command::Render => opts.panorama = true,
            "--view" if command == Command::Render => opts.view = Some(iter.next()?.to_string()),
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
            "--game-brightness" if command == Command::Render => {
                opts.game_brightness = Some(iter.next()?.parse().ok()?);
            }
            "--fancy-params" if command == Command::Render => {
                opts.fancy_params = Some(PathBuf::from(iter.next()?));
            }
            "--facts" if command == Command::Render => {
                opts.facts = Some(PathBuf::from(iter.next()?));
            }
            "--samples" if command == Command::Render => {
                opts.samples = Some(iter.next()?.parse().ok()?);
            }
            "--seed" if command == Command::Render => opts.seed = Some(iter.next()?.parse().ok()?),
            "--threads"
                if matches!(
                    command,
                    Command::Info
                        | Command::Render
                        | Command::Columns
                        | Command::Map
                        | Command::MapCheck
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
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
            "--fog" if command == Command::Render => opts.fog = Some(iter.next()?.parse().ok()?),
            "--sunbeams" if command == Command::Render => {
                opts.sunbeams = Some(iter.next()?.parse().ok()?)
            }
            "--tone" if command == Command::Render => opts.tone = Some(iter.next()?.to_string()),
            "--bits" if command == Command::Render => opts.bits = Some(iter.next()?.parse().ok()?),
            "--exr" if command == Command::Render => {
                opts.exr = Some(PathBuf::from(iter.next()?));
            }
            "--no-aim" if command == Command::Render => opts.no_aim = true,
            "--clean" if command == Command::Render => opts.clean = true,
            "--no-clean" if command == Command::Render => opts.no_clean = true,
            "--no-clouds" if command == Command::Render => opts.no_clouds = true,
            "--clouds-above" if command == Command::Render => opts.clouds_above = true,
            "--cloud-height" if command == Command::Render => {
                opts.cloud_height = Some(iter.next()?.parse().ok()?);
            }
            "--reference" if command == Command::Render => {
                opts.reference = Some(PathBuf::from(iter.next()?));
            }
            "--gpu" if matches!(command, Command::Render | Command::Map | Command::IsoCheck) => {
                opts.gpu = true;
            }
            "--bench" if matches!(command, Command::Render | Command::Columns) => {
                opts.bench = Some(iter.next()?.to_string());
            }
            "--compare" if matches!(command, Command::Render | Command::Map) => {
                opts.compare = true;
            }
            "--tiles" if matches!(command, Command::Map | Command::Iso) => opts.tiles = true,
            "--whole" if command == Command::Iso => opts.whole = true,
            "--budget" if command == Command::Iso => {
                opts.iso_tiles.budget_mb = Some(iter.next()?.parse().ok()?);
            }
            "--pan" if command == Command::Iso => {
                opts.iso_tiles.pan = Some(iter.next()?.parse().ok()?);
            }
            "--compare" if command == Command::Iso => opts.iso_tiles.compare = true,
            "--no-clean" if command == Command::Iso => opts.iso_tiles.no_clean = true,
            "--ceiling" if command == Command::Iso => {
                opts.iso_tiles.ceiling = Some(iter.next()?.parse().ok()?);
            }
            "--count" if command == Command::Info => opts.count = true,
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
            "--top"
                if matches!(
                    command,
                    Command::Columns
                        | Command::Map
                        | Command::MapCheck
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
                ) =>
            {
                opts.top = Some(iter.next()?.parse().ok()?);
            }
            "--area"
                if matches!(
                    command,
                    Command::Map
                        | Command::MapCheck
                        | Command::IsoScan
                        | Command::IsoCheck
                        | Command::Iso
                ) =>
            {
                let mut a = [0i32; 4];
                for v in &mut a {
                    *v = iter.next()?.parse().ok()?;
                }
                opts.area = Some(a);
            }
            "--blocks-per-pixel" if matches!(command, Command::Map | Command::Iso) => {
                opts.blocks_per_pixel = Some(iter.next()?.parse().ok()?);
            }
            "--pixels-per-block"
                if matches!(command, Command::Map | Command::IsoCheck | Command::Iso) =>
            {
                opts.pixels_per_block = Some(iter.next()?.parse().ok()?);
            }
            "--cache-dir"
                if matches!(
                    command,
                    Command::Map | Command::IsoScan | Command::IsoCheck | Command::Iso
                ) =>
            {
                opts.cache_dir = Some(PathBuf::from(iter.next()?));
            }
            "--no-cache" if command == Command::Map => opts.no_cache = true,
            "--side" if matches!(command, Command::IsoScan | Command::IsoCheck) => {
                opts.side = Some(iter.next()?.parse().ok()?);
            }
            "--from-cache" if command == Command::IsoCheck => opts.from_cache = true,
            "--shade" if command == Command::Map => opts.shade = true,
            "--no-water-depth" if command == Command::Map => opts.no_water_depth = true,
            "--water-depth" if command == Command::Map => {
                opts.water_depth = Some(iter.next()?.parse().ok()?);
            }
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
            "--margin"
                if matches!(command, Command::IsoScan | Command::IsoCheck | Command::Iso) =>
            {
                opts.margin = Some(iter.next()?.parse().ok()?);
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
        ["entities", rest @ ..] => match parse_options(rest, Command::Entities) {
            Some(o) if o.positional.len() == 1 => {
                entitylist::entities_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["find", rest @ ..] => match parse_options(rest, Command::Find) {
            // The text is left out only where --block or --biome says what to find.
            Some(o)
                if o.positional.len() == 2
                    || o.positional.len() == 1 && (o.block.is_some() || o.biome.is_some()) =>
            {
                let text = o.positional.get(1).map_or("", String::as_str);
                findlist::find_command(&o.positional[0], text, &o)
            }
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
            Some(o) if o.scene.is_some() => match (o.positional.is_empty(), &o.set_by_scene) {
                (false, _) => Err("give a world or --scene, not both".to_string()),
                (true, Some(option)) if option == "--save-scene" => Err(
                    "--save-scene cannot be used with --scene: copy the scene file instead"
                        .to_string(),
                ),
                (true, Some(option)) => Err(format!(
                    "{option} cannot be used with --scene: the scene file sets it"
                )),
                (true, None) => render_command(None, &o),
            },
            Some(o)
                if o.positional.len() == 1
                    && o.bbox.is_some()
                    && o.camera.is_some()
                    && o.yaw.is_some()
                    && (o.pitch.is_some() || o.panorama)
                    && (o.fov.is_some() || o.ortho.is_some() || o.panorama)
                    && o.size.is_some()
                    && o.mode.is_some() =>
            {
                render_command(Some(&o.positional[0]), &o)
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
        ["iso-scan", rest @ ..] => match parse_options(rest, Command::IsoScan) {
            Some(o) if o.positional.len() == 1 => iso_scan_command(&o.positional[0], &o),
            _ => return usage_error(),
        },
        ["iso", rest @ ..] => match parse_options(rest, Command::Iso) {
            Some(o)
                if o.positional.len() == 1
                    && o.out.is_some()
                    && o.yaw.is_some()
                    && (if o.whole {
                        o.area.is_none() && o.centre.is_none() && o.size.is_none()
                    } else {
                        o.area.is_some() != (o.centre.is_some() && o.size.is_some())
                    })
                    && o.pixels_per_block.is_some() != o.blocks_per_pixel.is_some() =>
            {
                iso_command(&o.positional[0], &o)
            }
            _ => return usage_error(),
        },
        ["iso-check", rest @ ..] => match parse_options(rest, Command::IsoCheck) {
            Some(o) if o.positional.len() == 1 && o.area.is_some() => {
                iso_check_command(&o.positional[0], &o)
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
    // The worlds are closed by now; their copies are deleted before the program ends.
    project::finish_removals();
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

/// The folders the options name.
fn folders(opts: &Options) -> Folders {
    Folders {
        worlds_dir: opts.worlds_dir.clone(),
        snapshot_dir: opts.snapshot_dir.clone(),
        packs_dir: opts.packs_dir.clone(),
        cache_dir: None,
        java_dir: opts.java_dir.clone(),
    }
}

/// The text of a `project` error, naming the option that helps.
fn error_text(e: project::Error) -> String {
    let option = match &e {
        project::Error::NoWorldsFolder => "--worlds-dir",
        project::Error::NoPacksFolder => "--packs-dir",
        project::Error::NoJavaGame => "--java-dir",
        project::Error::NoSnapshotFolder => "--snapshot-dir",
        project::Error::NotAWorld(_)
        | project::Error::TooOld(_)
        | project::Error::ImageTooLarge { .. }
        | project::Error::Changed(_)
        | project::Error::Damaged(_)
        | project::Error::InUse(_)
        | project::Error::Other(_) => return e.to_string(),
    };
    format!("{e}; use {option} <dir>")
}

/// Builds the text printed by `lumlith worlds`.
fn worlds(opts: &Options) -> Result<String, String> {
    let found = folders(opts).list_worlds().map_err(error_text)?;
    let count = found.len();
    let mut out = String::new();
    for w in found {
        let version = w.saved_by.and_then(|s| s.name);
        out.push_str(&format!(
            "{}  {}{}  {}\n",
            w.folder,
            w.edition.name(),
            version.map(|v| format!(" {v}")).unwrap_or_default(),
            w.name.as_deref().unwrap_or("(no name)")
        ));
    }
    out.push_str(&format!(
        "{count} {}\n",
        if count == 1 { "world" } else { "worlds" }
    ));
    Ok(out)
}

/// The Bedrock world that the command `what` looks into.
fn bedrock_world<'a>(opened: &'a OpenWorld, what: &str) -> Result<&'a BedrockWorld, String> {
    opened.bedrock().ok_or_else(|| match opened.edition() {
        Some(Edition::Java) => ONLY_BEDROCK.to_string(),
        _ => format!("{what} needs a Bedrock world"),
    })
}

/// "1 chunk" or "N chunks".
fn count_text(n: usize) -> String {
    if n == 1 {
        "1 chunk".to_string()
    } else {
        format!("{n} chunks")
    }
}

/// Builds the text printed by `lumlith info`.
fn info(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let (world, bedrock) = (opened.source(), opened.bedrock());
    let mut out = format!("world  {spec}\n");
    if let Some(b) = bedrock {
        out.push_str(&format!("name   {}\n", b.level_name().unwrap_or("(none)")));
        out.push_str(&format!(
            "source  {}\n",
            if opened.from_snapshot() {
                "snapshot copy"
            } else {
                "in place"
            }
        ));
    }
    if let Some(j) = opened.java() {
        out.push_str(&format!("name   {}\n", j.name().unwrap_or("(none)")));
        out.push_str(&format!(
            "version  Java {} (data version {})\n",
            j.version_name().unwrap_or("(unnamed)"),
            j.data_version()
        ));
        out.push_str("source  in place\n");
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
    out.push_str(&factlines::facts(&opened, opts)?);
    Ok(out)
}

/// Builds the text printed by `lumlith census` and writes the state count table.
fn census_command(spec: &str, opts: &Options) -> Result<String, String> {
    let start = Instant::now();
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "census")?;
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
        if opened.from_snapshot() {
            "snapshot copy"
        } else {
            "in place"
        }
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

/// Builds the text printed by `lumlith biomes` and writes the id table.
fn biomes_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "biomes")?;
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
        if opened.from_snapshot() {
            "snapshot copy"
        } else {
            "in place"
        }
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

/// Builds the text printed by `lumlith tints` and writes the table of all biomes.
fn tints_command(opts: &Options) -> Result<String, String> {
    let packs = folders(opts).open_packs().map_err(error_text)?;
    let stack = packs.bedrock().ok_or(ONLY_BEDROCK)?;
    let all = tints::BiomeTints::load(packs.dir(), stack).map_err(|e| e.to_string())?;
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

/// Builds the text printed by `lumlith blocks` and writes the texture table.
fn blocks_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "blocks")?;
    let packs = folders(opts).open_packs().map_err(error_text)?;
    let stack = packs.bedrock().ok_or(ONLY_BEDROCK)?;
    let dims = match opts.dim {
        Some(dim) => vec![dim],
        None => world.dimensions(),
    };
    let result = census::run(world, &dims).map_err(|e| e.to_string())?;
    let rows = blockdata::coverage(stack, &result);
    let s = blockdata::summarize(&rows);
    let (model_rows, mut registry) =
        models::coverage_models(&|name| blockdata::block_entry(stack, name), &result);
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
        &|name| blockdata::block_entry(stack, name),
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
    let packed = atlas::build_atlas(stack, &keys);
    let atlas_time = atlas_start.elapsed();
    let atlas_path =
        PathBuf::from("out").join(format!("atlas-{}-{}.png", folder_name(spec), opts.dim_name));
    let png = atlas::level0_image(&packed.atlas).encode_png()?;
    std::fs::write(&atlas_path, png).map_err(|e| format!("{}: {e}", atlas_path.display()))?;

    let dim_names: Vec<&str> = dims.iter().map(|d| dimension_name(*d)).collect();
    let mut out = format!("world  {spec}\n");
    out.push_str(&format!(
        "source  {}\n",
        if opened.from_snapshot() {
            "snapshot copy"
        } else {
            "in place"
        }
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

/// Builds the text printed by `lumlith models` and writes the model sheet and its index table.
fn models_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "models")?;
    let packs = folders(opts).open_packs().map_err(error_text)?;
    let stack = packs.bedrock().ok_or(ONLY_BEDROCK)?;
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
    let sheet = models::model_sheet(stack, &result, &selection, opts.limit.unwrap_or(64))?;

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

/// Builds the text printed by `lumlith attach`.
fn attach_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "attach")?;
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

/// Builds the text printed by `lumlith neighbours`.
fn neighbours_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let world = bedrock_world(&opened, "neighbours")?;
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let result = neighbours::run(world, dim).map_err(|e| e.to_string())?;
    Ok(neighbours::table_text(&result))
}

/// The view the options of `render` describe.
fn scene_from_options(spec: &str, opts: &Options) -> Result<SceneFile, String> {
    let (dimension, min, max) = opts.bbox.ok_or("render needs --box")?;
    let (width, height) = opts.size.ok_or("render needs --size")?;
    // With --ortho the field of view is ignored, so it may be left out; with --360 the pitch too.
    let ignored = opts.ortho.is_some() || opts.panorama;
    let fov = opts.fov.or(ignored.then_some(60.0));
    let (eye, yaw, pitch, fov) = opts
        .camera
        .zip(opts.yaw)
        .zip(opts.pitch.or(opts.panorama.then_some(0.0)))
        .zip(fov)
        .map(|(((eye, yaw), pitch), fov)| (eye, yaw, pitch, fov))
        .ok_or("render needs --camera, --yaw, --pitch and --fov (or --ortho)")?;
    let mode = match opts.mode.as_deref() {
        Some("albedo") => SceneMode::Albedo,
        Some("path") => SceneMode::Path,
        Some("vibrant") => SceneMode::Vibrant,
        Some("quick") => SceneMode::Preview,
        Some("fancy") => SceneMode::Fancy,
        _ => return Err("--mode must be albedo, path, quick, fancy or vibrant".to_string()),
    };
    let sun = match (opts.sun_azimuth, opts.sun_altitude) {
        (Some(azimuth), Some(altitude)) => Sun::Angles { azimuth, altitude },
        (None, None) => Sun::Time(opts.time.unwrap_or(6000.0)),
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
    let fog = opts.fog.unwrap_or(0.0);
    if !(fog.is_finite() && fog >= 0.0) {
        return Err("--fog must be a number of blocks, 0 or more".to_string());
    }
    if fog > 0.0 && mode == SceneMode::Albedo {
        return Err("--fog needs --mode path or quick".to_string());
    }
    let blur = opts.blur.unwrap_or(0.0);
    if !(0.0..=100.0).contains(&blur) {
        return Err("--blur must be a number from 0 to 100".to_string());
    }
    if blur > 0.0 && (mode == SceneMode::Albedo || opts.ortho.is_some()) {
        return Err("--blur needs --mode path or quick, without --ortho".to_string());
    }
    if opts.panorama && opts.ortho.is_some() {
        return Err("--360 and --ortho cannot both be given".to_string());
    }
    if opts.panorama && u64::from(width) != 2 * u64::from(height) {
        return Err("--360 needs a --size twice as wide as high".to_string());
    }
    let lens = match opts.ortho {
        Some(height) => Lens::Orthographic { height },
        None if opts.panorama => Lens::Panorama,
        None => Lens::Perspective {
            fov,
            axis: if opts.hfov {
                Axis::Horizontal
            } else {
                Axis::Vertical
            },
        },
    };
    Ok(SceneFile {
        version: 1,
        world: spec.to_string(),
        dimension,
        bounds: SceneBox { min, max },
        camera: SceneCamera {
            eye,
            yaw,
            pitch,
            lens,
            blur: blur / 100.0,
            sharp_at: opts.sharp_at,
        },
        image: SceneImage {
            width,
            height,
            bits,
        },
        render: SceneRender {
            mode,
            samples: opts.samples.unwrap_or(1),
            seed: opts.seed.unwrap_or(0),
            depth: opts.depth.unwrap_or(5),
            sun,
            exposure: opts.exposure.unwrap_or(0.0),
            tone,
            aimed_rays: !opts.no_aim,
            fog,
            sunbeams: 0.0,
            clouds: true,
            clouds_above: false,
            cloud_height: project::CLOUD_BASE,
        },
        biome: opts.biome.clone(),
        views: Vec::new(),
    })
}

/// The scene seen from the view that `--view` names, by its name or else its number from 1.
fn scene_of_view(scene: &SceneFile, wanted: &str) -> Result<SceneFile, String> {
    let by_name = scene.views.iter().position(|v| v.name == wanted);
    let by_number = || wanted.parse::<usize>().ok()?.checked_sub(1);
    by_name
        .or_else(by_number)
        .and_then(|n| scene.view_scene(n))
        .ok_or_else(|| {
            format!(
                "the scene file has no view {wanted}: it has {} views",
                scene.views.len()
            )
        })
}

/// Builds the text printed by `lumlith render` and writes the image.
///
/// Without a world, the view comes from the `--scene` file.
fn render_command(spec: Option<&str>, opts: &Options) -> Result<String, String> {
    let mut view = match (spec, &opts.scene) {
        (Some(spec), _) => scene_from_options(spec, opts)?,
        (None, Some(file)) => SceneFile::load(file).map_err(error_text)?,
        (None, None) => return Err("render needs a world or --scene".to_string()),
    };
    if let Some(wanted) = &opts.view {
        if opts.scene.is_none() || spec.is_some() {
            return Err("--view needs --scene".to_string());
        }
        view = scene_of_view(&view, wanted)?;
    }
    // A saved scene keeps it.
    view.render.clouds &= !opts.no_clouds;
    view.render.clouds_above |= opts.clouds_above;
    if let Some(sunbeams) = opts.sunbeams {
        view.render.sunbeams = sunbeams / 100.0;
        view.validate().map_err(error_text)?;
    }
    if let Some(height) = opts.cloud_height {
        view.render.cloud_height = height;
        view.validate().map_err(error_text)?;
    }
    let camera = view.camera();
    camera.validate()?;
    // A scene with the look Fancy, too, is drawn so without being asked.
    let quick_asked = opts.mode.as_deref() == Some("quick");
    if opts.mode.as_deref() == Some("fancy")
        || (view.render.mode == SceneMode::Fancy && !quick_asked)
    {
        return fancy::fancy_command(&view, opts);
    }
    if opts.game_brightness.is_some() || opts.fancy_params.is_some() || opts.facts.is_some() {
        return Err("--game-brightness, --fancy-params and --facts need --mode fancy".to_string());
    }
    // As `--mode fancy` does, this takes a scene file of any look.
    if opts.mode.as_deref() == Some("vibrant") {
        view.render.mode = SceneMode::Vibrant;
    }
    // A scene with the look Preview is drawn in quick light without being asked.
    if quick_asked || view.render.mode == SceneMode::Preview {
        return quick_command(&view, opts);
    }
    let settings = view.settings(opts.threads);
    let vibrant = view.render.mode == SceneMode::Vibrant;
    let path_mode = vibrant || view.render.mode == SceneMode::Path;
    let aimed = view.render.aimed_rays;
    let bits = view.image.bits;
    // With a scene file, a failing value of the file is named by its field, not by an option.
    let from_file = opts.scene.is_some();
    if settings.samples == 0 || settings.threads == Some(0) {
        return Err(if from_file {
            // A loaded file has at least one sample.
            "--threads must be at least 1".to_string()
        } else {
            "--samples and --threads must be at least 1".to_string()
        });
    }
    if opts.compare && !opts.gpu {
        return Err("--compare needs --gpu".to_string());
    }
    if opts.adapter.is_some() && !opts.gpu {
        return Err("--adapter needs --gpu for render".to_string());
    }
    if (opts.no_aim || opts.reference.is_some()) && !path_mode {
        return Err(if from_file {
            "--reference needs a path render: the scene file has advanced.mode albedo".to_string()
        } else {
            "--no-aim and --reference need --mode path".to_string()
        });
    }
    if opts.gpu && !path_mode {
        if settings.samples != 1 {
            return Err(if from_file {
                format!(
                    "--gpu draws albedo with one sample: the scene file has output.samples {}",
                    settings.samples
                )
            } else {
                "--gpu draws only --samples 1 in --mode albedo".to_string()
            });
        }
        if bits != 8 || opts.exr.is_some() {
            return Err(if !from_file {
                "--gpu writes an 8-bit PNG only in --mode albedo (no --bits 16 or --exr)"
                    .to_string()
            } else if bits != 8 {
                format!(
                    "--gpu writes albedo as an 8-bit PNG: the scene file has advanced.bits {bits}"
                )
            } else {
                "--exr with --gpu needs a path render: the scene file has advanced.mode albedo"
                    .to_string()
            });
        }
    }
    // The CPU tracer and the bench cases know path tracing only.
    if vibrant && (opts.compare || opts.bench.is_some()) {
        return Err("--mode vibrant takes no --compare or --bench".to_string());
    }
    if opts.clean && opts.no_clean {
        return Err("--clean and --no-clean cannot both be given".to_string());
    }
    if opts.clean && !(path_mode && opts.gpu) {
        return Err("--clean needs --mode path and --gpu".to_string());
    }
    // A scene file's picture has its noise taken out unless told not to; only a GPU has the
    // filter.
    let wants_clean = path_mode && !opts.no_clean && (opts.clean || from_file);
    if let Some(what) = opts.bench.as_deref() {
        if !["counts", "times", "variants", "session"].contains(&what) {
            return Err("--bench must be counts, times, variants or session".to_string());
        }
        if !path_mode || !opts.gpu {
            return Err(if !from_file {
                "--bench needs --mode path and --gpu".to_string()
            } else if !path_mode {
                "--bench needs a path render: the scene file has advanced.mode albedo".to_string()
            } else {
                "--bench needs --gpu".to_string()
            });
        }
    }
    let bbox = view.render_box().map_err(error_text)?;
    // The world says which edition's files draw it.
    let opened = folders(opts).open_world(&view.world).map_err(|e| {
        let of_file = from_file && matches!(e, project::Error::NotAWorld(_));
        let text = error_text(e);
        if of_file {
            format!("the scene file's world: {text}")
        } else {
            text
        }
    })?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome = view.biome.as_deref().unwrap_or("plains");
    let biome_tints = packs.load_tints().map_err(error_text)?;
    let tint_colours = biome_tints.colours(biome).map_err(|e| {
        if from_file {
            format!("the scene file's biome: {e}")
        } else {
            e
        }
    })?;
    if let Some(file) = &opts.save_scene {
        view.save(file).map_err(error_text)?;
    }

    let state = JobState::default();
    // Without a biome each column takes its tint from the world's own biomes.
    let loaded = LoadedScene::load(
        &opened,
        &packs,
        &biome_tints,
        tint_colours,
        view.biome.is_none(),
        bbox,
        &state,
    )
    .map_err(error_text)?
    .ok_or("the render was cancelled")?;
    if let Some(what) = opts.bench.as_deref() {
        return bench::bench_command(what, &loaded, &view, opts);
    }
    let camera = loaded.camera(&view);
    let job = RenderJob {
        camera,
        settings,
        mode: loaded.mode(&view),
        device: if opts.gpu {
            Device::Gpu {
                adapter: opts.adapter.clone(),
            }
        } else {
            Device::Cpu
        },
        aimed,
        clean: wants_clean && opts.gpu,
        outputs: Outputs {
            png: opts
                .out
                .clone()
                .unwrap_or_else(|| PathBuf::from("out/render.png")),
            depth: view.png_depth(),
            exr: opts.exr.clone(),
        },
        pace: Default::default(),
    };
    let result = job
        .run(&loaded, &state)
        .map_err(error_text)?
        .ok_or("the render was cancelled")?;

    let head = scene_lines(biome, &loaded, result.emitter_cells);
    let out_path = &job.outputs.png;
    let mut reference_line = String::new();
    let cleaned = result.cleaned.as_ref();
    if let Some(file) = &opts.reference {
        let linear = cleaned
            .map(|(light, _)| light.as_slice())
            .or(result.linear.as_deref())
            .unwrap_or_default();
        let rms = compare::rms_vs_reference(file, camera.width, camera.height, linear)?;
        reference_line = format!("rms_vs_reference {rms:.6}\n");
    }
    // The lines that go directly before the `out` line.
    let scene_line = opts
        .save_scene
        .as_ref()
        .map_or(String::new(), |f| format!("scene_file  {}\n", f.display()));
    let clean_lines = cleaned.map_or(String::new(), |(light, times)| {
        let mean = |light: &[f32]| {
            let lum = light.as_chunks::<3>().0.iter().map(|c| {
                let c = c.map(f64::from);
                0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
            });
            lum.sum::<f64>() / (light.len() / 3).max(1) as f64
        };
        format!(
            "mean_light {:.5} cleaned {:.5}\nguides_ms {:.1}\nfilter_ms {:.1}\n",
            mean(result.linear.as_deref().unwrap_or_default()),
            mean(light),
            times.guides_ms,
            times.filter_ms
        )
    });
    let before_out = format!("{clean_lines}{reference_line}{scene_line}");
    let body = match &result.gpu {
        None => cpu_lines(&result, &before_out, out_path),
        Some(gpu) if path_mode => gpu_path_lines(&result, gpu, &before_out, out_path),
        Some(gpu) => gpu_albedo_lines(&result, gpu, &before_out, out_path),
    };
    let mut text = format!("{head}{body}");
    if opts.compare {
        // The CPU side has the same aimed rays setting as the job.
        let mut tracer = loaded.tracer();
        if !aimed {
            tracer.set_aimed_rays(false);
        }
        text.push_str(&if path_mode {
            compare::path_text(&tracer, &job, &loaded.path_settings(&view), &result)?
        } else {
            compare::albedo_text(&tracer, &job, &result)?
        });
    }
    Ok(text)
}

/// Fails unless `rays` rays per pixel of quick light can be asked for by `option`.
fn check_rays(option: &str, rays: u32) -> Result<(), String> {
    if !(1..=gpu::QUICK_RAYS).contains(&rays) {
        return Err(format!("{option} must be 1 to {}", gpu::QUICK_RAYS));
    }
    Ok(())
}

/// `render --mode quick`: the view in quick light, on the GPU only.
fn quick_command(view: &SceneFile, opts: &Options) -> Result<String, String> {
    if !opts.gpu {
        return Err("quick light is drawn only on the GPU: the CPU cannot, add --gpu".to_string());
    }
    if opts.compare || opts.bench.is_some() || opts.reference.is_some() || opts.clean {
        return Err("quick light takes no --compare, --bench, --clean or --reference".to_string());
    }
    let bbox = view.render_box().map_err(error_text)?;
    let opened = folders(opts).open_world(&view.world).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome_tints = packs.load_tints().map_err(error_text)?;
    let tints = biome_tints.colours(view.biome.as_deref().unwrap_or("plains"))?;
    if let Some(file) = &opts.save_scene {
        view.save(file).map_err(error_text)?;
    }
    let loaded = LoadedScene::load(
        &opened,
        &packs,
        &biome_tints,
        tints,
        view.biome.is_none(),
        bbox,
        &JobState::default(),
    )
    .map_err(error_text)?
    .ok_or("the render was cancelled")?;
    let device = gpu::Gpu::open(opts.adapter.as_deref())?;
    let scene = gpu::GpuScene::new(&device, &loaded.tracer().pack()?)?;
    let camera = loaded.camera(view);
    let params = gpu::CameraParams::new(&camera, scene.box_min());
    // A scene file's samples are those of path tracing: they do not count here.
    let most = gpu::quick_rays(&params);
    let rays = opts.samples.unwrap_or(most);
    if !(1..=most).contains(&rays) {
        return Err(format!("--samples must be 1 to {most}"));
    }
    let mut path = loaded.path_settings(view);
    // Quick light has no mood of its own, whatever the scene file's look.
    path.vibrant = false;
    let size = [camera.width, camera.height];
    let mut image = gpu::ViewImage::new(&scene, size)?;
    // The three ways a window draws this view, to compare: the fastest of five, after a first
    // draw that builds the shader.
    let mut session = gpu::PathSession::new(&scene, &params, &path, view.render.seed)?;
    let (mut albedo, mut quick, mut sample) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
    for i in 0..6 {
        let a = image.draw_albedo(&scene, &params)?;
        let q = image.draw_quick(&scene, &params, &path)?;
        let s = session.add(camera.height, 1)?.seconds;
        if i > 0 {
            (albedo, quick, sample) = (albedo.min(a), quick.min(q), sample.min(s));
        }
    }
    // Timed with the shader built.
    let started = Instant::now();
    let sums = gpu::render_quick_linear(&scene, &params, &path, rays, &JobState::default())?
        .ok_or("the render was cancelled")?;
    let took = started.elapsed().as_secs_f64();
    let (width, height) = (camera.width, camera.height);
    let finished = trace::finish_path(width, height, &sums, rays, &path)?;
    let rgb = &finished.image.rgb;
    let checksum = fnv(0xcbf2_9ce4_8422_2325, rgb);
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out/render.png"));
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    match view.png_depth() {
        PngDepth::Eight => trace::write_png(&out, &finished.image),
        PngDepth::Sixteen => trace::write_png16(&out, width, height, &finished.rgb16),
    }?;
    if camera.panorama {
        trace::mark_panorama(&out)?;
    }
    if let Some(file) = &opts.exr {
        trace::write_exr(file, width, height, &finished.linear)?;
    }
    let scene_line = opts
        .save_scene
        .as_ref()
        .map_or(String::new(), |f| format!("scene_file  {}\n", f.display()));
    Ok(format!(
        "size  {width}x{height}
draw_albedo_ms {:.2}
draw_quick_ms {:.2}
draw_one_sample_ms {:.2}
rays {rays}  time_ms {:.2}
checksum {checksum:016x}
{scene_line}out  {}
",
        albedo * 1000.0,
        quick * 1000.0,
        sample * 1000.0,
        took * 1000.0,
        out.display()
    ))
}

/// The `render` lines about the loaded scene.
fn scene_lines(biome: &str, loaded: &LoadedScene, emitter_cells: u64) -> String {
    let hex = |c: [u8; 3]| tints::hex(c);
    let (tint_colours, stats, packed) = (loaded.tint_colours(), loaded.stats(), loaded.atlas());
    format!(
        "biome  {biome}  grass {} foliage {} birch {} evergreen {} dry {} water {}{}
scene  non_air_cells {}  bricks_stored {}  fallback_cells {}  build_ms {:.1}
emitter_cells  {emitter_cells}
details  drawn {}  left_out {}
atlas  {} x {}  images {}  missing {}
",
        hex(tint_colours.grass),
        hex(tint_colours.foliage),
        hex(tint_colours.birch),
        hex(tint_colours.evergreen),
        hex(tint_colours.dry_foliage),
        hex(tint_colours.water),
        loaded.column_biomes().map_or(String::new(), |n| format!(
            "
column_biomes  {n}"
        )),
        stats.non_air_cells,
        stats.bricks_stored,
        stats.fallback_cells,
        stats.build_time.as_secs_f64() * 1000.0,
        loaded.details().drawn,
        loaded.details().left_out,
        packed.atlas.width,
        packed.atlas.height,
        packed.atlas.ids.len(),
        packed.missing.len(),
    )
}

/// The `render` lines of a CPU render.
fn cpu_lines(r: &RenderResult, before_out: &str, path: &Path) -> String {
    format!(
        "size  {}x{}
samples  {}
render_ms  {:.1}
samples_per_second  {:.0}
magenta_pixels  {}
see_through_pixels {}
clipped_pixels  {}
checksum {:016x}
{before_out}out  {}
",
        r.image.width,
        r.image.height,
        r.samples,
        r.render_time.as_secs_f64() * 1000.0,
        r.samples_per_second,
        r.magenta_pixels.unwrap_or_default(),
        r.see_through_pixels,
        r.clipped_pixels,
        r.checksum,
        path.display(),
    )
}

/// The `render` lines of a GPU albedo render.
fn gpu_albedo_lines(r: &RenderResult, gpu: &GpuStats, before_out: &str, path: &Path) -> String {
    format!(
        "gpu_adapter  {}
size  {}x{}
pack_ms  {:.1}
gpu_upload_ms  {:.1}
gpu_pipeline_ms  {:.1}
gpu_render_ms  {:.1}
gpu_see_through_pixels  {}
checksum {:016x}
{before_out}out  {}
",
        gpu.adapter,
        r.image.width,
        r.image.height,
        gpu.pack_ms,
        gpu.upload_ms,
        gpu.pipeline_ms,
        gpu.render_ms,
        r.see_through_pixels,
        r.checksum,
        path.display()
    )
}

/// The `render` lines of a GPU path render.
fn gpu_path_lines(r: &RenderResult, gpu: &GpuStats, before_out: &str, path: &Path) -> String {
    format!(
        "gpu_adapter  {}
size  {}x{}
samples  {}
pack_ms  {:.1}
gpu_upload_ms  {:.1}
gpu_pipeline_ms  {:.1}
gpu_render_ms  {:.1}
samples_per_second  {:.0}
batches  {}
magenta_pixels  {}
see_through_pixels  {}
clipped_pixels  {}
checksum {:016x}
{before_out}out  {}
",
        gpu.adapter,
        r.image.width,
        r.image.height,
        r.samples,
        gpu.pack_ms,
        gpu.upload_ms,
        gpu.pipeline_ms,
        gpu.render_ms,
        r.samples_per_second,
        gpu.batches,
        r.magenta_pixels.unwrap_or_default(),
        r.see_through_pixels,
        r.clipped_pixels,
        r.checksum,
        path.display()
    )
}

/// Builds the text printed by `lumlith gpu-test`: the GPU smoke image against the CPU one.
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

/// Builds the text printed by `lumlith icons`: one top-down icon per model of the box.
fn icons_command(spec: &str, opts: &Options) -> Result<String, String> {
    let (dim, min, max) = opts.bbox.ok_or("icons needs --box")?;
    let bbox = RenderBox::new(dim, min, max).map_err(|e| e.to_string())?;
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let stack = packs.bedrock().ok_or(ONLY_BEDROCK)?;
    let biome = opts.biome.as_deref().unwrap_or("plains");
    let tint_colours = packs.load_tints().map_err(error_text)?.colours(biome)?;
    let source = opened.source();
    let mut registry = Registry::new();
    let mut cells = BedrockCells::centred(stack, &mut registry);
    let (scene, _) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;
    let keys = atlas::model_image_keys(&registry);
    let packed = atlas::build_atlas(stack, &keys);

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
            blur: 0.0,
            sharp: f64::INFINITY,
            panorama: false,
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

/// Builds the text printed by `lumlith columns`.
fn columns_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let tint_colours = packs.load_tints().map_err(error_text)?.colours("plains")?;
    let source = opened.source();
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    if let Some(what) = opts.bench.as_deref() {
        if what != "cuts" {
            return Err("--bench of columns must be cuts".to_string());
        }
        let biome_tints = packs.load_tints().map_err(error_text)?;
        let biomes = opened.biomes();
        let biomes = biomes.as_ref().map(|b| b as &dyn BiomeSource);
        let kept = map::with_threads(opts.threads, || {
            cutbench::run(source, opened.bedrock(), &packs, &biome_tints, biomes, dim)
        })??;
        let tiles = cuttiles::run(&opened, &packs, &biome_tints, dim, opts.threads)?;
        return Ok(kept + &tiles);
    }
    let request = columns::Request {
        dim,
        region: opts.region,
        probes: opts.column_probes.clone(),
        start: scan_start(dim, opts.top),
        threads: opts.threads,
    };
    let biomes = opened.biomes();
    columns::run(
        source,
        &packs,
        tint_colours,
        biomes.as_ref().map(|b| b as &dyn BiomeSource),
        &request,
    )
}

/// Builds the text printed by `lumlith map`.
fn map_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome_tints = packs.load_tints().map_err(error_text)?;
    // Without --biome each column takes its tint from the world's own biomes.
    let tint_colours = biome_tints.colours(opts.biome.as_deref().unwrap_or("plains"))?;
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
        let default = MapShade::default();
        let (az, alt) = (
            opts.sun_azimuth.unwrap_or(default.azimuth),
            opts.sun_altitude.unwrap_or(default.altitude),
        );
        if !(alt > 0.0 && alt <= 90.0) {
            return Err("--sun-altitude must be above 0 and at most 90".to_string());
        }
        if opts.no_water_depth && opts.water_depth.is_some() {
            return Err("--water-depth and --no-water-depth do not go together".to_string());
        }
        let water_depth = if opts.no_water_depth {
            0.0
        } else {
            opts.water_depth.unwrap_or(default.water_depth)
        };
        if !(0.0..=1.0).contains(&water_depth) {
            return Err("--water-depth must be from 0 to 1".to_string());
        }
        Some(MapShade {
            azimuth: az,
            altitude: alt,
            water_depth,
        })
    } else if opts.no_water_depth
        || opts.water_depth.is_some()
        || opts.sun_azimuth.is_some()
        || opts.sun_altitude.is_some()
    {
        return Err(
            "--sun-azimuth, --sun-altitude, --water-depth and --no-water-depth need --shade"
                .to_string(),
        );
    } else {
        None
    };
    if opts.biome_colours && (opts.shade || opts.pixels_per_block.is_some_and(|p| p > 1)) {
        return Err("--biome-colours goes with neither --shade nor --pixels-per-block".to_string());
    }
    if opts.tiles {
        if !opts.gpu {
            return Err("--tiles needs --gpu".to_string());
        }
        if opts.compare || opts.biome_colours {
            return Err("--tiles goes with neither --compare nor --biome-colours".to_string());
        }
    }
    let device = if opts.gpu {
        if opts.biome_colours {
            return Err("map --gpu does not draw --biome-colours".to_string());
        }
        Device::Gpu {
            adapter: opts.adapter.clone(),
        }
    } else if opts.compare || opts.adapter.is_some() {
        return Err("--compare and --adapter need --gpu for map".to_string());
    } else {
        Device::Cpu
    };
    let job = MapJob {
        dim,
        device,
        start: scan_start(dim, opts.top),
        area: opts.area,
        shade,
        biome_colours: opts.biome_colours,
        empty: opts.empty.unwrap_or_default(),
        blocks_per_pixel: opts.blocks_per_pixel.unwrap_or(1),
        pixels_per_block: opts.pixels_per_block.unwrap_or(1),
        column_tints: opts.biome.is_none(),
        tint_colours,
        cache_dir,
        threads: opts.threads,
    };
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("out/map-{name}-{}.png", dimension_name(dim))));
    if opts.tiles {
        let adapter = opts.adapter.as_deref();
        maptiles::run(&opened, &packs, &biome_tints, &job, adapter, &out)
    } else {
        flatmap::run(&opened, &packs, &biome_tints, &job, opts.compare, &out)
    }
}

/// Builds the text printed by `lumlith map-check`.
fn map_check_command(spec: &str, opts: &Options) -> Result<String, String> {
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome_tints = packs.load_tints().map_err(error_text)?;
    // Without --biome each column takes its tint from the world's own biomes.
    let tint_colours = biome_tints.colours(opts.biome.as_deref().unwrap_or("plains"))?;
    let view = opened.view_source(&packs);
    let source: &dyn WorldSource = &*view;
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
    let biomes = opened.biomes();
    let column = match &biomes {
        Some(biomes) if opts.biome.is_none() => Some(mapcheck::ColumnTintSource {
            world: opened.source(),
            biomes,
            biome_tints: &biome_tints,
        }),
        _ => None,
    };
    mapcheck::run(
        source,
        &packs,
        tint_colours,
        (biomes.as_ref().map(|b| b as &dyn BiomeSource), column),
        &request,
    )
}

/// `--margin` in blocks, rounded up so that bricks stay in step with the regions.
fn iso_margin(opts: &Options) -> Result<i32, String> {
    let margin = opts.margin.unwrap_or(32);
    if margin > 512 {
        return Err("--margin is at most 512".to_string());
    }
    Ok(margin.next_multiple_of(8) as i32)
}

/// The direction of a `--side` yaw.
fn iso_side(yaw: f64) -> Result<iso::Direction, String> {
    iso::Direction::of_yaw(yaw).ok_or_else(|| "--side must be 45, 135, 225 or 315".to_string())
}

fn iso_scan_command(spec: &str, opts: &Options) -> Result<String, String> {
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let margin = iso_margin(opts)?;
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biomes = opened.biomes();
    let view = opened.view_source(&packs);
    let side = opts.side.map(iso_side).transpose()?;
    if side.is_some() && opts.cache_dir.is_some() {
        return Err(
            "a region of one side has no file: leave out --side or --cache-dir".to_string(),
        );
    }
    let job = isoscan::Job {
        source: &*view,
        packs: &packs,
        biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
        dim: opts.dim.unwrap_or(Dimension::Overworld),
        cut: opts.top,
        margin,
        threads: opts.threads,
        side,
    };
    isoscan::run(&job, opts.area, opts.cache_dir.clone())
}

fn iso_check_command(spec: &str, opts: &Options) -> Result<String, String> {
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let pixels_per_block = opts.pixels_per_block.unwrap_or(1);
    if ![1, 2, 4, 8, 16, 32, 64, 128, 256].contains(&pixels_per_block) {
        return Err("--pixels-per-block must be 1, 2, 4, 8, 16, 32, 64, 128 or 256".to_string());
    }
    let request = isocheck::Request {
        dim: opts.dim.unwrap_or(Dimension::Overworld),
        area: opts.area.ok_or("iso-check needs --area")?,
        margin: iso_margin(opts)?,
        pixels_per_block,
        gpu: opts.gpu,
        out: opts.out.clone(),
        threads: opts.threads,
        top: opts.top,
        side: match opts.side {
            Some(_) if opts.from_cache || opts.gpu_regions => {
                return Err("--side of iso-check does not go with region files".to_string());
            }
            Some(yaw) => iso_side(yaw).map(|_| Some(yaw))?,
            None => None,
        },
        cache_dir: match (opts.from_cache || opts.gpu_regions, &opts.cache_dir) {
            (true, Some(dir)) => Some(dir.clone()),
            (false, None) => None,
            _ => return Err("--from-cache and --cache-dir go together".to_string()),
        },
    };
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome_tints = packs.load_tints().map_err(error_text)?;
    if opts.gpu_regions {
        isoregions::run(&opened, &packs, &biome_tints, &request)
    } else {
        isocheck::run(&opened, &packs, &biome_tints, &request)
    }
}

fn iso_command(spec: &str, opts: &Options) -> Result<String, String> {
    if opts.threads == Some(0) {
        return Err("--threads must be at least 1".to_string());
    }
    let yaw = opts.yaw.ok_or("iso needs --yaw")?;
    if !isocheck::YAWS.contains(&yaw) {
        return Err("--yaw must be 45, 135, 225 or 315".to_string());
    }
    let closest = if opts.pixels_per_block.is_some() {
        256
    } else {
        16
    };
    let n = opts.pixels_per_block.or(opts.blocks_per_pixel);
    let n = n.filter(|n| n.is_power_of_two() && *n <= closest);
    let n = n.ok_or(
        "the pixels per block must be 1, 2, 4, 8, 16, 32, 64, 128 or 256, \
         or the blocks per pixel 1, 2, 4, 8 or 16",
    )? as f64;
    let pixels_per_block = if opts.pixels_per_block.is_some() {
        n
    } else {
        1.0 / n
    };
    let framing = match (opts.area, opts.centre, opts.size) {
        (Some([x0, z0, x1, z1]), _, _) if x1 > x0 && z1 > z0 => {
            isodraw::Framing::Area([x0, z0, x1, z1])
        }
        (None, Some([x, z]), Some((width, height))) if width > 0 && height > 0 => {
            isodraw::Framing::Centre {
                x,
                z,
                width,
                height,
            }
        }
        _ if opts.whole => isodraw::Framing::Area([0; 4]),
        _ => return Err("the area or size is empty".to_string()),
    };
    if opts.flat && opts.samples.unwrap_or(0) > 0 {
        return Err("--flat takes no samples".to_string());
    }
    // Quick light: asked for, flat, or what tiles without samples are drawn in.
    // The game's own light is one of the tiles' lights; flat light goes before it.
    let fancy = opts.fancy && !opts.flat;
    let tiles = opts.tiles || opts.whole || fancy || opts.vibrant;
    if fancy && opts.iso_tiles.compare {
        return Err("--compare does not draw the game's own light".to_string());
    }
    let quick_light = opts.quick || opts.flat || (tiles && opts.samples.unwrap_or(0) == 0);
    if opts.rays.is_some() && !quick_light {
        return Err("--rays goes with quick light".to_string());
    }
    let rays = opts.rays.unwrap_or(gpu::QUICK_RAYS);
    check_rays("--rays", rays)?;
    let request = isodraw::Request {
        rays,
        dim: opts.dim.unwrap_or(Dimension::Overworld),
        framing,
        yaw,
        pixels_per_block,
        samples: opts.samples.unwrap_or(0),
        quick: opts.quick,
        flat: opts.flat,
        sun_turn: opts.sun_turn.unwrap_or(0) % 360,
        time: opts.time.unwrap_or(6000.0),
        margin: iso_margin(opts)?,
        cache_dir: opts.cache_dir.clone(),
        out: opts.out.clone().ok_or("iso needs --out")?,
        threads: opts.threads,
    };
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome_tints = packs.load_tints().map_err(error_text)?;
    let t = opts.iso_tiles;
    if opts.whole && (t.pan.is_some() || t.ceiling.is_some() || t.compare || opts.rays.is_some()) {
        return Err("--whole takes no --pan, --compare, --ceiling or --rays".to_string());
    }
    if tiles {
        let tiled = isotiles::Tiled {
            fancy,
            vibrant: opts.vibrant,
            top: opts.top,
            ..opts.iso_tiles
        };
        // The check draws from a scene without a ceiling.
        if tiled.ceiling.is_some() && tiled.compare {
            return Err("--ceiling does not go with --compare".to_string());
        }
        if opts.whole {
            return isowhole::run(&opened, &packs, &biome_tints, &request, tiled);
        }
        isotiles::run(&opened, &packs, &biome_tints, &request, tiled)
    } else {
        let tiles_only =
            t.budget_mb.is_some() || t.pan.is_some() || t.ceiling.is_some() || t.no_clean;
        if tiles_only || t.compare || opts.top.is_some() {
            return Err(
                "--budget, --pan, --compare, --no-clean, --top and --ceiling of iso need --tiles"
                    .to_string(),
            );
        }
        isodraw::run(&opened, &packs, &biome_tints, &request)
    }
}

/// Builds the text printed by `lumlith scene`.
fn scene_command(spec: &str, opts: &Options) -> Result<String, String> {
    let (dim, min, max) = opts.bbox.ok_or("scene needs --box")?;
    let bbox = RenderBox::new(dim, min, max).map_err(|e| e.to_string())?;
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let source = opened.source();

    let mut registry = Registry::new();
    let mut cells = packs.cells(&mut registry);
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
    out.push_str(&emitter_table(&scene, cells.registry(), packs.edition()));
    for &p in &opts.probes {
        out.push_str(&probe_text(source, &scene, &mut cells, p)?);
    }
    if opts.words {
        out.push_str(&words_text(&scene, cells.registry(), &packs, &opened)?);
    }
    Ok(out)
}

/// The `--words` lines of `lumlith scene`: the tracer's tables packed as words, checked against
/// the tracer's own data.
fn words_text(
    scene: &Scene,
    registry: &Registry,
    packs: &Packs,
    opened: &OpenWorld,
) -> Result<String, String> {
    let biome_tints = packs.load_tints().map_err(error_text)?;
    let tint_colours = biome_tints.colours("plains")?;
    let keys = atlas::model_image_keys(registry);
    let packed_atlas = packs.atlas(&keys);
    let mut tracer = Tracer::new(scene, registry, &packed_atlas.atlas, &tint_colours);
    // As in a render, each column takes its tint from the world's own biomes.
    if let Some(biomes) = opened.biomes() {
        let (grid, _) =
            project::column_tints(opened.source(), &biomes, scene, &biome_tints, &tint_colours)?;
        tracer = tracer.with_column_tints(grid);
    }
    let started = Instant::now();
    let reach_bytes = tracer.reach_list_bytes();
    let reach_ms = started.elapsed().as_secs_f64() * 1000.0;
    let reach = tracer.reach_list_stats();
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
reach_lists_ms  {reach_ms:.1}
reach_lists_bytes  {reach_bytes}
reach_lists  {}  full {}  dropped_light {:.2}%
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
        reach.lists,
        reach.full,
        reach.dropped * 100.0,
        packed.checksum(),
    ))
}

/// The emitters of a scene: the number of cells whose model gives light, then per light level
/// (highest first) and per block name the cells, sorted by level and name.
fn emitter_table(scene: &Scene, registry: &Registry, edition: Edition) -> String {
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
            let level = match edition {
                Edition::Bedrock => bedrock::light::light_level(state),
                Edition::Java => java::light::level(state),
            };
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
    cells: &mut Cells<'_>,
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
        ctx = rules.context(p, l0, l1, &lookup);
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

/// Builds the text printed by `lumlith packs`.
fn packs_command(opts: &Options) -> Result<String, String> {
    let packs = folders(opts).open_packs().map_err(error_text)?;
    let stack = packs.bedrock().ok_or(ONLY_BEDROCK)?;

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
        out.push_str(&dump_texture(stack, texture)?);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_errors_name_their_option() {
        use project::Error;
        for (e, text) in [
            (
                Error::NoWorldsFolder,
                "no game worlds folder found; use --worlds-dir <dir>",
            ),
            (
                Error::NoPacksFolder,
                "no game resource packs folder found; use --packs-dir <dir>",
            ),
            (
                Error::NoSnapshotFolder,
                "no snapshot folder available; use --snapshot-dir <dir>",
            ),
        ] {
            assert_eq!(error_text(e), text);
        }
    }
}
