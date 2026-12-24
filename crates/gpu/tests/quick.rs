//! Quick light and the lamps of a region scene, against a box of the same cells.

mod common;

use std::collections::HashMap;

use blocks::surface::{ColumnTint, TintColours};
use common::{atlas, camera, scene_and_registry};
use scene::Brick;
use trace::{PathSettings, Tracer};

const SIZE: [u32; 2] = [200, 150];

/// Gives the bricks of a region, as `PreparedRegion::new` asks for them.
type Bricks<'a> = &'a dyn Fn(usize, usize, usize, &mut [u16; 512]) -> Option<u16>;

fn open_gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(g) => Some(g),
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// The test scene as one box of 16 cells a side, without column tints and without reach lists, so
/// that its path render takes the lamps of the cubes around, as regions do.
fn boxed(device: &gpu::Gpu) -> gpu::GpuScene {
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    gpu::GpuScene::new(device, &tracer.pack_without_lists().unwrap()).unwrap()
}

/// The same cells as regions: the test scene at the corner of the region (0, 0), and the region to
/// the west with `west` cells of the lamp (the model of the scene's cell 7 1 1) at its east border.
fn regions(device: &gpu::Gpu, west: usize) -> (gpu::RegionScene, gpu::PreparedRegion) {
    regions_of(device, west, 16, false)
}

/// The id [`regions_of`] gives a brick that stands for a hidden one.
fn cover_id() -> u16 {
    scene_and_registry().0.models().len() as u16 + 1
}

/// [`regions`] with the cells from height `below` on left out, and with `covered` a brick of
/// [`cover_id`], a second copy of the first model, at cells x 16 to 24, y 0 to 8, z 0 to 8.
fn regions_of(
    device: &gpu::Gpu,
    west: usize,
    below: usize,
    covered: bool,
) -> (gpu::RegionScene, gpu::PreparedRegion) {
    let (scene, registry) = scene_and_registry();
    let tints = TintColours::default();
    let atlas = atlas();
    let mut models = scene.models().to_vec();
    models.push(models[0]);
    let mut words = trace::model_words(&registry, &models, &atlas, &tints);
    // In a region scene a face names its image by number.
    let mut images = Vec::new();
    let mut numbers = HashMap::new();
    for face in words.faces.chunks_mut(trace::FACE_WORDS) {
        if face[0] == trace::NO_TEXTURE {
            continue;
        }
        let [x, y, w, h] = [face[0], face[1], face[2], face[3]];
        face[0] = *numbers.entry([x, y]).or_insert_with(|| {
            let rows = (y..y + h).flat_map(|row| {
                let at = ((row * atlas.width + x) * 4) as usize;
                atlas.levels[0][at..at + w as usize * 4].iter().copied()
            });
            images.push(gpu::Image {
                width: w,
                height: h,
                rgba: rows.collect(),
            });
            images.len() as u32 - 1
        });
        face[1] = 0;
    }
    let column = trace::column_words(&ColumnTint::of(&tints));
    let lamp_at_7_1_1 = scene.cell(7, 1, 1);
    let prepare = |pos, brick: Bricks<'_>| {
        let cut = |bx: usize, by: usize, bz: usize, ids: &mut [u16; 512]| {
            let one = brick(bx, by, bz, ids);
            let kept = below.saturating_sub(by * 8).min(8);
            if kept == 8 {
                return one;
            }
            if let Some(id) = one {
                ids.fill(id);
            }
            ids[kept * 64..].fill(0);
            None
        };
        let mut region = gpu::PreparedRegion::new(pos, 2, 16, cut, |_, _| column);
        region.find_lamps(|id| words.emits(usize::from(id) - 1));
        region
    };
    let own = prepare([0, 0], &|bx, by, bz, ids| {
        if covered && (bx, by, bz) == (2, 0, 0) {
            return Some(cover_id());
        }
        if bx >= 2 || bz >= 2 {
            return Some(0);
        }
        match scene.brick(bx, by, bz) {
            Brick::Empty => Some(0),
            Brick::Uniform(id) => Some(id),
            Brick::Stored(cells) => {
                ids.copy_from_slice(cells);
                None
            }
        }
    });
    let other = prepare([-1, 0], &|bx, by, bz, ids| {
        if west == 0 || (bx, by, bz) != (63, 0, 0) {
            return Some(0);
        }
        ids.fill(0);
        // Cells x = 7 of the brick: the region's east border, a row above the floor.
        for z in 0..west {
            ids[(1 << 6) | (z << 3) | 7] = lamp_at_7_1_1;
        }
        None
    });
    let mut many = gpu::RegionScene::new(device, 0, 16, 1 << 20).unwrap();
    // With the western region, the corner is at its corner. Without, it is the box's, so that
    // both count in the same numbers and agree to the last bit.
    many.set_origin([if west > 0 { -1 } else { 0 }, 0]);
    many.add_models(&words, &images).unwrap();
    many.add(&own).unwrap();
    if west > 0 {
        many.add(&other).unwrap();
    }
    (many, other)
}

/// A view from the south-west and above, with the whole box in front.
fn view(corner: [i32; 3]) -> gpu::CameraParams {
    let mut cam = camera([-9.0, 13.0, -9.0], -45.0, 30.0, None);
    (cam.width, cam.height) = (SIZE[0], SIZE[1]);
    gpu::CameraParams::new(&cam, corner)
}

fn at_time(ticks: f64) -> PathSettings {
    PathSettings {
        sun: trace::sun_at_time(ticks),
        ..PathSettings::default()
    }
}

fn sums(scene: &impl gpu::Traceable, cam: &gpu::CameraParams, path: &PathSettings) -> Vec<u32> {
    let settings = trace::Settings {
        samples: 8,
        ..trace::Settings::default()
    };
    let out = gpu::render_path(scene, cam, &settings, path).unwrap();
    out.sums.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn quick_light_is_the_same_twice_and_in_box_and_regions() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let one = boxed(&device);
    let (many, _) = regions(&device, 0);
    for time in [6000.0, 9000.0, 18000.0] {
        let path = at_time(time);
        let a = gpu::render_quick(&one, &view(one.box_min()), &path).unwrap();
        let again = gpu::render_quick(&one, &view(one.box_min()), &path).unwrap();
        assert!(a == again, "{time}: not the same twice");
        let b = gpu::render_quick(&many, &view(many.corner()), &path).unwrap();
        assert!(a == b, "{time}: box and regions differ");
    }
    // The texture of a window holds the same bytes.
    let cam = view(one.box_min());
    let mut image = gpu::ViewImage::new(&one, SIZE).unwrap();
    image.draw_quick(&one, &cam, &at_time(9000.0)).unwrap();
    image.draw_quick(&one, &cam, &at_time(9000.0)).unwrap();
    let want = gpu::render_quick(&one, &cam, &at_time(9000.0)).unwrap();
    let got = image.read().unwrap();
    let rgb: Vec<u8> = got
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(rgb == want, "the texture differs");
}

/// The RGB bytes of an image.
fn rgb_of(image: &gpu::ViewImage) -> Vec<u8> {
    let rgba = image.read().unwrap();
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

#[test]
fn refining_arrives_at_the_picture_of_all_rays() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let one = boxed(&device);
    let cam = view(one.box_min());
    let path = at_time(9000.0);
    let centre = gpu::render_quick(&one, &cam, &path).unwrap();
    assert!(gpu::render_quick_rays(&one, &cam, &path, 1).unwrap() == centre);
    let all = gpu::render_quick_rays(&one, &cam, &path, 16).unwrap();
    assert!(all != centre);
    assert!(gpu::render_quick_rays(&one, &cam, &path, 16).unwrap() == all);
    // All sub-pictures in one go, and in uneven cuts, as one at a time.
    for step in [16, 5] {
        let cut = gpu::render_quick_stepped(&one, &cam, &path, 16, step).unwrap();
        assert!(cut == all, "{step} at once");
    }

    let mut image = gpu::ViewImage::new(&one, SIZE).unwrap();
    for _ in 0..2 {
        image.draw_quick(&one, &cam, &path).unwrap();
        assert!(rgb_of(&image) == centre);
        let mut shown = Vec::new();
        loop {
            let step = image.refine_quick(&one, &cam, &path, 16).unwrap();
            if step.shown {
                shown.push(step.rays);
                let want = gpu::render_quick_rays(&one, &cam, &path, 16);
                assert!(step.rays < 16 || rgb_of(&image) == want.unwrap());
            }
            if step.rays == 16 {
                break;
            }
        }
        assert_eq!(shown, [4, 16]);
        assert!(rgb_of(&image) == all);
        let after = image.refine_quick(&one, &cam, &path, 16).unwrap();
        assert!(!after.shown);
    }
}

/// sRGB byte to linear light.
fn linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The light quick light shows at a point of the box, seen from `eye`: the middle pixel of a view
/// that looks at it, all channels added.
fn light_at(one: &gpu::GpuScene, eye: [f64; 3], point: [f64; 3], path: &PathSettings) -> f64 {
    let d: [f64; 3] = std::array::from_fn(|a| point[a] - eye[a]);
    let yaw = (-d[0]).atan2(d[2]).to_degrees();
    let pitch = (-d[1]).atan2(d[0].hypot(d[2])).to_degrees();
    let mut cam = camera(eye, yaw, pitch, None);
    (cam.width, cam.height) = (1, 1);
    let cam = gpu::CameraParams::new(&cam, one.box_min());
    let rgb = gpu::render_quick(one, &cam, path).unwrap();
    rgb.iter().map(|&v| linear(v)).sum()
}

#[test]
fn quick_light_has_lit_and_shadowed_faces_and_a_moonlit_night() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let one = boxed(&device);
    let eye = [-6.0, 5.0, 10.5];
    // Two points of the floor at the same place of their texture: one open, one under the block
    // that floats above the cells 8 to 16.
    let (open, under) = ([3.3, 1.0, 10.4], [10.3, 1.0, 10.4]);
    let noon = at_time(6000.0);
    let lit = light_at(&one, eye, open, &noon);
    let shadowed = light_at(&one, eye, under, &noon);
    assert!(shadowed > 0.0 && lit > 2.5 * shadowed, "{lit} {shadowed}");
    // At night the floor is dim and can still be seen.
    let dark = light_at(&one, eye, open, &at_time(18000.0));
    assert!(dark > 0.0 && dark < 0.5 * shadowed, "{dark} {shadowed}");
}

#[test]
fn lamps_of_regions_are_aimed_at_as_those_of_a_box() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let night = at_time(18000.0);
    let one = boxed(&device);
    let (mut many, _) = regions(&device, 0);
    let cam = view(one.box_min());
    let aimed = sums(&one, &cam, &night);
    assert!(aimed == sums(&many, &view(many.corner()), &night), "aimed");
    many.set_aimed_rays(false);
    assert!(
        aimed != sums(&many, &view(many.corner()), &night),
        "no lamps aimed at"
    );
    // Quick light has no light of the lamps then either, so its picture is darker.
    let dark = gpu::render_quick(&many, &view(many.corner()), &night).unwrap();
    many.set_aimed_rays(true);
    let lit = gpu::render_quick(&many, &view(many.corner()), &night).unwrap();
    let total = |rgb: &[u8]| rgb.iter().map(|&v| u64::from(v)).sum::<u64>();
    assert!(total(&lit) > total(&dark), "lamps light nothing");

    // Lamps across the border of a region: they count, and leave no trace when they go.
    let (mut many, west) = regions(&device, 4);
    let cam = view(many.corner());
    let with = sums(&many, &cam, &night);
    assert!(many.remove(west.pos()));
    let without = sums(&many, &cam, &night);
    assert!(with != without);
    many.add(&west).unwrap();
    assert!(with == sums(&many, &cam, &night), "added back");
    assert_eq!(many.stats().lamps, regions(&device, 4).0.stats().lamps);
}

/// The test scene from straight along an axis, 16 pixels per block: albedo and flat light.
fn flat_and_albedo(one: &gpu::GpuScene, yaw: f64, pitch: f64) -> (Vec<u8>, Vec<u8>) {
    let aim = camera([0.0; 3], yaw, pitch, Some(16.0));
    let forward = aim.forward();
    // From well outside the box, at its middle.
    let eye = std::array::from_fn(|a| 8.0 - forward[a] * 40.0);
    let mut cam = camera(eye, yaw, pitch, Some(16.0));
    (cam.width, cam.height) = (256, 256);
    let cam = gpu::CameraParams::new(&cam, one.box_min());
    let flat = gpu::render_flat_rays(one, &cam, 1).unwrap();
    (flat, gpu::render_albedo(one, &cam).unwrap().rgb)
}

#[test]
fn flat_light_shows_the_texels_with_a_factor_per_side() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let one = boxed(&device);

    // From above: the very bytes of the texel (with its tint), as the map draws them. Liquids
    // have sloped tops, and what shows through glass is mixed and rounded, so those are apart.
    let (flat, albedo) = flat_and_albedo(&one, 0.0, 90.0);
    let liquid = [[1, 4], [2, 4], [1, 5], [2, 5], [12, 12], [7, 1], [13, 12]];
    let glass = [[1, 1], [4, 4], [5, 4], [4, 5], [5, 5], [12, 3], [13, 3]];
    for (i, (a, b)) in flat.chunks(3).zip(albedo.chunks(3)).enumerate() {
        // The picture's right is -x and its top +z.
        let column = [(255 - i % 256) / 16, (255 - i / 256) / 16];
        if glass.contains(&column) {
            let near = a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
            assert!(near, "{column:?}: {a:?} {b:?}");
        } else if !liquid.contains(&column) {
            assert_eq!(a, b, "{column:?}");
        }
    }

    // The other sides: the block of cubes at x, y and z 8 to 16 shows a whole side of its own.
    // The eye looks north, south, west, east or up.
    let views = [
        (180.0, 0.0, 0.8),
        (0.0, 0.0, 0.8),
        (90.0, 0.0, 0.65),
        (270.0, 0.0, 0.65),
    ];
    for (yaw, pitch, factor) in views {
        let (flat, albedo) = flat_and_albedo(&one, yaw, pitch);
        // The upper half of the picture is y 8 to 16; one half of it, across, is the cubes.
        let halves: Vec<usize> = [0..128, 128..256]
            .into_iter()
            .map(|across| {
                (0..128)
                    .flat_map(|j| across.clone().map(move |i| (j * 256 + i) * 3))
                    .filter(|&at| {
                        (0..3).all(|c| {
                            let want = (f64::from(albedo[at + c]) * factor).round();
                            (f64::from(flat[at + c]) - want).abs() <= 1.0
                        })
                    })
                    .count()
            })
            .collect();
        assert!(halves.contains(&(128 * 128)), "yaw {yaw}: {halves:?}");
    }
    let (flat, albedo) = flat_and_albedo(&one, 0.0, -90.0);
    for (a, b) in flat.chunks(3).zip(albedo.chunks(3)) {
        // Every column has the floor, seen from below.
        let near = (0..3).all(|c| (f64::from(a[c]) - f64::from(b[c]) * 0.5).abs() <= 1.0);
        assert!(near, "{a:?} {b:?}");
    }
}

#[test]
fn flat_refining_arrives_at_the_picture_of_all_rays() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let one = boxed(&device);
    let cam = view(one.box_min());
    let all = gpu::render_flat_rays(&one, &cam, 16).unwrap();
    let mut image = gpu::ViewImage::new(&one, SIZE).unwrap();
    image.draw_flat(&one, &cam).unwrap();
    assert!(rgb_of(&image) == gpu::render_flat_rays(&one, &cam, 1).unwrap());
    while image.refine_flat(&one, &cam, 16).unwrap().rays < 16 {}
    assert!(rgb_of(&image) == all);
}

#[test]
fn a_ceiling_draws_as_if_the_blocks_above_were_not_there() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (mut many, _) = regions(&device, 4);
    let cam = view(many.corner());
    let draw = |scene: &gpu::RegionScene, time: Option<f64>| match time {
        Some(time) => gpu::render_quick_rays(scene, &cam, &at_time(time), 4).unwrap(),
        None => gpu::render_flat_rays(scene, &cam, 4).unwrap(),
    };
    // Noon, a night with lamps, and flat light.
    let lights = [Some(6000.0), Some(18000.0), None];
    let whole = lights.map(|time| draw(&many, time));
    // The ceiling inside a brick, on its border and one block above the lowest.
    for below in [11, 8, 3, 1] {
        let (built, _) = regions_of(&device, 4, below, false);
        many.set_ceiling(Some((below as i32 - 1, cover_id())));
        for (time, whole) in lights.into_iter().zip(&whole) {
            let got = draw(&many, time);
            assert!(got == draw(&built, time), "{below} {time:?}: not as built");
            assert!(below > 8 || got != *whole, "{below} {time:?}: nothing gone");
        }
    }
    many.set_ceiling(None);
    assert!(
        lights.map(|time| draw(&many, time)) == whole,
        "not as before"
    );
}

#[test]
fn a_hidden_brick_under_a_ceiling_shows_a_plain_grey() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (mut many, _) = regions_of(&device, 0, 16, true);
    // Straight down on the middle of the covered brick.
    let mut cam = camera([20.0, 30.0, 4.0], 0.0, 90.0, Some(4.0));
    (cam.width, cam.height) = (8, 8);
    let cam = gpu::CameraParams::new(&cam, many.corner());
    let grey = vec![gpu::HIDDEN_GREY; 8 * 8 * 3];
    let night = at_time(18000.0);
    let open = gpu::render_quick(&many, &cam, &night).unwrap();
    assert!(open != grey, "grey without a ceiling");
    for top in [15, 5] {
        many.set_ceiling(Some((top, cover_id())));
        for time in [6000.0, 9000.0, 18000.0] {
            let got = gpu::render_quick_rays(&many, &cam, &at_time(time), 4).unwrap();
            assert!(got == grey, "{top} {time}: {:?}", &got[..3]);
        }
        let got = gpu::render_flat_rays(&many, &cam, 4).unwrap();
        assert!(got == grey, "{top} flat: {:?}", &got[..3]);
    }
}
