//! The block under one pixel of a box's picture: one ray, one small compute pass, read back at
//! once (`shaders/pick.wgsl`).

use crate::albedo::{GpuScene, build_pipeline};
use crate::camera::CameraParams;
use crate::scene::private::Sealed;
use crate::scene::shader_source;

/// The pick shader of one box.
const PICK_WGSL: &str = shader_source!("box_scene.wgsl", "pick.wgsl");
/// The bytes of the answer: found, the cell and the distance.
const ANSWER: u64 = 5 * 4;

/// The first surface a pixel's ray meets; a see-through surface counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    /// The block, in world coordinates.
    pub block: [i32; 3],
    /// The distance from the eye, in blocks.
    pub distance: f32,
}

/// The pipeline and buffers that ask a [`GpuScene`] about single pixels.
pub struct PickPass {
    pipeline: wgpu::ComputePipeline,
    camera: wgpu::Buffer,
    pixel: wgpu::Buffer,
    answer: wgpu::Buffer,
    readback: wgpu::Buffer,
}

impl PickPass {
    /// Builds the pipeline for `scene`; [`PickPass::pick`] takes the same scene.
    pub fn new(scene: &GpuScene) -> Result<PickPass, String> {
        let device = &scene.device;
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        Ok(PickPass {
            pipeline: build_pipeline(device, "pick", PICK_WGSL, scene.page_shift)?,
            camera: buffer("camera", size_of::<CameraParams>() as u64, uniform),
            pixel: buffer("picked pixel", 16, uniform),
            answer: buffer(
                "pick",
                ANSWER,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            readback: buffer(
                "pick read-back",
                ANSWER,
                wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            ),
        })
    }

    /// The first surface on the ray through the centre of `pixel` of `camera`'s picture; `None`
    /// for the sky and for a pixel outside the picture.
    pub fn pick(
        &self,
        scene: &GpuScene,
        camera: &CameraParams,
        pixel: [u32; 2],
    ) -> Result<Option<Picked>, String> {
        if pixel[0] >= camera.size[0] || pixel[1] >= camera.size[1] {
            return Ok(None);
        }
        let bound = scene.bound();
        let device = bound.device;
        bound
            .queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(camera));
        let at = [pixel[0], pixel[1], 0, 0];
        bound
            .queue
            .write_buffer(&self.pixel, 0, bytemuck::bytes_of(&at));
        fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource }
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pick"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, self.camera.as_entire_binding()),
                entry(1, bound.words.as_entire_binding()),
                entry(2, bound.pages[0].as_entire_binding()),
                entry(3, bound.pages[1].as_entire_binding()),
                entry(4, bound.pages[2].as_entire_binding()),
                entry(5, bound.pages[3].as_entire_binding()),
                entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
                entry(7, self.answer.as_entire_binding()),
                entry(8, self.pixel.as_entire_binding()),
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.answer, 0, &self.readback, 0, ANSWER);
        bound.queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        rx.recv()
            .map_err(|_| "the read-back callback never ran".to_string())?
            .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
        let view = self
            .readback
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        let words: &[u32] = bytemuck::cast_slice(&view);
        let min = scene.box_min();
        let picked = (words[0] != 0).then(|| Picked {
            block: std::array::from_fn(|a| min[a] + words[a + 1] as i32),
            distance: f32::from_bits(words[4]),
        });
        drop(view);
        self.readback.unmap();
        Ok(picked)
    }
}
