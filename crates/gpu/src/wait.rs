//! Waiting for the card. A blocking `Device::poll` holds the device's lock for the whole wait, and
//! presenting a window's picture needs that lock: the window would stand still as long as any
//! worker waits. So a wait here only looks, in a loop, and sleeps between two looks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// For so long a wait looks without sleeping, only giving way to other threads: the batches beside
/// a window end within this, and a sleep would add to each.
const SPIN: Duration = Duration::from_millis(20);
/// The sleep asked for between two looks after that. A system may sleep for longer: asked for
/// this, about half a millisecond.
const NAP: Duration = Duration::from_micros(100);

/// Looks at the device until `ready` gives a value.
fn until<T>(device: &wgpu::Device, mut ready: impl FnMut() -> Option<T>) -> Result<T, String> {
    let started = Instant::now();
    loop {
        device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        if let Some(value) = ready() {
            return Ok(value);
        }
        if started.elapsed() < SPIN {
            std::thread::yield_now();
        } else {
            std::thread::sleep(NAP);
        }
    }
}

/// Waits until all that was submitted to `queue` so far is done: called right after a
/// submission, until that one is.
pub fn wait(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(), String> {
    let done = Arc::new(AtomicBool::new(false));
    let theirs = done.clone();
    queue.on_submitted_work_done(move || theirs.store(true, Ordering::Release));
    until(device, || done.load(Ordering::Acquire).then_some(()))
}

/// Submits `work`, waits for it and gives the time the card took for it alone: whatever other
/// threads had submitted before is done first and does not count, unlike in the time waited.
pub fn submit_timed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    work: wgpu::CommandBuffer,
) -> Result<Duration, String> {
    // An empty submission ends when all that was before it ends. Ours follows at once, so that
    // the time between the two ends is that of the work.
    let marked = || {
        let done = Arc::new(OnceLock::new());
        let theirs = done.clone();
        queue.on_submitted_work_done(move || {
            let _ = theirs.set(Instant::now());
        });
        done
    };
    queue.submit([]);
    let before = marked();
    queue.submit([work]);
    let after = marked();
    until(device, || {
        let (before, after) = (before.get()?, after.get()?);
        Some(after.saturating_duration_since(*before))
    })
}

/// Waits for the mapping of a read-back buffer whose callback sends to `mapped`.
pub fn wait_mapped(
    device: &wgpu::Device,
    mapped: &Receiver<Result<(), wgpu::BufferAsyncError>>,
) -> Result<(), String> {
    until(device, || match mapped.try_recv() {
        Ok(result) => Some(result.map_err(|e| format!("cannot map the read-back buffer: {e}"))),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            Some(Err("the read-back callback never ran".to_string()))
        }
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gpu, test_lock};

    /// A job that keeps the card busy: each invocation steps a number on many times.
    const BUSY_WGSL: &str = "
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var x = id.x;
    for (var i = 0u; i < 4000u; i++) {
        x = x * 1664525u + 1013904223u;
    }
    out[id.x % 64u] = x;
}
";

    #[test]
    fn a_waiting_thread_does_not_hold_the_lock_of_the_device() {
        let _guard = test_lock();
        let gpu = match Gpu::open(None) {
            Ok(g) => g,
            Err(e) if e.contains("no graphics card") => {
                eprintln!("skipped: {e}");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(BUSY_WGSL.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: out.as_entire_binding(),
            }],
        });
        // `times` dispatches, each in its own pass.
        let submit = |times: u32| {
            let mut encoder = device.create_command_encoder(&Default::default());
            for _ in 0..times {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(4096, 1, 1);
            }
            gpu.queue.submit([encoder.finish()])
        };
        // As many dispatches as take well over 0.3 s.
        let mut times = 8;
        let job = loop {
            let started = Instant::now();
            submit(times);
            wait(device, &gpu.queue).unwrap();
            let took = started.elapsed().as_secs_f64();
            if took >= 0.45 {
                break took;
            }
            times = (f64::from(times) * (0.6 / took.max(0.002))).ceil() as u32;
        };
        // The time `Texture::destroy` takes while another thread waits for the job with `how`.
        let destroy_beside = |how: &(dyn Fn() + Sync)| {
            std::thread::scope(|s| {
                submit(times);
                let waiter = s.spawn(how);
                std::thread::sleep(Duration::from_millis(50));
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: 4,
                        height: 4,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let started = Instant::now();
                texture.destroy();
                let took = started.elapsed().as_secs_f64() * 1000.0;
                waiter.join().unwrap();
                took
            })
        };
        let new = destroy_beside(&|| wait(device, &gpu.queue).unwrap());
        let old = destroy_beside(&|| {
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        });
        eprintln!(
            "job {:.0} ms: destroy beside the wait {new:.2} ms, beside a blocking poll {old:.2} ms",
            job * 1000.0
        );
        assert!(new < 20.0, "{new} ms");
    }
}
