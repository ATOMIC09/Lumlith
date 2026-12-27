//! `render --mode fancy`: the view in the game's own light, on the GPU only.

use std::path::PathBuf;

use project::{
    Device, JobState, LoadedScene, Mode, Outputs, RenderJob, SceneFile, SceneMode,
    brightness_stops, fancy_numbers, game_brightness,
};

use super::{Options, error_text, folders, scene_lines};

/// Fails for the options this light does not take.
fn check(opts: &Options) -> Result<(), String> {
    if !opts.gpu {
        return Err(
            "the looks Fancy and Vibrant are drawn only on a graphics card: the CPU cannot, add --gpu"
                .to_string(),
        );
    }
    if opts.compare
        || opts.bench.is_some()
        || opts.reference.is_some()
        || opts.clean
        || opts.samples.is_some()
        || opts.exposure.is_some()
    {
        return Err(
            "--mode fancy takes no --samples, --exposure, --compare, --bench, --clean or --reference"
                .to_string(),
        );
    }
    if opts.game_brightness.is_some_and(|b| b > 100) {
        return Err("--game-brightness must be 0 to 100".to_string());
    }
    Ok(())
}

/// Draws `view` in the game's own light and writes the image.
pub(crate) fn fancy_command(view: &SceneFile, opts: &Options) -> Result<String, String> {
    check(opts)?;
    let mut view = view.clone();
    view.render.mode = SceneMode::Fancy;
    // A scene holds the game's brightness as the stops of its own brightness.
    if let Some(percent) = opts.game_brightness {
        view.render.exposure = brightness_stops(percent as f32 / 100.0);
    }
    let numbers = match &opts.fancy_params {
        Some(file) => fancy_numbers(file).map_err(error_text)?,
        None => Default::default(),
    };
    let bbox = view.render_box().map_err(error_text)?;
    let opened = folders(opts).open_world(&view.world).map_err(error_text)?;
    let packs = folders(opts).packs_for(&opened).map_err(error_text)?;
    let biome = view.biome.as_deref().unwrap_or("plains");
    let biome_tints = packs.load_tints().map_err(error_text)?;
    let tints = biome_tints.colours(biome)?;
    if let Some(file) = &opts.save_scene {
        view.save(file).map_err(error_text)?;
    }
    let state = JobState::default();
    let loaded = LoadedScene::load(
        &opened,
        &packs,
        &biome_tints,
        tints,
        view.biome.is_none(),
        bbox,
        &state,
    )
    .map_err(error_text)?
    .ok_or("the render was cancelled")?;
    let brightness = game_brightness(view.render.exposure);
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out/render.png"));
    let job = RenderJob {
        camera: loaded.camera(&view),
        settings: view.settings(opts.threads),
        mode: Mode::Fancy(loaded.path_settings(&view), brightness),
        device: Device::Gpu {
            adapter: opts.adapter.clone(),
        },
        aimed: false,
        clean: false,
        outputs: Outputs {
            png: out,
            depth: view.png_depth(),
            exr: opts.exr.clone(),
        },
        pace: Default::default(),
    };
    let (result, extra) = job
        .run_fancy(&loaded, &state, numbers, opts.facts.is_some())
        .map_err(error_text)?
        .ok_or("the render was cancelled")?;
    if let (Some(file), Some(facts)) = (&opts.facts, &extra.facts) {
        let bytes: Vec<u8> = facts.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let gpu = result.gpu.as_ref().ok_or("no GPU times")?;
    let head = scene_lines(biome, &loaded, result.emitter_cells);
    let scene_line = opts
        .save_scene
        .as_ref()
        .map_or(String::new(), |f| format!("scene_file  {}\n", f.display()));
    Ok(format!(
        "{head}size  {}x{}
levels_ms  {:.1}
gpu  {}
gpu_pack_ms  {:.1}
gpu_upload_ms  {:.1}
pipeline_ms  {:.1}
render_ms  {:.1}
checksum  {:016x}
{scene_line}out  {}
",
        result.image.width,
        result.image.height,
        extra.levels_ms,
        gpu.adapter,
        gpu.pack_ms,
        gpu.upload_ms,
        gpu.pipeline_ms,
        gpu.render_ms,
        result.checksum,
        job.outputs.png.display()
    ))
}
