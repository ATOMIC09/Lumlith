//! The GPU albedo image against the CPU tracer on a small synthetic scene.

mod common;

use blocks::surface::TintColours;
use common::{
    atlas, camera, column_tints, far_scene_and_registry, scene_and_registry,
    tall_scene_and_registry,
};
use trace::{Settings, Tracer};

#[test]
fn the_gpu_albedo_matches_the_cpu() {
    let _guard = gpu::test_lock();
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let views = [
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, None),
        camera([20.013, 4.021, 8.017], 91.3, 15.0, None),
        camera([8.019, 3.0, 22.0], 181.1, 20.0, None),
        camera([2.0, 5.0, -8.0], 20.0, 10.0, None),
        camera([8.037, 30.0, 8.011], 180.0, 90.0, Some(23.7)),
        camera([1.013, 1.52, 7.007], 3.0, 2.0, None),
        // Through the glass body and the water onto the floor, and across the tint grid's edge.
        camera([5.013, 6.0, 0.507], 1.0, 35.0, None),
        camera([2.013, 5.0, 1.011], -8.0, 40.0, None),
        camera([12.5, 3.0, -6.0], 0.0, 20.0, None),
    ];
    let mut see_total = 0;
    for (i, cam) in views.iter().enumerate() {
        let cpu = trace::render(&tracer, cam, &Settings::default()).unwrap();
        let params = gpu::CameraParams::new(cam, on_gpu.box_min());
        let out = gpu::render_albedo(&on_gpu, &params).unwrap();
        assert_eq!((out.width, out.height), (cam.width, cam.height));
        let (mut off, mut non_sky) = (0, 0);
        for p in 0..(cam.width * cam.height) as usize {
            let (a, b) = (&cpu.image.rgb[p * 3..p * 3 + 3], &out.rgb[p * 3..p * 3 + 3]);
            non_sky += usize::from(a != trace::SKY);
            let differs = a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
            off += usize::from(differs);
            see_total += usize::from(out.see_through[p]);
        }
        assert!(non_sky > 1000, "view {i} shows too little: {non_sky}");
        // Every pixel, see-through ones too, equals the CPU's.
        assert_eq!(off, 0, "view {i}");
    }
    assert!(see_total > 500, "too few see-through pixels: {see_total}");
}

#[test]
fn a_wall_behind_many_empty_bricks_matches_the_cpu() {
    let _guard = gpu::test_lock();
    let (scene, registry) = far_scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    // Flat rays that cross about 1000 blocks of nothing before the wall: parallel and perspective.
    // The angles are odd so that few rays run exactly along block edges.
    let mut far = camera([0.313, 24.217, 100.119], 281.3, 1.07, None);
    far.fov = 0.9;
    let views = [
        camera([0.313, 24.217, 100.119], 281.3, 1.07, Some(11.3)),
        camera([10.171, 27.033, 420.557], 259.7, 1.21, Some(9.7)),
        far,
    ];
    for (i, cam) in views.iter().enumerate() {
        let cpu = trace::render(&tracer, cam, &Settings::default()).unwrap();
        let params = gpu::CameraParams::new(cam, on_gpu.box_min());
        let out = gpu::render_albedo(&on_gpu, &params).unwrap();
        let pixels = cpu.image.rgb.as_chunks::<3>().0;
        let wall = pixels.iter().filter(|&&p| p != trace::SKY).count();
        let off = pixels
            .iter()
            .zip(out.rgb.as_chunks::<3>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert!(wall > 10_000, "view {i} shows too little: {wall}");
        // What is left are rays within rounding of a texel's border.
        assert!(off * 1000 < pixels.len(), "view {i}: {off} pixels differ");
    }
}

#[test]
fn the_page_size_does_not_change_the_image() {
    let _guard = gpu::test_lock();
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let cam = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    let settings = Settings {
        samples: 4,
        seed: 1,
        threads: None,
    };
    let draw = |packed: &trace::Packed| {
        let on_gpu = gpu::GpuScene::new(&device, packed).unwrap();
        let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
        let albedo = gpu::render_albedo(&on_gpu, &params).unwrap();
        let path = trace::PathSettings::default();
        let path = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        (albedo.rgb, path.sums)
    };
    let whole = draw(&tracer.pack().unwrap());
    // Pages of one brick cut this small pool into several pages; 18 and 19 are the larger sizes.
    assert!(tracer.pack_paged(0).unwrap().pool_pages.len() > 1);
    for shift in [0, 18, 19] {
        assert!(
            draw(&tracer.pack_paged(shift).unwrap()) == whole,
            "pages of 2^{shift}"
        );
    }
}

#[test]
fn parts_that_reach_out_of_their_cell_are_cut_off_on_both() {
    let _guard = gpu::test_lock();
    let (scene, registry) = tall_scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    // A parallel view northwards, 8 blocks high: the block's cell is about 19 of the 150 rows.
    let cam = camera([8.5, 8.5, 14.0], 180.0, 0.0, Some(8.0));
    let cpu = trace::render(&tracer, &cam, &Settings::default()).unwrap();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_albedo(&on_gpu, &params).unwrap();
    let width = cam.width as usize;
    let rows: Vec<usize> = (0..cam.height as usize)
        .filter(|&y| {
            (0..width).any(|x| {
                let p = (y * width + x) * 3;
                cpu.image.rgb[p..p + 3] != trace::SKY
            })
        })
        .collect();
    // The parts are three cells high; only the middle one shows.
    let span = rows.last().unwrap() - rows[0] + 1;
    let block = f64::from(cam.height) / 8.0;
    assert!((span as f64 - block).abs() <= 2.0, "{span} rows");
    let off = cpu
        .image
        .rgb
        .iter()
        .zip(&out.rgb)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert_eq!(off, 0);
}
