//! Caches of one world under two games, on a Java world and games built here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use map::{MapLevel, TileKey};
use world::{Dimension, WorldSource};

use crate::{
    Device, Folders, ISO_BUDGET, IsoSettings, JobState, MapJob, OpenWorld, Packs, Tile,
    TileSettings, Tints, scan_start, with_iso_tiles, with_map_tiles,
};

/// A folder of its own for one test, removed afterwards.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-stamp-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The CRC-32 that zip and gzip files record.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

/// A zip archive of stored entries.
fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut table) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        // The fields both headers share, from the flags to the length of the extra part.
        let mut shared = [0u8; 8].to_vec();
        shared.extend(crc32(data).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((name.len() as u16).to_le_bytes());
        shared.extend([0; 2]);
        table.extend(b"PK\x01\x02");
        table.extend([20, 0, 20, 0]);
        table.extend(&shared);
        table.extend([0; 10]);
        table.extend((out.len() as u32).to_le_bytes());
        table.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend([20, 0]);
        out.extend(&shared);
        out.extend(name.as_bytes());
        out.extend(data);
    }
    let start = out.len() as u32;
    out.extend(&table);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((table.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn png(side: u32, colour: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(side, side, image::Rgba(colour));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// A jar of a game with stone, and with the fence as a thin post if `fence`; without it the
/// fence is a block the game does not have.
fn jar(dir: &Temp, path: &str, id: &str, data_version: u32, fence: bool) -> PathBuf {
    let version = format!(r#"{{"id":"{id}","world_version":{data_version},"stable":true}}"#);
    let mut entries = vec![("version.json".to_string(), version.into_bytes())];
    let mut add = |name: &str, data: Vec<u8>| {
        entries.push((format!("assets/minecraft/{name}"), data));
    };
    add("textures/colormap/grass.png", png(256, [90, 160, 60, 255]));
    add(
        "textures/colormap/foliage.png",
        png(256, [60, 140, 40, 255]),
    );
    let mut block = |name: &str, from: [u8; 3], to: [u8; 3], colour: [u8; 4]| {
        let face = r##"{"texture":"#all"}"##;
        let faces: Vec<String> = ["down", "up", "north", "south", "west", "east"]
            .iter()
            .map(|side| format!(r#""{side}":{face}"#))
            .collect();
        let model = format!(
            r#"{{"textures":{{"all":"block/{name}"}},"elements":[{{"from":{from:?},"to":{to:?},"faces":{{{}}}}}]}}"#,
            faces.join(",")
        );
        let states = format!(r#"{{"variants":{{"":{{"model":"block/{name}"}}}}}}"#);
        add(&format!("blockstates/{name}.json"), states.into_bytes());
        add(&format!("models/block/{name}.json"), model.into_bytes());
        add(&format!("textures/block/{name}.png"), png(16, colour));
    };
    block("stone", [0, 0, 0], [16, 16, 16], [120, 120, 120, 255]);
    if fence {
        block("oak_fence", [6, 0, 6], [10, 16, 10], [200, 40, 40, 255]);
    }
    dir.write(path, &zip(&entries))
}

/// An NBT tag of `kind` with its name, and then its value.
fn tag(kind: u8, name: &str, value: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend((name.len() as u16).to_be_bytes());
    out.extend(name.as_bytes());
    out.extend(value);
    out
}

fn string(value: &str) -> Vec<u8> {
    [&(value.len() as u16).to_be_bytes()[..], value.as_bytes()].concat()
}

/// A Java world of one chunk: a layer of stone and a layer of fences on it.
fn java_world(dir: &Temp) -> PathBuf {
    let version = tag(3, "DataVersion", &3700i32.to_be_bytes());
    let data = tag(10, "Data", &[&version[..], &[0]].concat());
    let level = tag(10, "", &[&data[..], &[0]].concat());
    // A gzip file of one stored block.
    let mut gzip = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0, 1];
    gzip.extend((level.len() as u16).to_le_bytes());
    gzip.extend((!(level.len() as u16)).to_le_bytes());
    gzip.extend(&level);
    gzip.extend(crc32(&level).to_le_bytes());
    gzip.extend((level.len() as u32).to_le_bytes());
    dir.write("w/level.dat", &gzip);

    // The palette, a list of three compounds, and four bits for each block.
    let mut palette = vec![10];
    palette.extend(3i32.to_be_bytes());
    for name in ["minecraft:air", "minecraft:stone", "minecraft:oak_fence"] {
        palette.extend(tag(8, "Name", &string(name)));
        palette.push(0);
    }
    let mut longs = 256i32.to_be_bytes().to_vec();
    for i in 0..256 {
        let layer: u64 = match i / 16 {
            0 => 0x1111_1111_1111_1111,
            1 => 0x2222_2222_2222_2222,
            _ => 0,
        };
        longs.extend(layer.to_be_bytes());
    }
    let states = [
        tag(9, "palette", &palette),
        tag(12, "data", &longs),
        vec![0],
    ]
    .concat();
    let section = [tag(1, "Y", &[0]), tag(10, "block_states", &states), vec![0]].concat();
    let mut sections = vec![10];
    sections.extend(1i32.to_be_bytes());
    sections.extend(section);
    let chunk = [
        version,
        tag(3, "xPos", &0i32.to_be_bytes()),
        tag(3, "zPos", &0i32.to_be_bytes()),
        tag(8, "Status", &string("minecraft:full")),
        tag(9, "sections", &sections),
        vec![0],
    ]
    .concat();
    let chunk = tag(10, "", &chunk);

    // A region file with the chunk, uncompressed, after the two tables.
    let mut region = vec![0u8; 8192];
    region.extend((chunk.len() as u32 + 1).to_be_bytes());
    region.push(3);
    region.extend(&chunk);
    region.resize(region.len().next_multiple_of(4096), 0);
    let sectors = (region.len() / 4096 - 2) as u32;
    region[..4].copy_from_slice(&((2 << 8) | sectors).to_be_bytes());
    region[4099] = 1;
    dir.write("w/region/r.0.0.mca", &region);
    dir.0.join("w")
}

/// One game, opened.
struct Game {
    packs: Packs,
    tints: Tints,
}

impl Game {
    fn new(jar: PathBuf) -> Game {
        let folders = Folders {
            java_dir: Some(jar),
            ..Folders::default()
        };
        let packs = folders.open_java(None).unwrap();
        let tints = packs.load_tints().unwrap();
        Game { packs, tints }
    }
}

/// The world, the two games and the folder that holds it all.
struct Setup {
    dir: Temp,
    opened: OpenWorld,
    old: Game,
    new: Game,
}

impl Setup {
    fn new(tag: &str) -> Setup {
        let dir = Temp::new(tag);
        let world = java_world(&dir);
        let opened = Folders::default()
            .open_world(world.to_str().unwrap())
            .unwrap();
        let old = Game::new(jar(&dir, "old.jar", "1.20.4", 3700, false));
        let new = Game::new(jar(&dir, "new.jar", "1.20.5", 3800, true));
        Setup {
            dir,
            opened,
            old,
            new,
        }
    }

    /// Draws with A and B in turn in one folder: each picture is that of a fresh folder, and the
    /// same game a second time scans nothing. `draw` gives the picture and the regions scanned.
    fn in_turn<P: PartialEq>(&self, draw: impl Fn(&Game, &Path) -> (P, u64)) {
        let (old, scanned) = draw(&self.old, &self.dir.0.join("fresh-old"));
        assert!(scanned > 0);
        let (new, _) = draw(&self.new, &self.dir.0.join("fresh-new"));
        assert!(old != new, "the games draw the world alike");
        let shared = self.dir.0.join("shared");
        for (game, fresh) in [
            (&self.old, &old),
            (&self.new, &new),
            (&self.old, &old),
            (&self.new, &new),
        ] {
            let (picture, scanned) = draw(game, &shared);
            assert!(picture == *fresh, "a stale picture");
            assert!(scanned > 0);
            let (again, scanned) = draw(game, &shared);
            assert!(again == *fresh);
            assert_eq!(scanned, 0);
        }
    }
}

/// `None` without a graphics card.
fn gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(gpu) => Some(gpu),
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn a_map_is_only_taken_from_the_game_it_was_made_with() {
    let setup = Setup::new("map");
    setup.in_turn(|game, cache| {
        let job = MapJob {
            dim: Dimension::Overworld,
            start: scan_start(Dimension::Overworld, None),
            area: None,
            blocks_per_pixel: 1,
            pixels_per_block: 16,
            shade: None,
            biome_colours: false,
            empty: map::Empty::Transparent,
            column_tints: true,
            tint_colours: game.tints.colours("plains").unwrap(),
            cache_dir: Some(cache.to_path_buf()),
            threads: None,
            device: Device::Cpu,
        };
        let drawing = job
            .draw(
                &setup.opened,
                &game.packs,
                &game.tints,
                &JobState::default(),
            )
            .unwrap()
            .unwrap();
        (drawing.image.rgb, drawing.scanned as u64)
    });
}

#[test]
fn map_tiles_are_only_taken_from_the_game_they_were_made_with() {
    let Some(gpu) = gpu() else { return };
    let setup = Setup::new("tiles");
    let level = MapLevel::new(1, 16).unwrap();
    let key = TileKey { level, x: 0, z: 0 };
    setup.in_turn(|game, cache| {
        let settings = TileSettings {
            dim: Dimension::Overworld,
            start: scan_start(Dimension::Overworld, None),
            shade: None,
            empty: map::Empty::Transparent,
            column_tints: true,
            tint_colours: game.tints.colours("plains").unwrap(),
            cache_dir: Some(cache.to_path_buf()),
            threads: None,
        };
        with_map_tiles(
            &setup.opened,
            &game.packs,
            &game.tints,
            &gpu,
            &settings,
            |tiles| {
                while tiles.step(&[key], Duration::MAX).unwrap().missing > 0 {}
                let Tile::Finished(Some(tile)) = tiles.tile(key) else {
                    panic!("no tile");
                };
                (tiles.read_tile(&tile).unwrap(), tiles.stats().scanned)
            },
        )
        .unwrap()
    });
}

#[test]
fn isometric_tiles_are_only_taken_from_the_game_they_were_made_with() {
    let Some(gpu) = gpu() else { return };
    let setup = Setup::new("iso");
    let level = MapLevel::new(1, 4).unwrap();
    // The tiles around the chunk.
    let [u, v] = crate::IsoPlane::new(45.0).to_plane([8.0, 1.0, 8.0]);
    let at = |p: f64| (p * 4.0 / 512.0).floor() as i32;
    let wanted: Vec<TileKey> = (-1..=0)
        .flat_map(|z| {
            (-1..=0).map(move |x| TileKey {
                level,
                x: at(u) + x,
                z: at(v) + z,
            })
        })
        .collect();
    setup.in_turn(|game, cache| {
        let settings = IsoSettings {
            dim: Dimension::Overworld,
            cut: None,
            yaw: 45.0,
            light: trace::PathSettings::default(),
            samples: 0,
            clean: true,
            cache_dir: Some(cache.to_path_buf()),
            sun_turn: 0,
            flat: false,
            fancy: false,
            budget: ISO_BUDGET,
            threads: None,
        };
        with_iso_tiles(
            &setup.opened,
            &game.packs,
            &game.tints,
            &gpu,
            &settings,
            |tiles| {
                let step = Duration::from_millis(30);
                // The first scan is of the view's side alone; the file is written once the
                // other sides are there too, after the tiles.
                let stamp = game.packs.cache_stamp(setup.opened.source()).unwrap();
                let file = iso::IsoCache::new(cache, stamp, None, iso::MARGIN);
                let region = world::RegionPos { x: 0, z: 0 };
                while tiles.step(&wanted, step).unwrap().unfinished > 0
                    || file.load(Dimension::Overworld, region).is_none()
                {}
                let picture: Vec<_> = wanted
                    .iter()
                    .map(|&k| tiles.read_tile(k).unwrap())
                    .collect();
                (picture, tiles.stats().scanned)
            },
        )
        .unwrap()
    });
}

#[test]
fn a_java_stamp_follows_the_version_not_the_place() {
    let dir = Temp::new("java-stamp");
    let stamp = |path, id, version| Game::new(jar(&dir, path, id, version, false)).packs.stamp;
    let first = stamp("a/game.jar", "1.20.4", 3700);
    assert_eq!(first, stamp("b/c/copy.jar", "1.20.4", 3700));
    assert_ne!(first, stamp("d/game.jar", "1.20.5", 3800));
}

#[test]
fn a_bedrock_stamp_follows_the_version_not_the_place() {
    let dir = Temp::new("bedrock-stamp");
    let stamp = |root: &str, version: Option<&str>, stone: &str| {
        let packs = format!("{root}/data/resource_packs");
        let blocks = format!(r#"{{"stone":{{"textures":"{stone}"}}}}"#);
        dir.write(&format!("{packs}/vanilla/blocks.json"), blocks.as_bytes());
        if let Some(version) = version {
            let manifest = format!(r#"<Package><Identity Version="{version}"/></Package>"#);
            dir.write(&format!("{root}/appxmanifest.xml"), manifest.as_bytes());
        }
        let folders = Folders {
            packs_dir: Some(dir.0.join(packs)),
            ..Folders::default()
        };
        folders.open_packs().unwrap().stamp
    };
    let first = stamp("a", Some("1.0.100.0"), "stone");
    assert_eq!(first, stamp("b/c", Some("1.0.100.0"), "stone"));
    assert_ne!(first, stamp("d", Some("1.0.101.0"), "stone"));
    // A packs folder of its own, without the game's manifest.
    let bare = stamp("e", None, "stone");
    assert_eq!(bare, stamp("f", None, "stone"));
    assert_ne!(bare, stamp("g", None, "rock"));
}

#[test]
fn a_world_without_a_stamp_has_no_cache() {
    let dir = Temp::new("no-stamp");
    let game = Game::new(jar(&dir, "game.jar", "1.20.4", 3700, false));
    let synthetic = world::SyntheticWorld::from_spec("synthetic:demo").unwrap();
    assert!(synthetic.stamp().is_none());
    assert_eq!(game.packs.cache_stamp(&synthetic), None);
}
