//! Map jobs on the synthetic world (needs `CHUNKRAY_PACKS`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bedrock::tints::BiomeTints;
use blocks::Registry;
use project::{
    BedrockMap, Device, Error, Folders, JobState, MapDrawing, MapJob, MapShade, OpenWorld, Packs,
    Stage, scan_start,
};
use world::Dimension;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("chunkray-map-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The synthetic world with the game's packs and tints.
struct Setup {
    opened: OpenWorld,
    packs: Packs,
    tints: BiomeTints,
}

impl Setup {
    /// `None` when `CHUNKRAY_PACKS` is not set.
    fn new() -> Option<Setup> {
        let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            return None;
        };
        let folders = Folders {
            packs_dir: Some(PathBuf::from(dir)),
            ..Folders::default()
        };
        let packs = folders.open_packs().unwrap();
        let tints = packs.load_tints().unwrap();
        Some(Setup {
            opened: folders.open_world("synthetic:demo").unwrap(),
            packs,
            tints,
        })
    }

    fn job(&self) -> MapJob {
        MapJob {
            dim: Dimension::Overworld,
            start: scan_start(Dimension::Overworld, None),
            area: Some([-32, -32, 48, 32]),
            blocks_per_pixel: 1,
            pixels_per_block: 2,
            shade: Some(MapShade {
                azimuth: 315.0,
                altitude: 55.0,
                water_depth: 1.0,
            }),
            biome_colours: false,
            empty: map::Empty::Transparent,
            column_tints: true,
            tint_colours: self.tints.colours("plains").unwrap(),
            cache_dir: None,
            threads: None,
            device: Device::Cpu,
        }
    }

    fn draw(&self, job: &MapJob, state: &JobState) -> Result<Option<MapDrawing>, Error> {
        job.draw(&self.opened, &self.packs, &self.tints, state)
    }
}

/// True when there is a GPU to test with.
fn has_gpu() -> bool {
    match gpu::Gpu::open(None) {
        Ok(_) => true,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            false
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn a_job_draws_what_the_map_crate_draws() {
    let Some(setup) = Setup::new() else {
        return;
    };
    let job = setup.job();
    let drawing = setup.draw(&job, &JobState::default()).unwrap().unwrap();
    let shade = job.shade.unwrap();
    let request = map::FlatRequest {
        dim: job.dim,
        start: job.start,
        area: job.area.unwrap(),
        blocks_per_pixel: job.blocks_per_pixel,
        pixels_per_block: job.pixels_per_block,
        shade: Some(map::ShadeOptions {
            sun: trace::sun_at_angles(shade.azimuth, shade.altitude),
            water_depth: shade.water_depth,
        }),
        biome_colours: false,
        // The synthetic world has no numeric biomes.
        column_tints: false,
        empty: job.empty,
    };
    let mut registry = Registry::new();
    let mut models = BedrockMap::new(setup.packs.stack(), &mut registry, job.tint_colours, None);
    let direct = map::draw_flat(setup.opened.source(), &request, &mut models, None).unwrap();
    assert_eq!(drawing.image.rgb, direct.rgb);
    assert_eq!(drawing.alpha, direct.alpha);
    assert_eq!(drawing.area, request.area);
    assert_eq!(drawing.columns_checksum, direct.columns_checksum);
}

#[test]
fn a_job_cancelled_before_it_starts_draws_nothing() {
    let Some(setup) = Setup::new() else {
        return;
    };
    let dir = Temp::new("early");
    let job = MapJob {
        cache_dir: Some(dir.0.clone()),
        ..setup.job()
    };
    let state = JobState::default();
    state.cancel();
    assert!(setup.draw(&job, &state).unwrap().is_none());
    assert!(std::fs::read_dir(&dir.0).unwrap().next().is_none());
}

/// Cancels `job` from this thread once it has finished a region.
fn cancel_during_the_regions(setup: &Setup, job: &MapJob) {
    let state = JobState::default();
    std::thread::scope(|s| {
        let running = s.spawn(|| setup.draw(job, &state));
        while !(state.stage() == Stage::Regions && state.progress().0 > 0) {
            assert!(!running.is_finished(), "the job ended before any progress");
            std::thread::yield_now();
        }
        let cancelled = Instant::now();
        state.cancel();
        assert!(running.join().unwrap().unwrap().is_none());
        assert!(cancelled.elapsed() < Duration::from_secs(10));
    });
    let (done, total) = state.progress();
    assert!(done < total, "{done} of {total}");
}

/// A job on all four regions of the synthetic world, so that there is time to cancel.
fn long_job(setup: &Setup) -> MapJob {
    MapJob {
        area: Some([-512, -512, 512, 512]),
        pixels_per_block: 4,
        ..setup.job()
    }
}

#[test]
fn a_cpu_job_cancelled_during_the_regions_draws_nothing() {
    let Some(setup) = Setup::new() else {
        return;
    };
    cancel_during_the_regions(&setup, &long_job(&setup));
}

#[test]
fn too_many_pixels_is_its_own_error() {
    let Some(setup) = Setup::new() else {
        return;
    };
    let job = MapJob {
        area: Some([0, 0, 20_001, 20_000]),
        pixels_per_block: 1,
        ..setup.job()
    };
    assert_eq!(
        setup.draw(&job, &JobState::default()).err(),
        Some(Error::ImageTooLarge {
            pixels: 400_020_000,
            limit: 400_000_000,
        })
    );
}

/// The RGBA bytes of a PNG with one `IDAT` chunk of stored blocks and unfiltered lines.
fn stored_rgba(png: &[u8], width: usize) -> Vec<u8> {
    let mut at = 8;
    let data = loop {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        if &png[at + 4..at + 8] == b"IDAT" {
            break &png[at + 8..at + 8 + len];
        }
        at += 12 + len;
    };
    // Past the zlib header; each block is a flag, the length, its complement and the bytes.
    let (mut at, mut raw) = (2, Vec::new());
    loop {
        let len = usize::from(u16::from_le_bytes([data[at + 1], data[at + 2]]));
        raw.extend_from_slice(&data[at + 5..at + 5 + len]);
        let last = data[at] == 1;
        at += 5 + len;
        if last {
            break;
        }
    }
    raw.chunks(width * 4 + 1)
        .flat_map(|line| {
            assert_eq!(line[0], 0);
            line[1..].to_vec()
        })
        .collect()
}

#[test]
fn a_transparent_map_is_written_as_rgba() {
    let Some(setup) = Setup::new() else {
        return;
    };
    // The world ends at x 32: the right part of the area is empty.
    let job = MapJob {
        area: Some([0, -16, 64, 16]),
        ..setup.job()
    };
    let drawing = setup.draw(&job, &JobState::default()).unwrap().unwrap();
    assert!(drawing.alpha.contains(&0) && drawing.alpha.contains(&255));
    let dir = Temp::new("rgba");
    let path = dir.0.join("new").join("map.png");
    drawing.write_png(&path).unwrap();
    let png = std::fs::read(&path).unwrap();
    let expected: Vec<u8> = drawing
        .image
        .rgb
        .chunks(3)
        .zip(&drawing.alpha)
        .flat_map(|(c, &a)| [c[0], c[1], c[2], a])
        .collect();
    assert_eq!(stored_rgba(&png, drawing.image.width as usize), expected);
    // Only the image is left, no temporary file.
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn a_gpu_job_has_the_cpu_size_and_can_be_cancelled() {
    let _guard = gpu::test_lock();
    if !has_gpu() {
        return;
    }
    let Some(setup) = Setup::new() else {
        return;
    };
    let cpu = setup.job();
    let on_gpu = MapJob {
        device: Device::Gpu { adapter: None },
        ..cpu.clone()
    };
    let a = setup.draw(&cpu, &JobState::default()).unwrap().unwrap();
    let b = setup.draw(&on_gpu, &JobState::default()).unwrap().unwrap();
    assert_eq!(
        (a.image.width, a.image.height, a.alpha.len()),
        (b.image.width, b.image.height, b.alpha.len())
    );
    assert!(a.gpu.is_none() && b.gpu.is_some());
    let long = MapJob {
        device: Device::Gpu { adapter: None },
        ..long_job(&setup)
    };
    cancel_during_the_regions(&setup, &long);
}

#[test]
fn an_open_device_draws_the_same_bytes_job_after_job() {
    let _guard = gpu::test_lock();
    if !has_gpu() {
        return;
    }
    let Some(setup) = Setup::new() else {
        return;
    };
    let open = gpu::Gpu::open(None).unwrap();
    let draw = |device: Device| {
        let job = MapJob {
            device,
            ..setup.job()
        };
        let drawing = setup.draw(&job, &JobState::default()).unwrap().unwrap();
        assert!(drawing.gpu.is_some());
        (drawing.image, drawing.alpha)
    };
    let own = draw(Device::Gpu { adapter: None });
    assert_eq!(draw(Device::Open(open.clone())), own);
    assert_eq!(draw(Device::Open(open)), own);
}
