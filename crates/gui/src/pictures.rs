//! Reading the worlds' pictures on worker threads, into textures with mipmaps.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use eframe::egui;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;

/// A picture ready to draw.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// The texture.
    pub id: egui::TextureId,
    /// Width over height.
    pub aspect: f32,
    /// The time of the frame it arrived in, for the fade.
    pub since: f64,
}

type Jobs = Arc<Mutex<VecDeque<(usize, PathBuf)>>>;
type Loaded = (usize, Option<(wgpu::TextureView, f32)>);

/// The pictures of all worlds, by the world's index.
pub struct Pictures {
    shown: Vec<Option<Shown>>,
    pending: usize,
    jobs: Jobs,
    results: Receiver<Loaded>,
    workers: Vec<JoinHandle<()>>,
}

impl Pictures {
    /// Starts reading the pictures; `ctx` is woken as they arrive.
    pub fn start(paths: Vec<Option<PathBuf>>, gpu: &gpu::Gpu, ctx: &egui::Context) -> Pictures {
        let count = paths.len();
        let queue: VecDeque<(usize, PathBuf)> = paths
            .into_iter()
            .enumerate()
            .filter_map(|(i, path)| Some((i, path?)))
            .collect();
        let pending = queue.len();
        let jobs: Jobs = Arc::new(Mutex::new(queue));
        let (send, results) = channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
        let workers = (0..threads.min(pending))
            .map(|_| {
                let (jobs, send, gpu, ctx) =
                    (Arc::clone(&jobs), send.clone(), gpu.clone(), ctx.clone());
                std::thread::spawn(move || work(&jobs, &send, &gpu, &ctx))
            })
            .collect();
        Pictures {
            shown: vec![None; count],
            pending,
            jobs,
            results,
            workers,
        }
    }

    /// Takes over the pictures that have arrived.
    pub fn take_over(&mut self, render: &RenderState, now: f64) {
        while let Ok((index, loaded)) = self.results.try_recv() {
            self.pending -= 1;
            let Some((view, aspect)) = loaded else {
                continue;
            };
            let sampler = wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            };
            let id = render
                .renderer
                .write()
                .register_native_texture_with_sampler_options(&render.device, &view, sampler);
            self.shown[index] = Some(Shown {
                id,
                aspect,
                since: now,
            });
        }
    }

    /// The picture of a world, if it has arrived.
    pub fn get(&self, index: usize) -> Option<Shown> {
        self.shown.get(index).copied().flatten()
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
        let Some((index, path)) = job else {
            return;
        };
        let loaded = project::load_picture(&path)
            .ok()
            .filter(|p| p.width > 0 && p.height > 0)
            .map(|p| {
                let aspect = p.width as f32 / p.height as f32;
                (upload(gpu, p), aspect)
            });
        if send.send((index, loaded)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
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
