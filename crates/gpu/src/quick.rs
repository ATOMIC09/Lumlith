//! Quick light: one ray per pixel centre lit by the sun, an ambient sky (moonlight at night) and
//! lamps, without noise (`shaders/quick.wgsl`).

use wgpu::util::DeviceExt;

use crate::camera::CameraParams;
use crate::path::{LightParams, light_params};
use crate::scene::{Traceable, private};

/// What a quick light draw needs beside the scene and the camera.
pub(crate) struct QuickBuffers {
    light: wgpu::Buffer,
    /// Three `f32` of linear light per pixel.
    pub linear: wgpu::Buffer,
}

impl QuickBuffers {
    /// Buffers for pictures of `size`.
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Result<QuickBuffers, String> {
        let bytes = u64::from(size[0]) * u64::from(size[1]) * 12;
        let limits = device.limits();
        crate::albedo::limit_error(
            "the buffer of linear light",
            bytes,
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
        )?;
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Ok(QuickBuffers {
            light: buffer(
                "quick light",
                size_of::<LightParams>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            linear: buffer(
                "quick picture",
                bytes,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
        })
    }

    /// Puts the sun of `path` on the card; with `lamps`, lamps light the surfaces near them.
    pub fn write_light(
        &self,
        queue: &wgpu::Queue,
        path: &trace::PathSettings,
        lamps: bool,
    ) -> Result<(), String> {
        if !path.exposure.is_finite() {
            return Err("the exposure must be finite".to_string());
        }
        let light = light_params(path, 0, (0, 1), lamps)?;
        queue.write_buffer(&self.light, 0, bytemuck::bytes_of(&light));
        Ok(())
    }

    /// The bind group of the quick light pipeline of a scene.
    pub fn bind_group(
        &self,
        bound: &private::Bound<'_>,
        pipeline: &wgpu::ComputePipeline,
        camera: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource }
        }
        bound.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quick"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, camera.as_entire_binding()),
                entry(1, bound.words.as_entire_binding()),
                entry(2, bound.pages[0].as_entire_binding()),
                entry(3, bound.pages[1].as_entire_binding()),
                entry(4, bound.pages[2].as_entire_binding()),
                entry(5, bound.pages[3].as_entire_binding()),
                entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
                entry(7, self.linear.as_entire_binding()),
                entry(9, self.light.as_entire_binding()),
            ],
        })
    }
}

/// Draws `camera` in quick light: the sun of `path`, an ambient sky and the glow of lamps, finished
/// with its exposure and tone curve like path samples; `width * height * 3` RGB bytes. The same
/// every time. `ViewImage::draw_quick` draws the same without a read-back.
pub fn render_quick(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
) -> Result<Vec<u8>, String> {
    let [width, height] = camera.size;
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    let bound = scene.bound();
    let device = bound.device;
    let pipeline = scene.quick_pipeline()?;
    let quick = QuickBuffers::new(device, camera.size)?;
    quick.write_light(bound.queue, path, bound.aims)?;
    let cam = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::bytes_of(camera),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let size = quick.linear.size();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = quick.bind_group(&bound, pipeline, &cam);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
    }
    encoder.copy_buffer_to_buffer(&quick.linear, 0, &readback, 0, size);
    bound.queue.submit([encoder.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("GPU wait failed: {e}"))?;
    rx.recv()
        .map_err(|_| "the read-back callback never ran".to_string())?
        .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
    let view = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let linear: Vec<f32> = bytemuck::cast_slice(&view).to_vec();
    drop(view);
    readback.unmap();
    Ok(trace::finish_path(width, height, &linear, 1, path)?
        .image
        .rgb)
}
