//! Reading the worlds' pictures on worker threads, into textures with mipmaps. A small picture,
//! an icon, is kept sharp, with a tiny copy of it to blur behind it.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use eframe::egui;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;

/// A picture at most this high is an icon.
const SMALL: u32 = 128;
/// The longer side of an icon's tiny copy, at most: smoothly magnified, it is a strong blur.
const TINY: u32 = 4;

/// A picture ready to draw.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// The texture.
    pub id: egui::TextureId,
    /// Width over height.
    pub aspect: f32,
    /// Its size in pixels.
    pub size: [u32; 2],
    /// The blurred copy of a small picture, which is drawn sharp over it.
    pub blurred: Option<egui::TextureId>,
    /// The time of the frame it arrived in, for the fade.
    pub since: f64,
}

type Job = (PathBuf, Option<SystemTime>);
type Jobs = Arc<Mutex<VecDeque<Job>>>;
type Loaded = (Job, Option<Read>);

/// The textures of a picture as a worker made them.
struct Read {
    view: wgpu::TextureView,
    /// The tiny copy of a small picture.
    tiny: Option<wgpu::TextureView>,
    size: [u32; 2],
}

impl Shown {
    fn free(self, renderer: &mut eframe::egui_wgpu::Renderer) {
        renderer.free_texture(&self.id);
        if let Some(blurred) = self.blurred {
            renderer.free_texture(&blurred);
        }
    }
}

/// What is known of one picture file.
struct Held {
    /// The date last asked for.
    date: Option<SystemTime>,
    /// What is on screen; the older one while a newer is read.
    shown: Option<Shown>,
}

/// The pictures of all worlds, by the picture's path and date.
pub struct Pictures {
    held: HashMap<PathBuf, Held>,
    pending: usize,
    jobs: Jobs,
    send: Sender<Loaded>,
    results: Receiver<Loaded>,
    workers: Vec<JoinHandle<()>>,
}

impl Default for Pictures {
    fn default() -> Pictures {
        let (send, results) = channel();
        Pictures {
            held: HashMap::new(),
            pending: 0,
            jobs: Jobs::default(),
            send,
            results,
            workers: Vec::new(),
        }
    }
}

impl Pictures {
    /// Reads those of these pictures that are new or changed, and forgets the others;
    /// `ctx` is woken as they arrive.
    pub fn want(
        &mut self,
        wanted: &[(&Path, Option<SystemTime>)],
        render: &RenderState,
        gpu: &gpu::Gpu,
        ctx: &egui::Context,
    ) {
        self.held.retain(|path, held| {
            let kept = wanted.iter().any(|(p, _)| p == path);
            if let (false, Some(shown)) = (kept, held.shown) {
                shown.free(&mut render.renderer.write());
            }
            kept
        });
        let mut new = VecDeque::new();
        for &(path, date) in wanted {
            let known = self.held.get(path);
            if known.is_some_and(|h| h.date == date) {
                continue;
            }
            let shown = known.and_then(|h| h.shown);
            self.held.insert(path.to_path_buf(), Held { date, shown });
            new.push_back((path.to_path_buf(), date));
        }
        if new.is_empty() {
            return;
        }
        self.pending += new.len();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
        let threads = threads.min(new.len());
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.append(&mut new);
        }
        self.workers.retain(|w| !w.is_finished());
        for _ in 0..threads {
            let (jobs, send, gpu, ctx) = (
                Arc::clone(&self.jobs),
                self.send.clone(),
                gpu.clone(),
                ctx.clone(),
            );
            self.workers
                .push(std::thread::spawn(move || work(&jobs, &send, &gpu, &ctx)));
        }
    }

    /// Takes over the pictures that have arrived.
    pub fn take_over(&mut self, render: &RenderState, now: f64) {
        while let Ok(((path, date), loaded)) = self.results.try_recv() {
            self.pending -= 1;
            let Some(held) = self.held.get_mut(&path).filter(|h| h.date == date) else {
                continue;
            };
            let Some(read) = loaded else {
                continue;
            };
            let mut renderer = render.renderer.write();
            let mut register = |view: &wgpu::TextureView, filter| {
                let sampler = wgpu::SamplerDescriptor {
                    mag_filter: filter,
                    min_filter: filter,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                };
                renderer.register_native_texture_with_sampler_options(&render.device, view, sampler)
            };
            // An icon's pixels stay sharp.
            let filter = if read.tiny.is_some() {
                wgpu::FilterMode::Nearest
            } else {
                wgpu::FilterMode::Linear
            };
            let id = register(&read.view, filter);
            let tiny = read.tiny.as_ref();
            let blurred = tiny.map(|view| register(view, wgpu::FilterMode::Linear));
            // A picture that replaces another does not fade in again.
            let since = held.shown.map_or(now, |old| old.since);
            if let Some(old) = held.shown {
                old.free(&mut renderer);
            }
            let [width, height] = read.size;
            held.shown = Some(Shown {
                id,
                aspect: width as f32 / height as f32,
                size: read.size,
                blurred,
                since,
            });
        }
    }

    /// The picture of a file, if it has arrived.
    pub fn get(&self, path: &Path) -> Option<Shown> {
        self.held.get(path)?.shown
    }

    /// Forgets the pictures still to be read and does not wait for the ones in hand.
    pub fn abandon(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.clear();
        }
        self.workers.clear();
    }

    /// How many pictures are still being read.
    pub fn pending(&self) -> usize {
        self.pending
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        // The workers finish the picture in hand and find nothing more to do.
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.clear();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// Reads pictures until none is left. One that cannot be read stays plain.
fn work(jobs: &Jobs, send: &Sender<Loaded>, gpu: &gpu::Gpu, ctx: &egui::Context) {
    loop {
        let job = jobs.lock().ok().and_then(|mut jobs| jobs.pop_front());
        let Some((path, date)) = job else {
            return;
        };
        let loaded = project::load_picture(&path)
            .ok()
            .filter(|p| p.width > 0 && p.height > 0)
            .map(|p| {
                let size = [p.width, p.height];
                let tiny = (p.height <= SMALL).then(|| upload(gpu, tiny(&p)));
                let view = upload(gpu, p);
                Read { view, tiny, size }
            });
        if send.send(((path, date), loaded)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The picture halved until neither side is longer than [`TINY`].
fn tiny(picture: &project::Picture) -> project::Picture {
    let mut small = project::Picture {
        width: picture.width,
        height: picture.height,
        rgba: picture.rgba.clone(),
    };
    while small.width.max(small.height) > TINY {
        (small.rgba, small.width, small.height) = halve(&small.rgba, small.width, small.height);
    }
    small
}

/// Makes a texture of the picture and of its halvings, so that small tiles do not look jagged.
fn upload(gpu: &gpu::Gpu, picture: project::Picture) -> wgpu::TextureView {
    let (mut width, mut height) = (picture.width, picture.height);
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let levels = width.max(height).ilog2() + 1;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("world picture"),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut pixels = picture.rgba;
    for level in 0..levels {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < levels {
            (pixels, width, height) = halve(&pixels, width, height);
        }
    }
    gpu.queue.submit([]);
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The next mip level: each pixel is the mean of the pixels it covers.
fn halve(pixels: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let (small_w, small_h) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = Vec::with_capacity((small_w * small_h * 4) as usize);
    let covered = |i: u32, small: u32, full: u32| i * full / small..(i + 1) * full / small;
    for y in 0..small_h {
        for x in 0..small_w {
            let mut sum = [0_u32; 4];
            let mut count = 0;
            for from_y in covered(y, small_h, height) {
                for from_x in covered(x, small_w, width) {
                    let at = ((from_y * width + from_x) * 4) as usize;
                    for (total, &value) in sum.iter_mut().zip(&pixels[at..at + 4]) {
                        *total += u32::from(value);
                    }
                    count += 1;
                }
            }
            out.extend(sum.map(|total| ((total + count / 2) / count) as u8));
        }
    }
    (out, small_w, small_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages_and_keeps_odd_edges() {
        let row = [0, 0, 0, 255, 10, 20, 30, 255, 40, 50, 60, 255];
        let (out, w, h) = halve(&row, 3, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(out, [17, 23, 30, 255]);
    }
}
