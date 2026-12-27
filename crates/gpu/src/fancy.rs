//! The game's own light (`shaders/fancy.wgsl`): no sun or cloud shadows, one brightness per side,
//! soft dark corners and lamp light by the two light levels of every cell.

use wgpu::util::DeviceExt;

use crate::GpuScene;
use crate::albedo::{build_pipeline, limit_error};
use crate::camera::CameraParams;
use crate::quick::{Shader, draw_rays};
use crate::scene::{private::Sealed, shader_source};

const FANCY_WGSL: &str = shader_source!(
    "box_scene.wgsl",
    "light.wgsl",
    "ray.wgsl",
    "fancy_box.wgsl",
    "fancy.wgsl"
);

/// The numbers of the game's own light that can be changed; the law is in `trace`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FancyNumbers {
    /// The brightness of a side that looks up, north or south, west or east, and down, in the
    /// overworld; the Nether and the End have their own.
    pub side: [f32; 4],
    /// The factor of the lamps' light.
    pub lamp: f32,
    /// The openness of a cell that darkens corners; other cells have 1.
    pub dark_openness: f32,
}

impl Default for FancyNumbers {
    fn default() -> FancyNumbers {
        FancyNumbers {
            side: [1.0, 0.8, 0.6, 0.5],
            lamp: 1.9,
            dark_openness: 0.2,
        }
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
    sky: [f32; 4],
    numbers: [f32; 4],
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

/// The light levels of a scene on the card, with the shader that draws them.
pub struct FancyPainter {
    pub(crate) pipeline: wgpu::ComputePipeline,
    /// The levels and the flags of the scene ids, as the scene's shader file has them.
    pub(crate) levels: wgpu::Buffer,
    pub(crate) top_at: u32,
    pub(crate) pool_at: u32,
    pub(crate) outside: u32,
}

impl FancyPainter {
    /// Builds the shader and uploads `levels`, which are those of `scene`; every later call takes
    /// that scene.
    pub fn new(scene: &GpuScene, levels: &trace::Levels) -> Result<FancyPainter, String> {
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
            pipeline,
            levels: levels_buffer,
            top_at: top_at as u32,
            pool_at: pool_at as u32,
            outside: u32::from(levels.outside()),
        })
    }

    /// `FancyU` for a draw of the light of `path` and `look`, on the card.
    pub(crate) fn params(
        &self,
        device: &wgpu::Device,
        path: &trace::PathSettings,
        look: &FancyLook,
        facts: bool,
    ) -> wgpu::Buffer {
        let n = &look.numbers;
        let len = path.sun.iter().map(|c| c * c).sum::<f64>().sqrt();
        let [r, g, b] = trace::fancy_sky_colour(path.sun[1] / len);
        let params = FancyParams {
            side: trace::fancy_even_sides(path.place).unwrap_or(n.side),
            sky: [r, g, b, look.brightness.clamp(0.0, 1.0)],
            numbers: [n.lamp, n.dark_openness, 0.0, 0.0],
            top_at: self.top_at,
            pool_at: self.pool_at,
            outside: self.outside,
            facts: u32::from(facts),
        };
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fancy"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        })
    }

    /// The bindings beside those of quick light.
    pub(crate) fn bindings<'a>(
        &'a self,
        params: &'a wgpu::Buffer,
    ) -> [wgpu::BindGroupEntry<'a>; 2] {
        [
            wgpu::BindGroupEntry {
                binding: 10,
                resource: self.levels.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 11,
                resource: params.as_entire_binding(),
            },
        ]
    }

    /// The numbers per pixel of `rays` rays, or with `facts` of the middle ray.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        scene: &GpuScene,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
        rays: u32,
        facts: bool,
        watch: &dyn trace::Watch,
    ) -> Result<Option<Vec<f32>>, String> {
        let params = self.params(scene.bound().device, path, look, facts);
        let more = self.bindings(&params);
        let shader = Shader {
            pipeline: &self.pipeline,
            floats: if facts { 8 } else { 4 },
            more: &more,
            flat: false,
            lamps: false,
        };
        draw_rays(scene, camera, path, &shader, rays, 1, Some(watch))
    }

    /// Draws `rays` rays per pixel of `scene` in bands of rows; `None` when `watch` cancels.
    pub fn sums(
        &self,
        scene: &GpuScene,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
        rays: u32,
        watch: &dyn trace::Watch,
    ) -> Result<Option<FancySums>, String> {
        let Some(drawn) = self.draw(scene, camera, path, look, rays, false, watch)? else {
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
        scene: &GpuScene,
        camera: &CameraParams,
        path: &trace::PathSettings,
        look: &FancyLook,
    ) -> Result<Vec<f32>, String> {
        self.draw(scene, camera, path, look, 1, true, &trace::Unwatched)?
            .ok_or_else(|| "the facts were cancelled".to_string())
    }
}
