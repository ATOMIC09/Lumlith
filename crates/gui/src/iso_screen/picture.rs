//! The picture of the isometric view: what it is of, whether its tiles are there, and reading
//! them back.

use std::sync::Arc;

use eframe::wgpu;
use map::{TILE_PIXELS, TileKey};

use super::IsoScreen;
use crate::iso_worker::IsoOf;
use crate::save_picture::{self, Of, Pixels, Take};

impl IsoScreen {
    /// What is on screen that a picture can be made of.
    pub fn pictured(&self) -> Option<Of> {
        let view = self.view.as_ref().filter(|_| self.entering.is_none())?;
        Some(Of::Iso {
            of: self.of?,
            level: view.level(),
            origin: view.origin(),
            size: view.size(),
        })
    }

    /// The tiles of the resting view.
    pub fn wanted(&self) -> Vec<TileKey> {
        self.view.as_ref().map_or_else(Vec::new, |v| v.wanted(None))
    }

    /// Whether every tile of `keys` can go into a picture of `of`: it is finished, or, with
    /// path samples that take long, has a picture in this light. Not while the ceiling shows,
    /// as the screen then has another height than the tiles held.
    pub fn picture_ready(&self, of: IsoOf, keys: &[TileKey]) -> bool {
        let exact = !self.cover.on;
        exact
            && keys.iter().all(|&k| {
                let place = (of, k);
                self.shelf.finished(place)
                    || (of.samples > 0
                        && self.fresh.contains(&place)
                        && self.shelf.texture(place).is_some())
            })
    }

    /// Reads the pictures held for `keys` and gives the view to `take`, on a thread of its own;
    /// the sky where there is nothing.
    pub fn save_picture(
        &self,
        of: IsoOf,
        origin: [i64; 2],
        size: [u32; 2],
        keys: &[TileKey],
        take: Take,
    ) {
        let tiles: Vec<(TileKey, Arc<gpu::SharedImage>)> = keys
            .iter()
            .filter_map(|&k| Some((k, self.shelf.made((of, k))?)))
            .collect();
        let gpu = self.gpu.clone();
        std::thread::spawn(move || {
            let mut rgb = of.sky().repeat(size[0] as usize * size[1] as usize);
            let done = tiles.iter().try_for_each(|(key, image)| {
                save_picture::place(&mut rgb, size, origin, *key, &read(&gpu, image)?);
                Ok(())
            });
            take(done.map(|()| Pixels { size, rgb }));
        });
    }
}

/// The RGBA bytes of a tile's texture, row by row.
fn read(gpu: &gpu::Gpu, image: &gpu::SharedImage) -> Result<Vec<u8>, String> {
    let texture = image.view().texture();
    // A tile's row is a multiple of the 256 bytes a copy asks for.
    let row = TILE_PIXELS as u32 * 4;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("tile read-back"),
        size: u64::from(row) * TILE_PIXELS as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let (send, mapped) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    // Its own submission: the window and the worker keep the queue busy.
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .map_err(|e| format!("GPU wait failed: {e}"))?;
    mapped
        .recv()
        .map_err(|_| "the read-back callback never ran".to_string())?
        .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}
