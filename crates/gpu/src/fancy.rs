//! The game's own light (`shaders/fancy.wgsl`): no sun or cloud shadows, one brightness per side,
//! soft dark corners and lamp light by the two light levels of every cell.

use wgpu::util::DeviceExt;

use crate::GpuScene;
use crate::albedo::{build_pipeline, limit_error};
use crate::camera::CameraParams;
use crate::quick::{Shader, draw_rays};
use crate::scene::{private::Sealed, shader_source};

const FANCY_WGSL: &str = shader_source!("box_scene.wgsl", "light.wgsl", "ray.wgsl", "fancy.wgsl");

/// The numbers of the game's own light, all in display values of 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FancyNumbers {
    /// The brightness of a side that looks up, north or south, west or east, and down.
    pub side: [f32; 4],
    /// The light of the sky levels 0 to 15.
    pub sky_x: [f32; 16],
    /// The light of the block levels 0 to 15.
    pub block_x: [f32; 16],
    /// The sky's colour by day.
    pub day: [f32; 3],
    /// The sky's colour at midnight.
    pub night: [f32; 3],
    /// The lamps' colour.
    pub lamp_colour: [f32; 3],
    /// The openness of a cell that darkens corners; other cells have 1.
    pub dark_openness: f32,
}

impl Default for FancyNumbers {
    fn default() -> FancyNumbers {
        let levels = std::array::from_fn(|l| {
            let f = l as f32 / 15.0;
            f / (4.0 - 3.0 * f)
        });
        FancyNumbers {
            side: [1.0, 0.8, 0.6, 0.5],
            sky_x: levels,
            block_x: levels,
            day: [1.0; 3],
            night: [0.18, 0.18, 0.32],
            lamp_colour: [1.0; 3],
            dark_openness: 0.2,
        }
    }
}

impl FancyNumbers {
    /// The sky's colour for a sun at height `sun_y`: `night` to `day` as the day factor goes.
    fn sky_colour(&self, sun_y: f64) -> [f32; 3] {
        // The day factor runs from 0.005 to 1.
        let t = (trace::day_factor(sun_y) - 0.005) / 0.995;
        std::array::from_fn(|c| self.night[c] + (self.day[c] - self.night[c]) * t)
    }
}

/// How the game's own light is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FancyLook {
    /// The game's brightness setting, 0 to 1.
    pub brightness: f32,
    /// The numbers of the light.
    pub numbers: FancyNumbers,
}

/// `FancyU` of the shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FancyParams {
    side: [f32; 4],
    day: [f32; 4],
    lamp: [f32; 4],
    sky_x: [f32; 16],
    block_x: [f32; 16],
    top_at: u32,
    pool_at: u32,
    outside: u32,
    facts: u32,
}

/// A picture in the game's own light, before it is finished.
pub struct FancySums {
    /// `width * height * 3` sums of linear light over the rays.
    pub sums: Vec<f32>,
    /// Per pixel: a ray met a surface; the others show the sky alone.
    pub met: Vec<bool>,
}

/// A scene with its light levels on the card.
pub struct FancyPainter<'a> {
    scene: &'a GpuScene,
    pipeline: wgpu::ComputePipeline,
    /// The flags of the scene ids, the top grid and the pool of the levels.
    levels: wgpu::Buffer,
    top_at: u32,
    pool_at: u32,
    outside: u32,
}

impl<'a> FancyPainter<'a> {
    /// Builds the shader and uploads `levels`, which are those of the scene.
    pub fn new(scene: &'a GpuScene, levels: &trace::Levels) -> Result<FancyPainter<'a>, String> {
        let bound = scene.bound();
        let device = bound.device;
        let pipeline = build_pipeline(device, "fancy", FANCY_WGSL, bound.page_shift)?;
        let mut words = levels.flags().to_vec();
        let top_at = words.len();
        words.extend_from_slice(levels.top());
        let pool_at = words.len();
        words.extend(
            levels
                .pool()
                .chunks(4)
                .map(|c| u32::from_le_bytes(std::array::from_fn(|i| c[i]))),
        );
        let limits = device.limits();
        limit_error(
            "the buffer of light levels",
            words.len() as u64 * 4,
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
        )?;
        let levels_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("levels"),
            contents: bytemuck::cast_slice(&words),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Ok(FancyPainter {
            scene,
            pipeline,
            levels: levels_buffer,
            top_at: top_at as u32,
            pool_at: pool_at as u32,
            outside: u32::from(levels.outside()),
        })
    }

    /// The numbers per pixel of `rays` rays, or with `facts` of the middle ray.
    fn draw(
        &self,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
        rays: u32,
        facts: bool,
        watch: &dyn trace::Watch,
    ) -> Result<Option<Vec<f32>>, String> {
        let n = &look.numbers;
        let len = path.sun.iter().map(|c| c * c).sum::<f64>().sqrt();
        let [r, g, b] = n.sky_colour(path.sun[1] / len);
        let [lr, lg, lb] = n.lamp_colour;
        let params = FancyParams {
            side: n.side,
            day: [r, g, b, look.brightness.clamp(0.0, 1.0)],
            lamp: [lr, lg, lb, n.dark_openness],
            sky_x: n.sky_x,
            block_x: n.block_x,
            top_at: self.top_at,
            pool_at: self.pool_at,
            outside: self.outside,
            facts: u32::from(facts),
        };
        let params =
            self.scene
                .bound()
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fancy"),
                    contents: bytemuck::bytes_of(&params),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
        let more = [
            wgpu::BindGroupEntry {
                binding: 10,
                resource: self.levels.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 11,
                resource: params.as_entire_binding(),
            },
        ];
        let shader = Shader {
            pipeline: &self.pipeline,
            floats: if facts { 8 } else { 4 },
            more: &more,
            flat: false,
            lamps: false,
        };
        draw_rays(self.scene, camera, path, &shader, rays, 1, Some(watch))
    }

    /// Draws `rays` rays per pixel in bands of rows; `None` when `watch` cancels.
    pub fn sums(
        &self,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
        rays: u32,
        watch: &dyn trace::Watch,
    ) -> Result<Option<FancySums>, String> {
        let Some(drawn) = self.draw(camera, path, look, rays, false, watch)? else {
            return Ok(None);
        };
        let pixels = drawn.as_chunks::<4>().0;
        Ok(Some(FancySums {
            sums: pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
            met: pixels.iter().map(|p| p[3] != 0.0).collect(),
        }))
    }

    /// For the middle ray of each pixel 8 numbers of its first full-coverage surface: the texel
    /// (display r, g, b), the side (0 up, 1 down, 2 north or south, 3 west or east, 4 counts as
    /// up, 5 lamp; -1 sky, or water before it), the mixed sky and block levels, the openness and
    /// the distance.
    pub fn facts(
        &self,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
    ) -> Result<Vec<f32>, String> {
        self.draw(camera, path, look, 1, true, &trace::Unwatched)?
            .ok_or_else(|| "the facts were cancelled".to_string())
    }
}
