use world::{BlockState, PropValue};

use super::assemble::{Placed, placed, square};
use super::kinds::{additions, pieces};
use super::model;
use crate::GameFiles;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

fn state(name: &str, properties: &[(&str, &str)]) -> BlockState {
    let properties = properties
        .iter()
        .map(|&(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

fn sides(name: &str, properties: &[(&str, &str)]) -> Vec<Placed> {
    let state = state(name, properties);
    placed(&pieces(&state, &|_| true).expect("a shape"))
}

/// The lowest and highest corner of the sides that are taken.
fn bounds<'a>(sides: impl IntoIterator<Item = &'a Placed>) -> ([f32; 3], [f32; 3]) {
    let corners: Vec<[f32; 3]> = sides.into_iter().flat_map(|s| s.corners).collect();
    assert!(!corners.is_empty());
    (
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(f32::MAX, f32::min)),
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(f32::MIN, f32::max)),
    )
}

fn part<'a>(sides: &'a [Placed], name: &'a str) -> impl Iterator<Item = &'a Placed> {
    sides.iter().filter(move |s| s.part == name)
}

fn middle((low, high): ([f32; 3], [f32; 3])) -> [f32; 3] {
    std::array::from_fn(|k| (low[k] + high[k]) / 2.0)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// The four directions with the axis they lie on and the sign along it.
const AROUND: [(&str, usize, f32); 4] = [
    ("south", 2, 1.0),
    ("west", 0, -1.0),
    ("north", 2, -1.0),
    ("east", 0, 1.0),
];

/// The side of the cell in this direction, as a coordinate on its axis.
fn border(sign: f32) -> f32 {
    8.0 + 8.0 * sign
}

#[test]
fn a_chest_has_its_lock_in_front() {
    for (facing, axis, sign) in AROUND {
        let sides = sides("chest", &[("facing", facing)]);
        let lock = middle(bounds(part(&sides, "lock")));
        assert!(near(lock[axis], 8.0 + 7.5 * sign), "{facing}: {lock:?}");
        assert!(near(lock[2 - axis], 8.0), "{facing}: {lock:?}");
    }
}

#[test]
fn the_halves_of_a_large_chest_join() {
    // The left half's partner lies a quarter turn clockwise from where the chest faces.
    for (i, (facing, _, _)) in AROUND.into_iter().enumerate() {
        let (_, axis, sign) = AROUND[(i + 1) % 4];
        for (kind, towards) in [("left", sign), ("right", -sign)] {
            let sides = sides("chest", &[("facing", facing), ("type", kind)]);
            let (low, high) = bounds(&sides);
            let reached = if towards > 0.0 { high } else { low };
            assert!(near(reached[axis], border(towards)), "{facing} {kind}");
        }
    }
}

#[test]
fn a_shulker_box_points_where_it_faces() {
    let all = [("up", 1, 1.0), ("down", 1, -1.0)]
        .into_iter()
        .chain(AROUND);
    for (facing, axis, sign) in all {
        let sides = sides("red_shulker_box", &[("facing", facing)]);
        let (low, high) = bounds(&sides);
        assert_eq!((low, high), ([0.0; 3], [16.0; 3]), "{facing}");
        let base = middle(bounds(part(&sides, "base")));
        let lid = middle(bounds(part(&sides, "lid")));
        assert!((lid[axis] - base[axis]) * sign > 0.0, "{facing}");
        assert!(near(base[axis], 8.0 - 4.0 * sign), "{facing}: {base:?}");
    }
}

#[test]
fn banners_stand_and_hang() {
    let standing = sides("red_banner", &[("rotation", "0")]);
    let (low, high) = bounds(&standing);
    assert!(
        near(low[1], 0.0) && near(high[1], 29.333),
        "{low:?} {high:?}"
    );
    for (facing, axis, sign) in AROUND {
        let wall = sides("red_wall_banner", &[("facing", facing)]);
        let (low, high) = bounds(&wall);
        // The wall is behind.
        let gap = if sign > 0.0 {
            low[axis]
        } else {
            16.0 - high[axis]
        };
        assert!((0.0..0.5).contains(&gap), "{facing}: {gap}");
    }
}

#[test]
fn a_head_looks_along_its_rotation() {
    for (rotation, axis, sign) in [
        ("0", 2, -1.0),
        ("4", 0, 1.0),
        ("8", 2, 1.0),
        ("12", 0, -1.0),
    ] {
        let sides = sides("skeleton_skull", &[("rotation", rotation)]);
        // The face is the second square of the second row of the picture.
        let face: Vec<&Placed> = sides
            .iter()
            .filter(|s| {
                s.uvs
                    .iter()
                    .all(|[u, v]| (0.125..=0.25).contains(u) && *v >= 0.25)
            })
            .collect();
        assert_eq!(face.len(), 1);
        let at = middle(bounds(face));
        assert!(near(at[axis], 8.0 + 4.0 * sign), "{rotation}: {at:?}");
    }
    let wall = sides("zombie_wall_head", &[("facing", "east")]);
    let (low, high) = bounds(part(&wall, "head"));
    assert_eq!((low, high), ([0.0, 4.0, 4.0], [8.0, 12.0, 12.0]));
}

#[test]
fn the_dragon_has_its_mouth_open() {
    let sides = sides("dragon_head", &[("rotation", "0")]);
    let corners: Vec<[f32; 3]> = part(&sides, "jaw").flat_map(|s| s.corners).collect();
    // The box is 9 wide, 3 high and 12 long, hinged at its back (z = 2), and faces north.
    // Turned by 0.2 radians about the hinge, its front has come down.
    let expected = [
        [2.99, 2.0],      // top, back
        [0.0498, 2.596],  // bottom, back
        [0.606, -9.761],  // top, front
        [-2.334, -9.165], // bottom, front
    ];
    for [y, z] in expected {
        for x in [3.5, 12.5] {
            let found = |c: &[f32; 3]| near(c[0], x) && near(c[1], y) && near(c[2], z);
            assert!(corners.iter().any(found), "{x} {y} {z}: {corners:?}");
        }
    }
    let known = |c: &[f32; 3]| {
        expected
            .iter()
            .any(|&[y, z]| near(c[1], y) && near(c[2], z))
    };
    assert!(corners.iter().all(known), "{corners:?}");
}

#[test]
fn a_pot_has_four_sides() {
    // For a pot facing north the front is south and the left west.
    for (turn, facing) in ["north", "east", "south", "west"].into_iter().enumerate() {
        let sides = sides("decorated_pot", &[("facing", facing)]);
        // Directions clockwise from north.
        let at = |i: usize| [(2, 1.0), (0, 15.0), (2, 15.0), (0, 1.0)][i % 4];
        for (name, i) in [("back", 0), ("right", 1), ("front", 2), ("left", 3)] {
            let (axis, plane) = at(i + turn);
            let (low, high) = bounds(part(&sides, name));
            assert!(
                near(low[axis], plane) && near(high[axis], plane),
                "{facing} {name}: {low:?} {high:?}"
            );
        }
    }
}

#[test]
fn the_halves_of_a_bed_join() {
    for (facing, axis, sign) in AROUND {
        for (half, outer) in [("head", sign), ("foot", -sign)] {
            let sides = sides("red_bed", &[("facing", facing), ("part", half)]);
            let (low, high) = bounds(part(&sides, "main"));
            assert_eq!((low, high), ([0.0, 3.0, 0.0], [16.0, 9.0, 16.0]));
            // The legs stand at the end away from the other half.
            for leg in ["left_leg", "right_leg"] {
                let (low, high) = bounds(part(&sides, leg));
                let reached = if outer > 0.0 { high } else { low };
                assert!(near(reached[axis], border(outer)), "{facing} {half} {leg}");
                assert!(near(low[1], 0.0) && near(high[1], 3.0));
            }
        }
    }
}

#[test]
fn the_books_lie_on_the_desk_and_float() {
    let has = |_: &str| true;
    let lectern = state("lectern", &[("facing", "north"), ("has_book", "true")]);
    let open = placed(&additions(&lectern, &has).unwrap());
    let (low, high) = bounds(&open);
    assert!(low[0] >= 0.0 && high[0] <= 16.0, "{low:?} {high:?}");
    assert!(low[1] > 11.0 && high[1] < 24.0, "{low:?} {high:?}");
    // The far end is the higher one.
    let cover: Vec<&Placed> = part(&open, "right_lid").collect();
    let corners: Vec<[f32; 3]> = cover.iter().flat_map(|s| s.corners).collect();
    let height = |far: bool| {
        corners
            .iter()
            .filter(|c| (c[2] > 9.0) == far)
            .map(|c| c[1])
            .sum::<f32>()
            / corners.iter().filter(|c| (c[2] > 9.0) == far).count() as f32
    };
    assert!(height(true) > height(false));
    let table = state("enchanting_table", &[]);
    let closed = placed(&additions(&table, &has).unwrap());
    let (low, high) = bounds(&closed);
    assert!(low[1] > 12.0 && high[1] < 24.0, "{low:?} {high:?}");
    assert!(low[0] >= 0.0 && high[0] <= 16.0 && low[2] >= 0.0 && high[2] <= 16.0);
    assert!(additions(&state("lectern", &[]), &has).is_none());
}

#[test]
fn a_statue_stands_on_the_ground_in_every_pose() {
    for pose in ["standing", "running", "sitting", "star"] {
        let sides = sides("copper_golem_statue", &[("copper_golem_pose", pose)]);
        let (low, high) = bounds(&sides);
        assert!(low[1].abs() < 0.5, "{pose}: {low:?}");
        assert!(high[1] > 15.0 && high[1] < 26.0, "{pose}: {high:?}");
    }
}

#[test]
fn a_statue_takes_the_picture_by_either_name() {
    let statue = state("exposed_copper_golem_statue", &[]);
    let older = "entity/copper_golem/exposed_copper_golem";
    let newer = "entity/copper_golem/copper_golem_exposed";
    for there in [older, newer] {
        let found = pieces(&statue, &|key| key == there).unwrap();
        assert_eq!(found[0].image, there);
    }
}

#[test]
fn a_turned_face_is_no_box() {
    // The top of a skull turned by 45 degrees still looks up, but spans no box.
    let sides = sides("skeleton_skull", &[("rotation", "2")]);
    assert!(
        sides.iter().all(
            |s| square(&s.corners).is_none_or(|(to, ..)| { blocks::surface::plane(to).0 != 1 })
        )
    );
}

/// How many faces a skeleton's skull has with a picture that is solid but for the alpha 0
/// pixels in the square of this size on its underside.
fn skull_faces(name: &str, hole: u32) -> usize {
    let dir = TempDir::new(name);
    let pixels: Vec<[u8; 4]> = (0..32 * 64u32)
        .map(|i| {
            let (x, y) = (i % 64, i / 64);
            // The underside is the second cap, 8 x 8 texels from (16, 0).
            let clear = (17..17 + hole).contains(&x) && (1..1 + hole).contains(&y);
            [200, 200, 200, if clear { 0 } else { 255 }]
        })
        .collect();
    let jar = dir.path().join("game.jar");
    let entries = [
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        Entry::stored(
            "assets/minecraft/textures/entity/skeleton/skeleton.png",
            &rgba_png(64, 32, &pixels),
        ),
    ];
    std::fs::write(&jar, archive(&entries)).unwrap();
    let files = GameFiles::open(&jar).unwrap();
    let skull = state("skeleton_skull", &[("rotation", "0")]);
    let (_, built) = model(&files, &skull).expect("a shape");
    built.parts.iter().map(|p| p.model_faces().count()).sum()
}

#[test]
fn a_head_with_a_hole_has_insides() {
    assert_eq!(skull_faces("whole-skull", 0), 6);
    // The five other sides are seen from inside; the holed one needs no inside.
    assert_eq!(skull_faces("holed-skull", 6), 11);
}

#[test]
fn a_banner_key_says_colour_and_patterns() {
    let patterns = [
        ("cross".to_string(), "black".to_string()),
        ("gone".to_string(), "red".to_string()),
    ];
    let key = super::banner::key("red", &patterns, &|k| !k.ends_with("gone"));
    assert_eq!(key, "lumlith:banner/red/cross:black");
}

#[test]
fn older_games_pictures_of_a_head_and_of_sherds() {
    let pictures = |state: &BlockState, there: &[&str]| -> Vec<String> {
        let has = |key: &str| there.contains(&key);
        let pieces = pieces(state, &has).expect("a shape");
        pieces.into_iter().map(|p| p.image).collect()
    };
    let head = state("player_head", &[]);
    let old = pictures(&head, &["entity/steve"]);
    assert_eq!(old, ["entity/steve"]);
    let new = pictures(&head, &["entity/player/wide/steve", "entity/steve"]);
    assert_eq!(new, ["entity/player/wide/steve"]);

    let sherds = crate::things::Data::Pot {
        sherds: [Some("skull_pottery_sherd".to_owned()), None, None, None],
    };
    let data = sherds.to_text();
    let pot = state("decorated_pot", &[(crate::things::DATA, data.as_str())]);
    let old = "entity/decorated_pot/pottery_pattern_skull";
    assert_eq!(pictures(&pot, &[old])[1], old);
    let new = "entity/decorated_pot/skull_pottery_pattern";
    assert_eq!(pictures(&pot, &[])[1], new);
}

#[test]
fn chests_and_banners_from_pictures_before_1_15() {
    let dir = TempDir::new("before-1-15");
    // Every pixel says where it is, in a single chest's picture and in a large one's.
    let numbered = |width: u32| {
        let pixels: Vec<[u8; 4]> = (0..width * 64)
            .map(|i| [(i % width) as u8, (i / width) as u8, 0, 255])
            .collect();
        rgba_png(width, 64, &pixels)
    };
    // Black where the mask does not show, white where it does.
    let mask = rgba_png(2, 1, &[[0, 0, 0, 255], [255; 4]]);
    let t = "assets/minecraft/textures/entity";
    let jar = dir.path().join("game.jar");
    let entries = [
        Entry::stored("version.json", &version_json("1.14", 1952, true)),
        Entry::stored(&format!("{t}/chest/normal.png"), &numbered(64)),
        Entry::stored(&format!("{t}/chest/normal_double.png"), &numbered(128)),
        Entry::stored(
            &format!("{t}/banner_base.png"),
            &rgba_png(2, 1, &[[200, 200, 200, 255]; 2]),
        ),
        Entry::stored(
            &format!("{t}/banner/base.png"),
            &rgba_png(2, 1, &[[255; 4]; 2]),
        ),
        Entry::stored(&format!("{t}/banner/cross.png"), &mask),
    ];
    std::fs::write(&jar, archive(&entries)).unwrap();
    let files = GameFiles::open(&jar).unwrap();

    let chest = state("chest", &[("facing", "north"), ("type", "left")]);
    let has = |key: &str| files.has_texture(key);
    let key = pieces(&chest, &has).expect("a shape").remove(0).image;
    assert_eq!(key, "lumlith:chest/normal_left");
    assert!(files.has_texture(&key));
    let at = |key: &str, x: usize, y: usize| {
        let image = files.texture(key).unwrap();
        let start = (y * image.width as usize + x) * 4;
        [image.pixels[start], image.pixels[start + 1]]
    };
    // The top of the lid of a single chest is the old bottom, upside down.
    assert_eq!(at("lumlith:chest/normal", 14, 0), [28, 13]);
    // Its front, at (14, 14), is the old back, turned half around.
    assert_eq!(at("lumlith:chest/normal", 14, 14), [55, 18]);
    // The halves take the two parts of the large one.
    assert_eq!(at("lumlith:chest/normal_left", 14, 0), [59, 13]);
    assert_eq!(at("lumlith:chest/normal_right", 14, 0), [44, 13]);

    let banner = files.texture("lumlith:banner/white/cross:black").unwrap();
    let cloth = [0xF9, 0xFF, 0xFE].map(|c| (200 * c / 255) as u8);
    assert_eq!(banner.pixels[..3], cloth);
    let black = [0x1Du32, 0x1D, 0x21].map(|c| (200 * c / 255) as u8);
    assert_eq!(banner.pixels[4..7], black);
}
