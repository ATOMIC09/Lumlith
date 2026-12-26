use serde_json::json;

use super::super::tests::{no_blocks, sources_with};
use super::*;
use crate::entities::BannerPattern;
use crate::font::tests::made_up;

/// Shapes of our own with the game's sizes.
fn files(path: &str) -> Option<Vec<u8>> {
    let cube =
        |origin: [f32; 3], size: [f32; 3]| json!({"origin": origin, "size": size, "uv": [0, 0]});
    let (name, cubes) = match path {
        "models/entity/shield.geo.json" => (
            "geometry.shield",
            vec![cube([-5.0, 17.0, -1.0], [12.0, 22.0, 1.0])],
        ),
        "models/entity/trident.geo.json" => (
            "geometry.trident",
            vec![cube([-0.5, -3.0, -0.5], [1.0, 31.0, 1.0])],
        ),
        _ => return None,
    };
    let value = json!({"minecraft:geometry": [{
        "description": {"identifier": name, "texture_width": 64, "texture_height": 64},
        "bones": [{"name": "b", "cubes": cubes}],
    }]});
    Some(value.to_string().into_bytes())
}

/// White everywhere, but the straight cross only in its left half.
fn image(key: &str) -> Option<RgbaImage> {
    let mut pixels = vec![255; 64 * 64 * 4];
    if key.ends_with("/straight_cross") {
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p[3] = if i % 64 < 32 { 255 } else { 0 };
        }
    }
    Some(RgbaImage {
        width: 64,
        height: 64,
        pixels,
    })
}

fn shield_item(cloth: Option<(i32, Vec<BannerPattern>)>) -> Item {
    Item {
        name: "minecraft:shield".to_string(),
        damage: 0,
        count: 1,
        block: None,
        map_id: None,
        custom_colour: None,
        trim: None,
        enchanted: false,
        cloth,
    }
}

/// The lowest and highest x, y and z of all corners.
fn bounds(parts: &[Part]) -> [[f32; 2]; 3] {
    let mut out = [[f32::MAX, f32::MIN]; 3];
    for part in parts {
        let Shape::Quad { corners, .. } = &part.shape else {
            panic!("quads");
        };
        for c in corners {
            for (o, v) in out.iter_mut().zip(c) {
                *o = [o[0].min(*v), o[1].max(*v)];
            }
        }
    }
    out
}

fn near(got: [[f32; 2]; 3], want: [[f32; 2]; 3]) {
    let close = (0..3).all(|a| (0..2).all(|i| (got[a][i] - want[a][i]).abs() < 1e-2));
    assert!(close, "{got:?} {want:?}");
}

#[test]
fn a_shield_and_a_trident_lie_in_their_hands() {
    let mut font = made_up();
    let mut sources = sources_with(&mut font, &image, &no_blocks);
    sources.read = &files;
    let mut images = Images::default();
    let mut details = Details::default();
    for (right, x) in [(true, [-10.0, -9.0]), (false, [9.0, 10.0])] {
        let parts = shield_in_hand(
            &shield_item(None),
            right,
            &mut images,
            &sources,
            &mut details,
        );
        near(bounds(&parts.unwrap()), [x, [10.0, 22.0], [-11.0, 11.0]]);
    }
    for (right, x) in [(true, -6.07), (false, 6.07)] {
        let trident = Item {
            name: "minecraft:trident".to_string(),
            ..shield_item(None)
        };
        let parts = trident_in_hand(&trident, right, &mut images, &sources, &mut details).unwrap();
        let [across, _, along] = bounds(&parts);
        assert!(((across[0] + across[1]) / 2.0 - x).abs() < 1e-2);
        assert_eq!(along, [-15.0, 16.0]);
    }
    assert!(details.images.is_empty());
}

#[test]
fn a_shield_takes_its_dye_and_patterns() {
    let mut font = made_up();
    let mut sources = sources_with(&mut font, &image, &no_blocks);
    sources.read = &files;
    let mut details = Details::default();
    let cross = BannerPattern {
        code: "sc".to_string(),
        colour: 1,
    };
    let (parts, depth) = shield_upright(
        &shield_item(Some((4, vec![cross]))),
        11.0,
        Material::plain(Opacity::Cutout),
        &mut Images::default(),
        &sources,
        &mut details,
    )
    .unwrap();
    near(bounds(&parts), [[-3.0, 3.0], [-5.5, 5.5], [-0.25, 0.25]]);
    assert_eq!(depth, 0.25);
    // Red on the left, the blue of the cloth on the right.
    let made = details.images.values().next().unwrap();
    assert_eq!(made.pixels[..4], [0xB0, 0x2E, 0x26, 255]);
    assert_eq!(made.pixels[63 * 4..64 * 4], [0x3C, 0x44, 0xAA, 255]);
}

#[test]
fn a_map_shows_its_picture_on_one_side_of_the_paper() {
    let mut font = made_up();
    let mut sources = sources_with(&mut font, &image, &no_blocks);
    sources.map = &|id| (id == 5).then(|| "world/map/5".to_string());
    for (id, back) in [(5, false), (5, true), (6, false)] {
        let parts = map_sheet(Some(id), 8.0, back, &mut Images::default(), &sources).unwrap();
        let own: Vec<usize> = (0..parts.len())
            .filter(|&i| parts[i].model_faces().any(|f| f.image != PAPER))
            .collect();
        let want = if id == 5 {
            vec![usize::from(back)]
        } else {
            Vec::new()
        };
        assert_eq!(own, want);
    }
}
