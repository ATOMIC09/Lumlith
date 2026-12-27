//! The pick of one pixel against the CPU tracer's first hit.

mod common;

use blocks::surface::TintColours;
use common::{atlas, camera, scene_and_registry};
use trace::Tracer;

const SIZE: [u32; 2] = [203, 117];

#[test]
fn a_pick_is_the_first_hit_of_the_tracer() {
    let _guard = gpu::test_lock();
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let pass = gpu::PickPass::new(&on_gpu).unwrap();
    let min = scene.bbox().min;
    let round = trace::Camera {
        panorama: true,
        ..camera([5.013, 6.0, 0.507], 1.0, 35.0, None)
    };
    let cameras = [
        camera([-5.013, 9.02, -5.007], -45.0, 35.0, None),
        camera([5.013, 6.0, 0.507], 1.0, 35.0, None),
        round,
    ];
    let (mut hits, mut sky) = (0, 0);
    for mut cam in cameras {
        (cam.width, cam.height) = (SIZE[0], SIZE[1]);
        let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
        for y in (3..SIZE[1]).step_by(13) {
            for x in (5..SIZE[0]).step_by(17) {
                let ray = cam.ray(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let want = tracer.trace(cam.eye, ray);
                let got = pass.pick(&on_gpu, &params, [x, y]).unwrap();
                let block =
                    want.map(|hit| std::array::from_fn(|a| min[a] + hit.spot.cell[a] as i32));
                assert_eq!(got.map(|p| p.block), block, "pixel {x} {y}");
                match (got, want) {
                    (Some(got), Some(want)) => {
                        let off = (f64::from(got.distance) - want.t).abs();
                        assert!(off < 1e-3, "pixel {x} {y}: {off}");
                        hits += 1;
                    }
                    _ => sky += 1,
                }
            }
        }
    }
    assert!(hits > 20 && sky > 20, "{hits} hits, {sky} sky");
    let params = gpu::CameraParams::new(&cameras[0], on_gpu.box_min());
    assert_eq!(pass.pick(&on_gpu, &params, [9000, 0]).unwrap(), None);
}
