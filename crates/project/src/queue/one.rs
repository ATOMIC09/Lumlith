//! One render of the queue, from its order to its files.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use trace::Watch;

use super::{QueueHost, RenderOrder, Shared};
use crate::queue_files::{Parts, thumbnail};
use crate::{
    Device, Error, JobState, LoadedScene, Mode, Outputs, Pace, Picture, RenderJob, SceneFile, Stage,
};

/// The text with a capital first letter.
pub(super) fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// What a finished render left.
pub(super) struct Written {
    pub(super) png: PathBuf,
    pub(super) picture: Picture,
    pub(super) longest_gpu_ms: Option<f64>,
}

/// Renders one order and writes its files; `None` when it was cancelled or the device is lost.
pub(super) fn render(
    shared: &Shared,
    host: &dyn QueueHost,
    gpu: &gpu::Gpu,
    order: &RenderOrder,
    state: &JobState,
) -> Result<Option<Written>, Error> {
    let scene = &order.scene;
    scene.validate()?;
    check_size(scene, gpu)?;
    std::fs::create_dir_all(&order.folder).map_err(|e| {
        Error::Other(format!(
            "cannot make the folder {}: {e}; choose another folder",
            order.folder.display()
        ))
    })?;
    if state.cancelled() {
        return Ok(None);
    }
    let Some(loaded) = load(host, order, state)? else {
        return Ok(None);
    };
    // Not the row's number: a render given up on a lost device may still hold its files.
    static NEXT_PART: AtomicU64 = AtomicU64::new(0);
    let tag = NEXT_PART.fetch_add(1, Ordering::Relaxed);
    let parts = Parts::new(&order.folder, &order.stem, tag);
    let job = RenderJob {
        camera: scene.camera(),
        settings: scene.settings(None),
        mode: loaded.mode(scene),
        device: Device::Open(gpu.clone()),
        aimed: scene.render.aimed_rays,
        clean: order.remove_noise,
        outputs: Outputs {
            png: parts.png.clone(),
            depth: scene.png_depth(),
            exr: None,
        },
        pace: Pace::Window,
    };
    let result = job.run(&loaded, state).map_err(|e| {
        if state.stage() == Stage::Writing {
            Error::Other(format!(
                "cannot write the picture: {e}; choose another folder"
            ))
        } else {
            e
        }
    })?;
    let Some(result) = result else {
        return Ok(None);
    };
    drop(loaded);
    // A lost device may have left the image wrong.
    if host.device_lost() {
        return Ok(None);
    }
    // The last chance to cancel: from here on the files get their names.
    if shared.lock().running.as_ref().is_none_or(|r| r.cancelled) {
        return Ok(None);
    }
    let image = &result.image;
    let picture = thumbnail(image.width, image.height, &image.rgb);
    let file = order.scene_file.then_some(scene);
    let png = parts.place(&order.folder, &order.stem, file)?;
    Ok(Some(Written {
        png,
        picture,
        longest_gpu_ms: result.gpu.and_then(|g| g.longest_ms),
    }))
}

/// Refuses an image that would not fit into one buffer of the device.
fn check_size(scene: &SceneFile, gpu: &gpu::Gpu) -> Result<(), Error> {
    let limits = gpu.device.limits();
    // Path mode keeps three sums per pixel, albedo one word.
    let bytes = match scene.mode() {
        Mode::Albedo => 4,
        Mode::Path(_) => 12,
    };
    let most = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size)
        / bytes;
    let (width, height) = (scene.image.width, scene.image.height);
    if u64::from(width) * u64::from(height) > most {
        return Err(Error::Other(format!(
            "the picture of {width} x {height} is too large for this GPU; \
             make it smaller, at most {most} pixels"
        )));
    }
    Ok(())
}

/// Loads the scene from the order's world, or from one opened for only this long.
fn load(
    host: &dyn QueueHost,
    order: &RenderOrder,
    state: &JobState,
) -> Result<Option<LoadedScene>, Error> {
    let scene = &order.scene;
    let bbox = scene.render_box()?;
    let (packs, tints) = host.packs()?;
    let colours = tints
        .colours(scene.biome.as_deref().unwrap_or("plains"))
        .map_err(|e| Error::Other(format!("the scene's biome: {e}")))?;
    let opened = match &order.world {
        Some(world) => Arc::clone(world),
        None => host.open_world(&scene.world).map_err(world_sentence)?,
    };
    // Without a biome each column takes its tint from the world's own biomes.
    let world_tints = scene.biome.is_none();
    LoadedScene::load(&opened, &packs, &tints, colours, world_tints, bbox, state)
}

/// Adds what to do to the reason why a world did not open.
fn world_sentence(e: Error) -> Error {
    let advice = match e {
        Error::NotAWorld(_) => "put the world back, or open it again and add the render again",
        Error::Changed(_) | Error::InUse(_) => "close the game and add the render again",
        _ => return e,
    };
    Error::Other(format!("{e}; {advice}"))
}

/// The sentence for a render that panicked.
pub(super) fn panic_text(panic: &(dyn Any + Send)) -> String {
    let text = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no reason given");
    format!("the render stopped with an internal error: {text}")
}
