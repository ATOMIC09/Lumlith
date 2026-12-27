//! Runs the built `lumlith` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lumlith"))
        .args(args)
        .output()
        .expect("run lumlith")
}

fn assert_fails_silently(args: &[&str]) {
    let out = run(args);
    assert_eq!(out.status.code(), Some(1), "args {args:?}");
    assert!(out.stdout.is_empty(), "args {args:?}");
    assert!(!out.stderr.is_empty(), "args {args:?}");
}

#[test]
fn info_demo() {
    let out = run(&["info", "synthetic:demo"]);
    assert_eq!(out.status.code(), Some(0));
    let expected = "\
world  synthetic:demo
overworld  16 chunks  x -2..=1  z -2..=1  y -64..320
nether  4 chunks  x 0..=1  z 0..=1  y 0..128
end  1 chunk  x 0..=0  z 0..=0  y 0..256
total  21 chunks
";
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn help_exits_zero() {
    for arg in ["help", "--help", "-h"] {
        let out = run(&[arg]);
        assert_eq!(out.status.code(), Some(0), "arg {arg}");
        assert_eq!(String::from_utf8(out.stdout).unwrap(), USAGE);
    }
}

#[test]
fn bad_invocations_exit_one() {
    assert_fails_silently(&[]);
    assert_fails_silently(&["info"]);
    assert_fails_silently(&["info", "nope"]);
    assert_fails_silently(&["frobnicate"]);
    assert_fails_silently(&["info", "synthetic:demo", "extra"]);
    assert_fails_silently(&["info", "synthetic:demo", "--bogus"]);
    assert_fails_silently(&["info", "synthetic:demo", "--worlds-dir"]);
    assert_fails_silently(&["worlds", "--bogus"]);
    assert_fails_silently(&["worlds", "--snapshot-dir", "x"]);
    assert_fails_silently(&["worlds", "extra"]);
}

#[test]
fn folder_without_level_dat_is_rejected() {
    let dir = std::env::temp_dir().join(format!("lumlith-cli-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let spec = dir.to_str().unwrap().to_string();
    let out = run(&["info", &spec]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains(&format!(
            "'{spec}' is not a world folder (no level.dat with db/ or region/)"
        )),
        "stderr: {err}"
    );
}

#[test]
fn blocks_with_a_missing_world_exits_one() {
    assert_fails_silently(&["blocks", "no-such-world-folder"]);
    assert_fails_silently(&["blocks"]);
}

#[test]
fn models_with_a_missing_world_exits_one() {
    assert_fails_silently(&["models", "no-such-world-folder"]);
    assert_fails_silently(&["models"]);
    assert_fails_silently(&["models", "no-such-world-folder", "--limit", "x"]);
    assert_fails_silently(&["models", "no-such-world-folder", "--bogus"]);
}

#[test]
fn attach_with_bad_arguments_exits_one() {
    assert_fails_silently(&["attach", "no-such-world-folder"]);
    assert_fails_silently(&["attach", "no-such-world-folder", "--name", "vine"]);
    assert_fails_silently(&["attach", "--name", "vine"]);
    // One dimension at a time.
    assert_fails_silently(&["attach", "synthetic:demo", "--name", "vine", "--dim", "all"]);
    assert_fails_silently(&["attach", "synthetic:demo", "--name"]);
    // Not a Bedrock world.
    let out = run(&["attach", "synthetic:demo", "--name", "vine"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("attach needs a Bedrock world"), "{err}");
}

#[test]
fn neighbours_with_bad_arguments_exits_one() {
    assert_fails_silently(&["neighbours"]);
    assert_fails_silently(&["neighbours", "no-such-world-folder"]);
    assert_fails_silently(&["neighbours", "synthetic:demo", "--dim", "all"]);
    assert_fails_silently(&["neighbours", "synthetic:demo", "--name", "stone"]);
    assert_fails_silently(&["neighbours", "synthetic:demo", "--dim"]);
    // Not a Bedrock world.
    let out = run(&["neighbours", "synthetic:demo"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("neighbours needs a Bedrock world"), "{err}");
}

#[test]
fn neighbours_bedrock_world() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("test-blocks");
    let out = run(&["neighbours", world.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("chunks	"), "{text}");
    assert!(
        text.contains(
            "stored	none	outer_left	outer_right	inner_left	inner_right
"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "
agreement	"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "
water	"
        ),
        "{text}"
    );
    // No paths in the output.
    assert!(!text.contains(data.to_str().unwrap()), "{text}");
}

#[test]
fn attach_bedrock_world() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("test-blocks");
    let out = run(&["attach", world.to_str().unwrap(), "--name", "stone"]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.starts_with(
            "block  minecraft:stone
chunks  "
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "state	cells	up	down	north	south	east	west
"
        ),
        "{text}"
    );
}

#[test]
fn info_bedrock_world() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let world = std::path::Path::new(&data).join("test-blocks");
    let out = run(&["info", world.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.lines().any(|l| l.starts_with("total  ")), "{text}");
}

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fake_world(dir: &Path, name: Option<&str>) {
    std::fs::create_dir_all(dir.join("db")).unwrap();
    std::fs::write(dir.join("level.dat"), b"x").unwrap();
    if let Some(n) = name {
        std::fs::write(dir.join("levelname.txt"), n).unwrap();
    }
}

#[test]
fn worlds_lists_a_folder() {
    let tmp = Temp::new("worlds");
    fake_world(
        &tmp.0.join("idb"),
        Some(
            "Beta
",
        ),
    );
    fake_world(&tmp.0.join("ida"), None);
    std::fs::create_dir_all(tmp.0.join("idc")).unwrap();
    // The folder has no saves, so the machine's own Java worlds are not listed.
    let folder = tmp.0.to_str().unwrap();
    let out = run(&["worlds", "--worlds-dir", folder, "--java-dir", folder]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "ida  Bedrock  (no name)
idb  Bedrock  Beta
2 worlds
"
    );
}

#[test]
fn worlds_missing_folder_exits_one() {
    let tmp = Temp::new("worlds-missing");
    let missing = tmp.0.join("missing");
    let missing = missing.to_str().unwrap();
    assert_fails_silently(&["worlds", "--worlds-dir", missing, "--java-dir", missing]);
}

/// Copies the files of a world that the reader needs.
fn copy_world(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.join("db")).unwrap();
    for rel in ["level.dat", "levelname.txt"] {
        if from.join(rel).is_file() {
            std::fs::copy(from.join(rel), to.join(rel)).unwrap();
        }
    }
    for entry in std::fs::read_dir(from.join("db")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), to.join("db").join(entry.file_name())).unwrap();
        }
    }
}

/// The lines of `info` output that describe chunks.
fn chunk_lines(text: &str) -> Vec<&str> {
    // The report after the empty line names the folder, which differs.
    text.lines()
        .take_while(|l| !l.is_empty())
        .filter(|l| {
            !l.starts_with("world ") && !l.starts_with("name ") && !l.starts_with("source ")
        })
        .collect()
}

#[test]
fn info_reads_a_snapshot_copy_and_deletes_it() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let source = Path::new(&data).join("test-blocks");
    let tmp = Temp::new("snapshot");
    let worlds_dir = tmp.0.join("worlds");
    let snaps = tmp.0.join("snaps");
    copy_world(&source, &worlds_dir.join("fakeid"));

    let copied = run(&[
        "info",
        "fakeid",
        "--snapshot-dir",
        snaps.to_str().unwrap(),
        "--worlds-dir",
        worlds_dir.to_str().unwrap(),
    ]);
    assert_eq!(copied.status.code(), Some(0));
    let copied = String::from_utf8(copied.stdout).unwrap();
    assert!(
        copied.contains(
            "
source  snapshot copy
"
        ),
        "{copied}"
    );
    // The copy was made there and is gone with the command.
    assert_eq!(std::fs::read_dir(&snaps).unwrap().count(), 0);

    let direct = run(&["info", source.to_str().unwrap()]);
    assert_eq!(direct.status.code(), Some(0));
    let direct = String::from_utf8(direct.stdout).unwrap();
    assert!(
        direct.contains(
            "
source  in place
"
        ),
        "{direct}"
    );
    assert_eq!(chunk_lines(&copied), chunk_lines(&direct));
}

#[test]
fn census_bedrock_world() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("test-blocks");
    let tmp = Temp::new("census");
    let table = tmp.0.join("table.tsv");
    let out = run(&[
        "census",
        world.to_str().unwrap(),
        "--out",
        table.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.lines().any(|l| l.starts_with("blocks  ")), "{text}");
    let file = std::fs::read_to_string(&table).unwrap();
    assert!(file.starts_with("layer0\tlayer1\tstate\n"), "{file}");
}

#[test]
fn census_needs_a_bedrock_world() {
    let out = run(&["census", "synthetic:demo"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("census needs a Bedrock world"), "{err}");
}

#[test]
fn packs_missing_folder_exits_one() {
    let tmp = Temp::new("packs-missing");
    let missing = tmp.0.join("missing");
    assert_fails_silently(&["packs", "--packs-dir", missing.to_str().unwrap()]);
}

#[test]
fn packs_dump_unknown_texture_exits_one() {
    let tmp = Temp::new("packs-dump");
    let missing = tmp.0.join("missing");
    assert_fails_silently(&[
        "packs",
        "--packs-dir",
        missing.to_str().unwrap(),
        "--dump",
        "no_such_texture",
    ]);
}

#[test]
fn scene_words_pack_and_unpack_equal() {
    let (Some(data), Some(packs)) = (
        std::env::var_os("LUMLITH_DATA"),
        std::env::var_os("LUMLITH_PACKS"),
    ) else {
        eprintln!("LUMLITH_DATA or LUMLITH_PACKS is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("4-chunks");
    let args = [
        "scene",
        world.to_str().unwrap(),
        "--box",
        "overworld",
        "-128",
        "-64",
        "-128",
        "240",
        "-16",
        "352",
        "--packs-dir",
        packs.to_str().unwrap(),
        "--words",
    ];
    let first = run(&args);
    assert_eq!(first.status.code(), Some(0));
    let text = String::from_utf8(first.stdout).unwrap();
    // The words unpack to the tracer's own models, grid, pool, tints and emitters.
    assert!(text.contains("\nunpack_equal  true\n"), "{text}");
    assert!(text.contains("\nfits_default_limits  true\n"), "{text}");
    assert!(text.contains("\npool_pages  1\n"), "{text}");
    let checksum = |t: &str| {
        t.lines()
            .find(|l| l.starts_with("words_checksum"))
            .map(str::to_string)
    };
    // Packing twice gives the same words.
    let second = String::from_utf8(run(&args).stdout).unwrap();
    assert!(checksum(&text).is_some());
    assert_eq!(checksum(&text), checksum(&second));
}

#[test]
fn render_compares_with_a_reference_exr() {
    let (Some(data), Some(packs)) = (
        std::env::var_os("LUMLITH_DATA"),
        std::env::var_os("LUMLITH_PACKS"),
    ) else {
        eprintln!("LUMLITH_DATA or LUMLITH_PACKS is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("test-blocks5");
    let dir = std::env::temp_dir().join(format!("lumlith-ref-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exr = dir.join("ref.exr");
    let png = dir.join("out.png");
    let render = |extra: &[&str]| {
        let mut args = vec![
            "render",
            world.to_str().unwrap(),
            "--box",
            "overworld",
            "0",
            "-64",
            "296",
            "82",
            "0",
            "366",
            "--camera",
            "40.6",
            "-12",
            "331",
            "--yaw",
            "180",
            "--pitch",
            "90",
            "--fov",
            "40",
            "--size",
            "100x70",
            "--time",
            "18000",
            "--mode",
            "path",
            "--samples",
            "4",
            "--packs-dir",
            packs.to_str().unwrap(),
            "--out",
            png.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert_eq!(out.status.code(), Some(0), "{extra:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let rms = |text: &str| -> f64 {
        let line = text.lines().find(|l| l.starts_with("rms_vs_reference"));
        line.expect(text)
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    };
    render(&["--exr", exr.to_str().unwrap()]);
    // The same render against its own EXR: no difference; without aimed rays: some.
    assert_eq!(rms(&render(&["--reference", exr.to_str().unwrap()])), 0.0);
    let off = render(&["--no-aim", "--reference", exr.to_str().unwrap()]);
    assert!(rms(&off) > 0.0, "{off}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The options of a small render of the demo world.
const DEMO_VIEW: [&str; 28] = [
    "synthetic:demo",
    "--box",
    "overworld",
    "-32",
    "0",
    "-32",
    "32",
    "128",
    "32",
    "--camera",
    "0",
    "90",
    "60",
    "--yaw",
    "180",
    "--pitch",
    "30",
    "--fov",
    "70",
    "--size",
    "64x36",
    "--mode",
    "path",
    "--samples",
    "2",
    "--exposure",
    "0.3333333",
    "--no-aim",
];

#[test]
fn scene_takes_no_world_and_no_view_options() {
    let error = |extra: &[&str]| {
        let mut args = vec!["render", "--scene", "no-such.json"];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert_eq!(out.status.code(), Some(1), "{extra:?}");
        assert!(out.stdout.is_empty(), "{extra:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    assert_eq!(
        error(&["synthetic:demo"]),
        "error: give a world or --scene, not both\n"
    );
    assert_eq!(
        error(&["--samples", "4"]),
        "error: --samples cannot be used with --scene: the scene file sets it\n"
    );
    assert_eq!(
        error(&["--save-scene", "other.json"]),
        "error: --save-scene cannot be used with --scene: copy the scene file instead\n"
    );
    assert!(error(&[]).starts_with("error: no-such.json: cannot read the file: "));
}

#[test]
fn saved_scene_renders_the_same_image() {
    let Some(packs) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let tmp = Temp::new("scene");
    let text = |p: PathBuf| p.to_str().unwrap().to_string();
    let file = text(tmp.0.join("view.json"));
    let first = text(tmp.0.join("first.png"));
    let second = text(tmp.0.join("second.png"));
    let packs = text(PathBuf::from(packs));
    let mut args = vec!["render"];
    args.extend(DEMO_VIEW);
    args.extend([
        "--save-scene",
        &file,
        "--out",
        &first,
        "--packs-dir",
        &packs,
    ]);
    let out = run(&args);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let printed = String::from_utf8(out.stdout).unwrap();
    let lines = format!("\nscene_file  {file}\nout  {first}\n");
    assert!(printed.ends_with(&lines), "{printed}");
    let args = [
        "render",
        "--scene",
        &file,
        "--out",
        &second,
        "--packs-dir",
        &packs,
    ];
    let out = run(&args);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        !String::from_utf8(out.stdout)
            .unwrap()
            .contains("scene_file")
    );
    assert_eq!(
        std::fs::read(&first).unwrap(),
        std::fs::read(&second).unwrap()
    );
}

/// Writes a small albedo scene of `world` and gives its path.
fn albedo_scene(tmp: &Temp, world: &str, samples: u32, bits: u32, biome: &str) -> String {
    let path = tmp.0.join(format!("{samples}-{bits}.json"));
    let text = format!(
        r#"{{
  "format": "lumlith-scene",
  "version": 1,
  "world": "{world}",
  "dimension": "overworld",
  "box": {{ "min": [-32, 0, -32], "max": [32, 128, 32] }},
  "camera": {{ "position": [0, 90, 60], "yaw": 180, "pitch": 30, "field_of_view": 70 }},
  "time": 6000,
  "clouds": true,
  "brightness": 0,
  "fog": 0,
  "output": {{ "resolution": [64, 36], "samples": {samples} }},
  "advanced": {{ "mode": "albedo", "aimed_rays": false, "bits": {bits}, "biome": {biome} }}
}}
"#
    );
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_string()
}

/// The error text of `render --scene <file>` with `extra`; no packs are found.
fn scene_error(file: &str, packs: &str, extra: &[&str]) -> String {
    let mut args = vec!["render", "--scene", file, "--packs-dir", packs];
    args.extend_from_slice(extra);
    let out = run(&args);
    assert_eq!(out.status.code(), Some(1), "{extra:?}");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn scene_errors_name_the_field_of_the_file() {
    let tmp = Temp::new("scenefield");
    let one = albedo_scene(&tmp, "synthetic:demo", 1, 8, "null");
    let many = albedo_scene(&tmp, "synthetic:demo", 8, 8, "null");
    let deep = albedo_scene(&tmp, "synthetic:demo", 1, 16, "null");
    for (file, extra, expected) in [
        (
            &many,
            &["--gpu"][..],
            "--gpu draws albedo with one sample: the scene file has output.samples 8",
        ),
        (
            &deep,
            &["--gpu"][..],
            "--gpu writes albedo as an 8-bit PNG: the scene file has advanced.bits 16",
        ),
        (
            &one,
            &["--gpu", "--exr", "x.exr"][..],
            "--exr with --gpu needs a path render: the scene file has advanced.mode albedo",
        ),
        (
            &one,
            &["--reference", "x.exr"][..],
            "--reference needs a path render: the scene file has advanced.mode albedo",
        ),
        (
            &one,
            &["--gpu", "--bench", "counts"][..],
            "--bench needs a path render: the scene file has advanced.mode albedo",
        ),
        (
            &one,
            &["--threads", "0"][..],
            "--threads must be at least 1",
        ),
    ] {
        assert_eq!(
            scene_error(file, "no-such-dir", extra),
            format!("error: {expected}\n")
        );
    }
    // Albedo without aimed rays passes every check: it fails only at the missing packs.
    let error = scene_error(&one, "no-such-dir", &[]);
    assert!(
        error.starts_with("error: cannot read the packs folder"),
        "{error}"
    );
}

#[test]
fn scene_biome_and_world_errors_name_the_field() {
    let Some(packs) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let packs = packs.to_str().unwrap();
    let tmp = Temp::new("scenenames");
    let biome = albedo_scene(&tmp, "synthetic:demo", 1, 8, "\"nowhere\"");
    let error = scene_error(&biome, packs, &[]);
    assert!(
        error.starts_with("error: the scene file's biome: no biome named nowhere"),
        "{error}"
    );
    let world = albedo_scene(&tmp, "no-such-world", 2, 8, "null");
    assert_eq!(
        scene_error(&world, packs, &[]),
        "error: the scene file's world: 'no-such-world' is not a world folder (no level.dat with db/ or region/)\n"
    );
}

#[test]
fn a_java_world_is_described_and_refused_by_bedrock_commands() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let world = Path::new(&data).join("java-test");
    let world = world.to_str().unwrap();
    let out = run(&["info", world]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("\nversion  Java "), "{text}");
    let out = run(&["census", world]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("only for Bedrock worlds"), "{err}");
}
