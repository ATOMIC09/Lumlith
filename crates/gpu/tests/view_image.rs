//! The texture of a `ViewImage` against the bytes the CPU makes of the same data.

mod common;

use blocks::surface::{ColumnTint, TintColours};
use common::{atlas, camera, column_tints, scene_and_registry};
use trace::{PathSettings, Tone, Tracer};

/// Not a multiple of 8, and rows that need padding in a copy.
const SIZE: [u32; 2] = [203, 117];

/// The test scene on the GPU; `None` without a GPU.
fn scene_on_gpu() -> Option<gpu::GpuScene> {
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    Some(gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap())
}

fn params(scene: &gpu::GpuScene, mut cam: trace::Camera, [w, h]: [u32; 2]) -> gpu::CameraParams {
    (cam.width, cam.height) = (w, h);
    gpu::CameraParams::new(&cam, scene.box_min())
}

fn view_of_the_water(scene: &gpu::GpuScene, size: [u32; 2]) -> gpu::CameraParams {
    params(scene, camera([5.013, 6.0, 0.507], 1.0, 35.0, None), size)
}

/// RGB bytes as opaque RGBA.
fn opaque(rgb: &[u8]) -> Vec<u8> {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect()
}

/// What the CPU makes of `samples` samples in `sums`, as opaque RGBA.
fn finished(sums: &[f32], samples: u32, path: &PathSettings) -> Vec<u8> {
    let out = trace::finish_path(SIZE[0], SIZE[1], sums, samples, path).unwrap();
    opaque(&out.image.rgb)
}

fn assert_bytes(got: &[u8], want: &[u8], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    let off = got.iter().zip(want).filter(|(a, b)| a != b).count();
    assert_eq!(off, 0, "{what}: {off} bytes differ");
}

#[test]
fn the_albedo_texture_is_the_albedo_image() {
    let _guard = gpu::test_lock();
    let Some(scene) = scene_on_gpu() else {
        return;
    };
    let mut image = gpu::ViewImage::new(&scene, SIZE).unwrap();
    assert_eq!(image.size(), SIZE);
    let black = [0, 0, 0, 255].repeat((SIZE[0] * SIZE[1]) as usize);
    assert_bytes(&image.read().unwrap(), &black, "new image");
    let cameras = [
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, None),
        camera([8.037, 30.0, 8.011], 180.0, 90.0, Some(23.7)),
    ];
    for (i, cam) in cameras.into_iter().enumerate() {
        let cam = params(&scene, cam, SIZE);
        image.draw_albedo(&scene, &cam).unwrap();
        let want = gpu::render_albedo(&scene, &cam).unwrap();
        // The see-through flag shares a word with the colour and must not reach the alpha.
        assert!(want.see_through.iter().any(|s| *s), "camera {i}");
        assert_bytes(&image.read().unwrap(), &opaque(&want.rgb), "albedo");
    }
    assert!(gpu::ViewImage::new(&scene, [0, 5]).is_err());
    assert!(gpu::ViewImage::new(&scene, [100_000, 5]).is_err());
    let other = view_of_the_water(&scene, [200, 117]);
    assert!(image.draw_albedo(&scene, &other).is_err());
    let session = gpu::PathSession::new(&scene, &other, &PathSettings::default(), 1).unwrap();
    assert!(image.draw_path(&session).is_err());
}

#[test]
fn the_path_texture_is_the_finished_sums() {
    let _guard = gpu::test_lock();
    let Some(scene) = scene_on_gpu() else {
        return;
    };
    let cam = view_of_the_water(&scene, SIZE);
    let mut image = gpu::ViewImage::new(&scene, SIZE).unwrap();
    let mut session = gpu::PathSession::new(&scene, &cam, &PathSettings::default(), 3).unwrap();
    for tone in [Tone::Shoulder, Tone::None] {
        for exposure in [0.0f32, 1.5] {
            let path = PathSettings {
                tone,
                exposure,
                ..PathSettings::default()
            };
            session.reset(&cam, &path, 3).unwrap();
            for samples in [1, 7, 64] {
                let more = samples - session.samples();
                session.add(SIZE[1], more).unwrap();
                image.draw_path(&session).unwrap();
                let sums = session.read().unwrap().sums;
                let what = format!("{tone:?}, exposure {exposure}, {samples} samples");
                let want = finished(&sums, samples, &path);
                assert_bytes(&image.read().unwrap(), &want, &what);
            }
        }
    }
}

#[test]
fn a_pass_in_progress_shows_each_row_with_its_own_samples() {
    let _guard = gpu::test_lock();
    let Some(scene) = scene_on_gpu() else {
        return;
    };
    let cam = view_of_the_water(&scene, SIZE);
    let path = PathSettings::default();
    let new = || gpu::PathSession::new(&scene, &cam, &path, 3).unwrap();
    // The finished bytes of whole passes, from a session of their own.
    let whole = |samples| {
        let mut session = new();
        session.add(SIZE[1], samples).unwrap();
        finished(&session.read().unwrap().sums, samples, &path)
    };
    let (three, eight) = (whole(3), whole(8));
    let mut image = gpu::ViewImage::new(&scene, SIZE).unwrap();
    image.draw_albedo(&scene, &cam).unwrap();
    let albedo = image.read().unwrap();
    let row = SIZE[0] as usize * 4;

    let mut session = new();
    image.draw_path(&session).unwrap();
    assert_bytes(&image.read().unwrap(), &albedo, "no sample");
    // The first pass: the rows without a sample keep the albedo.
    session.add(16, 3).unwrap();
    image.draw_path(&session).unwrap();
    let split = 16 * row;
    let want = [&three[..split], &albedo[split..]].concat();
    assert_bytes(&image.read().unwrap(), &want, "first pass");
    assert!(want != albedo && want != three);
    // A later pass: 8 samples above, 3 below.
    session.add(SIZE[1], 3).unwrap();
    session.add(40, 5).unwrap();
    image.draw_path(&session).unwrap();
    let split = 40 * row;
    let want = [&eight[..split], &three[split..]].concat();
    assert_bytes(&image.read().unwrap(), &want, "later pass");
}

#[test]
fn the_texture_follows_a_reset_with_another_light() {
    let _guard = gpu::test_lock();
    let Some(scene) = scene_on_gpu() else {
        return;
    };
    let cam = view_of_the_water(&scene, SIZE);
    let day = PathSettings::default();
    let night = PathSettings {
        sun: trace::sun_at_angles(120.0, -40.0),
        ..day
    };
    let mut image = gpu::ViewImage::new(&scene, SIZE).unwrap();
    let mut session = gpu::PathSession::new(&scene, &cam, &day, 3).unwrap();
    session.add(SIZE[1], 4).unwrap();
    image.draw_path(&session).unwrap();
    let before = image.read().unwrap();
    session.reset(&cam, &night, 3).unwrap();
    image.draw_path(&session).unwrap();
    assert_bytes(&image.read().unwrap(), &before, "no sample after the reset");
    session.add(SIZE[1], 4).unwrap();
    image.draw_path(&session).unwrap();
    let after = image.read().unwrap();
    assert!(after != before);
    let sums = session.read().unwrap().sums;
    assert_bytes(&after, &finished(&sums, 4, &night), "night");
}

/// One region of the test models above a floor, and its column tints, on the GPU; `None` without
/// a GPU.
fn regions_on_gpu() -> Option<gpu::RegionScene> {
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let (scene, registry) = scene_and_registry();
    let tints = TintColours::default();
    let ids = scene.models();
    let mut words = trace::model_words(&registry, ids, &atlas(), &tints);
    // In a region scene a face names its image by number: there is one.
    for face in words.faces.chunks_mut(trace::FACE_WORDS) {
        if face[0] != trace::NO_TEXTURE {
            face[0] = 0;
        }
    }
    let image = gpu::Image {
        width: 16,
        height: 16,
        rgba: (0..=255u8)
            .flat_map(|i| [i, i.wrapping_mul(16), 100, 255])
            .collect(),
    };
    let column = trace::column_words(&ColumnTint::of(&tints));
    // Scene id 1 is the first model. A floor, with one model after the other standing on it.
    let region = gpu::PreparedRegion::new(
        [0, 0],
        2,
        16,
        |bx, by, bz, cells| {
            if by != 0 || bx >= 3 || bz >= 3 {
                return Some(0);
            }
            cells.fill(0);
            cells[..64].fill(1);
            for (i, id) in (1..=ids.len() as u16).enumerate() {
                cells[64 + i % 8 + 16 * (i / 8)] = id;
            }
            None
        },
        |_, _| column,
    );
    let mut regions = gpu::RegionScene::new(&device, 0, 16, 1 << 20).unwrap();
    regions.add_models(&words, &[image]).unwrap();
    regions.add(&region).unwrap();
    Some(regions)
}

#[test]
fn a_region_scene_is_drawn_like_a_box() {
    let _guard = gpu::test_lock();
    let Some(regions) = regions_on_gpu() else {
        return;
    };
    let mut cam = camera([-5.0, 12.0, -5.0], -45.0, 35.0, None);
    (cam.width, cam.height) = (SIZE[0], SIZE[1]);
    let cam = gpu::CameraParams::new(&cam, regions.corner());
    let mut image = gpu::ViewImage::new(&regions, SIZE).unwrap();

    image.draw_albedo(&regions, &cam).unwrap();
    let want = gpu::render_albedo(&regions, &cam).unwrap();
    // The region is in the picture, not only the sky.
    assert!(want.rgb.as_chunks::<3>().0.iter().any(|p| *p != trace::SKY));
    assert_bytes(&image.read().unwrap(), &opaque(&want.rgb), "albedo");

    let path = PathSettings::default();
    let mut session = gpu::PathSession::new(&regions, &cam, &path, 3).unwrap();
    session.add(SIZE[1], 8).unwrap();
    image.draw_path(&session).unwrap();
    let sums = session.read().unwrap().sums;
    assert_bytes(&image.read().unwrap(), &finished(&sums, 8, &path), "path");
}

/// Prints the times of both draws: `cargo test --release -p gpu --test view_image -- --ignored
/// --nocapture`.
#[test]
#[ignore = "timing only"]
fn print_the_draw_times() {
    let _guard = gpu::test_lock();
    let Some(scene) = scene_on_gpu() else {
        return;
    };
    let size = [1280, 720];
    let cam = view_of_the_water(&scene, size);
    let mut image = gpu::ViewImage::new(&scene, size).unwrap();
    let mut session = gpu::PathSession::new(&scene, &cam, &PathSettings::default(), 3).unwrap();
    session.add(size[1], 4).unwrap();
    let (mut albedo, mut path) = (Vec::new(), Vec::new());
    for _ in 0..51 {
        albedo.push(image.draw_albedo(&scene, &cam).unwrap());
        path.push(image.draw_path(&session).unwrap());
    }
    for (name, mut times) in [("draw_albedo", albedo), ("draw_path", path)] {
        times.sort_by(f64::total_cmp);
        println!("{name} 1280x720: median {:.3} ms", times[25] * 1000.0);
    }
}
