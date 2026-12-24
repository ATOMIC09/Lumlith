//! GPU access: adapter choice, device set-up and a compute smoke test.

mod albedo;
mod alloc;
pub mod bench;
mod camera;
mod clean;
#[cfg(test)]
mod even;
mod map_draw;
mod map_tiles;
mod path;
mod pick;
mod quick;
mod region_atlas;
mod region_data;
mod region_lamps;
mod region_store;
mod region_table;
mod regions;
mod scene;
mod session;
mod view_image;
mod wait;

pub use albedo::{AlbedoImage, GpuScene, render_albedo, time_albedo};
pub use camera::CameraParams;
pub use clean::{CleanTimes, Cleaner};
pub use map_draw::{BiomeColours, MapImage, MapRequest, MapScene, TintInput, draw_map};
pub use map_tiles::{MapPainter, MapRegion, MapTile};
pub use path::{
    Cleaned, PathSums, render_path, render_path_batched, render_path_cleaned, render_path_paced,
    render_path_watched,
};
pub use pick::{PickPass, Picked};
pub use quick::{
    HIDDEN_GREY, QUICK_RAYS, flat_light, render_flat_rays, render_quick, render_quick_rays,
    render_quick_stepped,
};
pub use region_atlas::Image;
pub use region_data::PreparedRegion;
pub use regions::{RegionScene, RegionStats};
pub use scene::Traceable;
pub use session::{PathBatch, PathSession, WINDOW_TARGET_SECONDS};
pub use view_image::{Refined, SharedImage, ViewImage};
pub use wait::{wait, wait_mapped};

use std::sync::{LazyLock, Mutex, MutexGuard};

/// The smoke test shader.
const SMOKE_WGSL: &str = include_str!("shaders/smoke.wgsl");

/// What the adapter choice looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The adapter name.
    pub name: String,
    /// The kind of device.
    pub device_type: wgpu::DeviceType,
    /// The graphics API.
    pub backend: wgpu::Backend,
}

/// Rank of a device type when no name is given; `None` for software adapters.
fn type_rank(t: wgpu::DeviceType) -> Option<u32> {
    match t {
        wgpu::DeviceType::DiscreteGpu => Some(0),
        wgpu::DeviceType::IntegratedGpu => Some(1),
        wgpu::DeviceType::VirtualGpu => Some(2),
        wgpu::DeviceType::Other => Some(3),
        wgpu::DeviceType::Cpu => None,
    }
}

/// Rank of a backend: Vulkan, Metal, Dx12, then the rest.
fn backend_rank(b: wgpu::Backend) -> u32 {
    match b {
        wgpu::Backend::Vulkan => 0,
        wgpu::Backend::Metal => 1,
        wgpu::Backend::Dx12 => 2,
        _ => 3,
    }
}

/// Picks the index of the adapter to use.
///
/// With a name: the first whose name contains the text (case-insensitive), any type.
/// Without: never a software adapter; device type first, then backend, then list order.
pub fn pick(candidates: &[Candidate], name: Option<&str>) -> Option<usize> {
    if let Some(text) = name {
        let text = text.to_lowercase();
        return candidates
            .iter()
            .position(|c| c.name.to_lowercase().contains(&text));
    }
    candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| type_rank(c.device_type).map(|t| (t, backend_rank(c.backend), i)))
        .min()
        .map(|(_, _, i)| i)
}

/// The candidate view of an adapter.
fn candidate(adapter: &wgpu::Adapter) -> Candidate {
    let info = adapter.get_info();
    Candidate {
        name: info.name,
        device_type: info.device_type,
        backend: info.backend,
    }
}

// The instances live as long as the process and are never dropped: loading and unloading the
// drivers' libraries again and again can crash when a driver's own thread still runs. There is one
// for each step of the order in which cards are asked for, so that a driver is loaded only when
// its step is reached.

/// Asks Vulkan and Metal.
static FIRST: LazyLock<wgpu::Instance> =
    LazyLock::new(|| instance(wgpu::Backends::VULKAN | wgpu::Backends::METAL));
/// Asks DirectX 12.
static DX12: LazyLock<wgpu::Instance> = LazyLock::new(|| instance(wgpu::Backends::DX12));
/// Asks OpenGL.
static OPENGL: LazyLock<wgpu::Instance> = LazyLock::new(|| instance(wgpu::Backends::GL));

/// The cards of [`FIRST`], listed once: listing Vulkan's cards while DirectX 12 devices come and go
/// on other threads can crash NVIDIA's driver. The other lists are made each time, since a
/// DirectX 12 adapter holds a device, which may be lost.
static FIRST_CARDS: LazyLock<Vec<wgpu::Adapter>> = LazyLock::new(|| adapters_of(&FIRST));

/// An instance for `backends`.
fn instance(backends: wgpu::Backends) -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    wgpu::Instance::new(descriptor)
}

/// The adapters of one instance.
fn adapters_of(instance: &wgpu::Instance) -> Vec<wgpu::Adapter> {
    pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
}

/// All adapters on all backends.
pub fn list_adapters() -> Vec<wgpu::Adapter> {
    let mut adapters = FIRST_CARDS.clone();
    adapters.extend(adapters_of(&DX12));
    adapters.extend(adapters_of(&OPENGL));
    adapters
}

/// Chooses an adapter by the rule of [`pick`], with a clear error when none fits. DirectX 12 is
/// asked only when neither Vulkan nor Metal has an adapter that fits, and OpenGL only after that.
pub fn choose_adapter(name: Option<&str>) -> Result<wgpu::Adapter, String> {
    let mut adapters = FIRST_CARDS.clone();
    for next in [&DX12, &OPENGL] {
        if let Ok(adapter) = choose_from(&adapters, name, None) {
            return Ok(adapter);
        }
        adapters.extend(adapters_of(next));
    }
    choose_from(&adapters, name, None)
}

/// Like [`choose_adapter`] on the given adapters; with a surface, only one that can present to it.
pub fn choose_from(
    adapters: &[wgpu::Adapter],
    name: Option<&str>,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let candidates: Vec<Candidate> = adapters.iter().map(candidate).collect();
    let shows: Vec<bool> = adapters
        .iter()
        .map(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
        .collect();
    choose_index(&candidates, &shows, name).map(|i| adapters[i].clone())
}

/// [`pick`] among the candidates that `shows` marks, as an index into all of them.
fn choose_index(
    candidates: &[Candidate],
    shows: &[bool],
    name: Option<&str>,
) -> Result<usize, String> {
    let able: Vec<usize> = (0..candidates.len()).filter(|&i| shows[i]).collect();
    let list: Vec<Candidate> = able.iter().map(|&i| candidates[i].clone()).collect();
    if let Some(i) = pick(&list, name) {
        return Ok(able[i]);
    }
    // A card fits the rule, so only the window ruled it out.
    Err(match name {
        _ if pick(candidates, name).is_some() => {
            "no GPU adapter found that can show the window".to_string()
        }
        Some(n) => format!("no GPU adapter has a name containing \"{n}\""),
        None => "no GPU adapter found (software adapters are not used)".to_string(),
    })
}

/// A device and its queue, opened with the default limits, larger buffers where the adapter offers
/// them, and no optional features.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gpu {
    /// The adapter the device came from.
    pub adapter: wgpu::Adapter,
    /// The logical device.
    pub device: wgpu::Device,
    /// The queue of the device.
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// What [`Gpu::new`] asks of a device.
    pub fn descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
        // Large scenes need large buffers; no more is asked for than the largest pool page.
        let offered = adapter.limits();
        let mut limits = wgpu::Limits::default();
        let cap = trace::MAX_PAGE_BYTES as u64;
        limits.max_storage_buffer_binding_size = offered
            .max_storage_buffer_binding_size
            .min(cap)
            .max(limits.max_storage_buffer_binding_size);
        limits.max_buffer_size = offered.max_buffer_size.min(cap).max(limits.max_buffer_size);
        wgpu::DeviceDescriptor {
            label: Some("chunkray"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }
    }

    /// Opens a device on `adapter`.
    pub fn new(adapter: wgpu::Adapter) -> Result<Gpu, String> {
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Gpu::descriptor(&adapter)))
                .map_err(|e| format!("cannot open the GPU device: {e}"))?;
        Ok(Gpu {
            adapter,
            device,
            queue,
        })
    }

    /// Chooses an adapter (see [`choose_adapter`]) and opens it.
    pub fn open(name: Option<&str>) -> Result<Gpu, String> {
        Gpu::new(choose_adapter(name)?)
    }
}

/// Shader parameters of the smoke test; matches `Params` in `smoke.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SmokeParams {
    width: u32,
    height: u32,
    pad: [u32; 2],
}

/// The bytes `smoke` must return: `width * height * 3` RGB bytes.
pub fn smoke_cpu(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            out.push((x * 255 / (width - 1).max(1)) as u8);
            out.push((y * 255 / (height - 1).max(1)) as u8);
            out.push(((x ^ y) & 255) as u8);
        }
    }
    out
}

/// Runs the smoke shader on `gpu` and returns the RGB bytes read back.
pub fn smoke_on(gpu: &Gpu, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    let size = u64::from(width) * u64::from(height) * 4;
    let limit = gpu.device.limits().max_storage_buffer_binding_size;
    if size > limit || size > gpu.device.limits().max_buffer_size {
        return Err(format!("{width}x{height} needs more than the buffer limit"));
    }
    let device = &gpu.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("smoke"),
        source: wgpu::ShaderSource::Wgsl(SMOKE_WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("smoke"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let params = SmokeParams {
        width,
        height,
        pad: [0; 2],
    };
    let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("params"),
        size: std::mem::size_of::<SmokeParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue
        .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params));
    let pixels = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pixels"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("smoke"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: pixels.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("smoke"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("smoke"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
    }
    encoder.copy_buffer_to_buffer(&pixels, 0, &readback, 0, size);
    gpu.queue.submit([encoder.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    crate::wait::wait_mapped(device, &rx)?;
    let view = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for px in view.as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    drop(view);
    readback.unmap();
    Ok(rgb)
}

/// Chooses the default adapter, runs the smoke shader and returns the RGB bytes.
pub fn smoke(width: u32, height: u32) -> Result<Vec<u8>, String> {
    smoke_on(&Gpu::open(None)?, width, height)
}

/// Like [`smoke`] on the adapter chosen by `name`; also returns the adapter's name.
pub fn smoke_named(
    name: Option<&str>,
    width: u32,
    height: u32,
) -> Result<(String, Vec<u8>), String> {
    let gpu = Gpu::open(name)?;
    let rgb = smoke_on(&gpu, width, height)?;
    Ok((gpu.adapter.get_info().name, rgb))
}

/// The text of `chunkray gpu-info`: every adapter, the chosen one and the device limits.
pub fn info_text(name: Option<&str>) -> Result<String, String> {
    use std::fmt::Write;
    let mut text = String::new();
    for adapter in list_adapters() {
        let i = adapter.get_info();
        let _ = writeln!(
            text,
            "adapter {} | {:?} | {:?} | {} {}",
            i.name, i.device_type, i.backend, i.driver, i.driver_info
        );
    }
    let gpu = Gpu::open(name)?;
    let i = gpu.adapter.get_info();
    let _ = writeln!(
        text,
        "chosen {} | {:?} | {:?}",
        i.name, i.device_type, i.backend
    );
    let l = gpu.device.limits();
    let a = gpu.adapter.limits();
    let _ = writeln!(text, "max_buffer_size {}", l.max_buffer_size);
    let _ = writeln!(
        text,
        "max_storage_buffer_binding_size {}",
        l.max_storage_buffer_binding_size
    );
    let _ = writeln!(
        text,
        "max_storage_buffers_per_shader_stage {}",
        l.max_storage_buffers_per_shader_stage
    );
    let _ = writeln!(
        text,
        "max_texture_dimension_2d {}",
        l.max_texture_dimension_2d
    );
    let _ = writeln!(text, "max_bind_groups {}", l.max_bind_groups);
    let _ = writeln!(
        text,
        "max_compute_invocations_per_workgroup {}",
        l.max_compute_invocations_per_workgroup
    );
    let _ = writeln!(
        text,
        "max_compute_workgroups_per_dimension {}",
        l.max_compute_workgroups_per_dimension
    );
    let _ = writeln!(
        text,
        "max_uniform_buffer_binding_size {}",
        l.max_uniform_buffer_binding_size
    );
    let _ = writeln!(
        text,
        "adapter_max_storage_buffer_binding_size {}",
        a.max_storage_buffer_binding_size
    );
    let _ = writeln!(text, "adapter_max_buffer_size {}", a.max_buffer_size);
    Ok(text)
}

/// One lock for all tests that open a device, since several at once can stall.
pub fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str, t: wgpu::DeviceType, b: wgpu::Backend) -> Candidate {
        Candidate {
            name: name.to_string(),
            device_type: t,
            backend: b,
        }
    }

    #[test]
    fn pick_orders_by_type_then_backend() {
        use wgpu::Backend::*;
        use wgpu::DeviceType::*;
        let list = [
            c("soft", Cpu, Vulkan),
            c("Intel UHD", IntegratedGpu, Vulkan),
            c("NVIDIA RTX", DiscreteGpu, Dx12),
            c("NVIDIA RTX", DiscreteGpu, Vulkan),
            c("NVIDIA RTX", DiscreteGpu, Gl),
        ];
        assert_eq!(pick(&list, None), Some(3));
        assert_eq!(pick(&list[..3], None), Some(2));
        assert_eq!(pick(&list[..2], None), Some(1));
        assert_eq!(pick(&list[..1], None), None);
        assert_eq!(pick(&[], None), None);
        // A name matches any type, case-insensitively, first match wins.
        assert_eq!(pick(&list, Some("SOFT")), Some(0));
        assert_eq!(pick(&list, Some("intel")), Some(1));
        assert_eq!(pick(&list, Some("rtx")), Some(2));
        assert_eq!(pick(&list, Some("amd")), None);
    }

    #[test]
    fn pick_prefers_virtual_over_other() {
        use wgpu::Backend::*;
        use wgpu::DeviceType::*;
        let list = [c("a", Other, Vulkan), c("b", VirtualGpu, Gl)];
        assert_eq!(pick(&list, None), Some(1));
    }

    #[test]
    fn a_window_limits_the_choice() {
        use wgpu::Backend::*;
        use wgpu::DeviceType::*;
        let list = [
            c("NVIDIA RTX", DiscreteGpu, Vulkan),
            c("Intel UHD", IntegratedGpu, Vulkan),
        ];
        assert_eq!(choose_index(&list, &[true, true], None), Ok(0));
        assert_eq!(choose_index(&list, &[false, true], None), Ok(1));
        let window = Err("no GPU adapter found that can show the window".to_string());
        assert_eq!(choose_index(&list, &[false, false], None), window);
        assert_eq!(choose_index(&list, &[false, true], Some("rtx")), window);
        assert_eq!(
            choose_index(&list, &[true, true], Some("amd")),
            Err("no GPU adapter has a name containing \"amd\"".to_string())
        );
        assert_eq!(
            choose_index(&[], &[], None),
            Err("no GPU adapter found (software adapters are not used)".to_string())
        );
    }

    fn check(width: u32, height: u32) {
        let _guard = test_lock();
        match smoke(width, height) {
            Ok(rgb) => assert_eq!(rgb, smoke_cpu(width, height)),
            Err(e) if e.contains("no GPU adapter") => {
                eprintln!("skipped: {e}");
            }
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn smoke_matches_cpu() {
        check(512, 256);
    }

    #[test]
    fn smoke_matches_cpu_odd_size() {
        check(37, 19);
    }
}
