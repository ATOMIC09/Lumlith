//! The GPU albedo image against the CPU tracer on a small synthetic scene.

mod common;

use blocks::surface::TintColours;
use common::{atlas, camera, column_tints, scene_and_registry};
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
        Err(e) if e.contains("no GPU adapter") => {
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
fn the_page_size_does_not_change_the_image() {
    let _guard = gpu::test_lock();
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no GPU adapter") => {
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
