//! One render of the queue, from its order to its files.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use trace::Watch;

use super::so_far::Glimpses;
use super::{QueueHost, RenderOrder, Shared};
use crate::queue_files::{Parts, thumbnail};
use crate::{
    Device, Error, JobState, LoadedScene, Mode, Outputs, Pace, Picture, PngDepth, RenderFile,
    RenderJob, RenderResult, SceneFile,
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
    pub(super) file: PathBuf,
    pub(super) samples: u32,
    pub(super) picture: Picture,
    pub(super) longest_gpu_ms: Option<f64>,
}

/// Renders one order and writes its file; `None` when it was cancelled or the device is lost.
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
    if order.file != RenderFile::Png && scene.mode() == Mode::Albedo {
        return Err(Error::Other(
            "an albedo picture can only be saved as an 8-bit PNG; choose PNG".to_string(),
        ));
    }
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
    let parts = Parts::new(&order.folder, &order.stem, order.file, tag);
    let job = RenderJob {
        camera: loaded.camera(scene),
        settings: scene.settings(None),
        mode: loaded.mode(scene),
        device: Device::Open(gpu.clone()),
        aimed: scene.render.aimed_rays,
        clean: order.remove_noise,
        // Not written by the job: the file is written here, by the order's kind.
        outputs: Outputs {
            png: parts.path.clone(),
            depth: PngDepth::Eight,
            exr: None,
        },
        pace: Pace::Window,
    };
    let mut glimpses = Glimpses::new(shared, host, state, &job);
    let result = job.render(&loaded, state, &mut |so_far| glimpses.pass_end(so_far))?;
    let Some(result) = result else {
        return Ok(None);
    };
    drop(loaded);
    let marked = write(&parts.path, order.file, &result).and_then(|()| {
        if job.camera.panorama && order.file != RenderFile::Exr {
            trace::mark_panorama(&parts.path)
        } else {
            Ok(())
        }
    });
    marked.map_err(|e| {
        Error::Other(format!(
            "cannot write the picture: {e}; choose another folder"
        ))
    })?;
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
    let file = parts.place(&order.folder, &order.stem)?;
    Ok(Some(Written {
        file,
        samples: result.samples,
        picture,
        longest_gpu_ms: result.gpu.and_then(|g| g.longest_ms),
    }))
}

/// Writes the render as the kind of file asked for.
fn write(path: &Path, file: RenderFile, result: &RenderResult) -> Result<(), String> {
    let (width, height) = (result.image.width, result.image.height);
    let missing = || "the render has no such output".to_string();
    match file {
        RenderFile::Png => trace::write_png(path, &result.image),
        RenderFile::Png16 => {
            let rgb16 = result.rgb16.as_deref().ok_or_else(missing)?;
            trace::write_png16(path, width, height, rgb16)
        }
        // With the noise removed, the light without noise.
        RenderFile::Exr => {
            let cleaned = result.cleaned.as_ref().map(|(linear, _)| linear);
            let linear = cleaned.or(result.linear.as_ref()).ok_or_else(missing)?;
            trace::write_exr(path, width, height, linear)
        }
    }
}

/// Refuses an image that would not fit into one buffer of the device.
fn check_size(scene: &SceneFile, gpu: &gpu::Gpu) -> Result<(), Error> {
    let limits = gpu.device.limits();
    // Path and preview keep three sums per pixel, the game's own light four, albedo one word.
    let bytes = match scene.mode() {
        Mode::Albedo => 4,
        Mode::Path(_) | Mode::Preview(_) => 12,
        Mode::Fancy(..) => 16,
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
    let opened = match &order.world {
        Some(world) => Arc::clone(world),
        None => host.open_world(&scene.world).map_err(world_sentence)?,
    };
    let (packs, tints) = host.packs(&opened)?;
    let colours = tints
        .colours(scene.biome.as_deref().unwrap_or("plains"))
        .map_err(|e| Error::Other(format!("the scene's biome: {e}")))?;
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
