//! Our tables of boxes against the faces measured from the game.
//!
//! Runs when `LUMLITH_JAVA` is set and the measured lists lie under `out/`, which is not part of
//! the repository. One line per face: layer, part, number of the box, the box, then four
//! corners `x y z u v`.

use std::collections::BTreeMap;
use std::path::Path;

use java::special::{self, LayerFace};

/// The lists and the layers each is taken for.
const LISTS: [(&str, &[&str]); 2] = [
    (
        "out/v12/facts/run-26.4.1/shapes.tsv",
        &[
            "chest",
            "double_chest_left",
            "double_chest_right",
            "shulker_box",
            "decorated_pot_base",
            "decorated_pot_sides",
            "skeleton_skull",
            "wither_skeleton_skull",
            "zombie_head",
            "creeper_head",
            "piglin_head",
            "dragon_skull",
            "player_head",
            "copper_golem",
            "copper_golem_running",
            "copper_golem_sitting",
            "copper_golem_star",
            "standing_banner",
            "wall_banner",
            "standing_banner#flag",
            "wall_banner#flag",
            "bell",
            "book",
            "conduit#shell",
        ],
    ),
    (
        "out/v12/facts/run-26.1.2/shapes.tsv",
        &[
            "bed_head",
            "bed_foot",
            "sign/standing",
            "sign/wall",
            "hanging_sign/wall",
            "hanging_sign/ceiling",
            "hanging_sign/ceiling_middle",
        ],
    ),
];

type Face = [[f32; 5]; 4];

fn read(path: &str) -> Option<String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| std::fs::read_to_string(dir.join(path)).ok())
}

/// The layer a measured name stands for; signs of all woods have the oak's shape.
fn ours(name: &str) -> String {
    let name = name.strip_suffix("#main").unwrap_or(name);
    let words: Vec<&str> = name.split('/').collect();
    match words[..] {
        ["sign", kind, _] => format!("sign/{kind}"),
        ["hanging_sign", _, kind] => format!("hanging_sign/{kind}"),
        _ => name.to_string(),
    }
}

/// The most any corner of `a` is from its best partner in `b`.
fn missed(a: &Face, b: &Face) -> f32 {
    a.iter()
        .map(|p| {
            b.iter()
                .map(|q| (0..5).map(|k| (p[k] - q[k]).abs()).fold(0.0, f32::max))
                .fold(f32::MAX, f32::min)
        })
        .fold(0.0, f32::max)
}

/// How far two faces are apart, both ways: a face without area must not pass for a whole one.
fn apart(ours: &LayerFace, theirs: &Face) -> f32 {
    let mine: Face = std::array::from_fn(|i| {
        let ([x, y, z], [u, v]) = (ours.corners[i], ours.uvs[i]);
        [x, y, z, u, v]
    });
    missed(&mine, theirs).max(missed(theirs, &mine))
}

#[test]
fn the_tables_give_the_measured_faces() {
    if std::env::var_os("LUMLITH_JAVA").is_none() {
        eprintln!("LUMLITH_JAVA is not set: skipped");
        return;
    }
    let (mut faces, mut corners_off, mut used) = (0, 0, Vec::new());
    for (path, wanted) in LISTS {
        let Some(list) = read(path) else {
            eprintln!("no {path}: skipped");
            return;
        };
        // Per measured layer its faces.
        let mut measured: BTreeMap<&str, Vec<Face>> = BTreeMap::new();
        for line in list.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            let face: Face = std::array::from_fn(|i| {
                let mut numbers = fields[4 + i].split(' ').map(|n| n.parse().unwrap());
                std::array::from_fn(|_| numbers.next().unwrap())
            });
            measured.entry(fields[0]).or_default().push(face);
        }
        for (name, theirs) in measured {
            let layer = ours(name);
            if !wanted.contains(&layer.as_str()) {
                continue;
            }
            let mut mine = special::faces(&layer).expect("a layer of the list");
            assert_eq!(mine.len(), theirs.len(), "{name}: number of faces");
            for face in &theirs {
                faces += 1;
                let (at, off) = mine
                    .iter()
                    .map(|m| apart(m, face))
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("as many faces as measured");
                if off > 0.001 {
                    println!("{name}: off by {off}: {face:?}");
                    corners_off += 4;
                }
                mine.swap_remove(at);
            }
            used.push(layer);
        }
    }
    used.sort();
    used.dedup();
    let unused: Vec<&str> = special::layers()
        .filter(|l| !used.iter().any(|u| u == l))
        .collect();
    println!(
        "faces checked {faces}, layers used {} of {}",
        used.len(),
        special::layers().count()
    );
    println!("corners in faces off by more than 0.001: {corners_off}");
    assert!(
        unused.is_empty(),
        "layers without a measured one: {unused:?}"
    );
    assert_eq!(corners_off, 0);
}
