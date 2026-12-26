use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;
use crate::finish_removals;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let name = format!("lumlith-worldfile-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    /// Folders that unpack into this one.
    fn folders(&self) -> Folders {
        Folders {
            worlds_dir: Some(self.0.join("none")),
            snapshot_dir: Some(self.0.join("unpacked")),
            cache_dir: Some(self.0.join("cache")),
            ..Folders::default()
        }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_string()
    }

    /// What is left in the folder to unpack into.
    fn left(&self) -> Vec<String> {
        finish_removals();
        let Ok(entries) = fs::read_dir(self.0.join("unpacked")) else {
            return Vec::new();
        };
        entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        finish_removals();
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An entry of an archive made by hand, so that it can be wrong.
struct Made {
    name: String,
    data: Vec<u8>,
    declared: Option<u32>,
    crc: Option<u32>,
    day: u16,
    flags: u16,
    /// Unix mode, for links.
    mode: u32,
}

fn made(name: &str, data: &[u8]) -> Made {
    Made {
        name: name.to_string(),
        data: data.to_vec(),
        declared: None,
        crc: None,
        // 1 January 2020.
        day: (40 << 9) | (1 << 5) | 1,
        flags: 0,
        mode: 0,
    }
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// A zip file of stored entries.
fn zip(entries: &[Made]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let put = |to: &mut Vec<u8>, values: &[(u32, usize)]| {
        for &(value, bytes) in values {
            to.extend(&value.to_le_bytes()[..bytes]);
        }
    };
    for e in entries {
        let size = e.data.len() as u32;
        let declared = e.declared.unwrap_or(size);
        let crc = e.crc.unwrap_or_else(|| crc(&e.data));
        let common = [
            (u32::from(e.flags), 2),
            (0, 2),
            (0x6000, 2),
            (u32::from(e.day), 2),
            (crc, 4),
            (size, 4),
            (declared, 4),
            (e.name.len() as u32, 2),
            (0, 2),
        ];
        let at = out.len() as u32;
        put(&mut out, &[(0x0403_4B50, 4), (20, 2)]);
        put(&mut out, &common);
        out.extend(e.name.as_bytes());
        out.extend(&e.data);
        put(&mut central, &[(0x0201_4B50, 4), (3 << 8 | 20, 2), (20, 2)]);
        put(&mut central, &common);
        put(
            &mut central,
            &[(0, 2), (0, 2), (0, 2), (e.mode << 16, 4), (at, 4)],
        );
        central.extend(e.name.as_bytes());
    }
    let (at, length) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    let count = entries.len() as u32;
    let end = [(0x0605_4B50, 4), (0, 2), (0, 2), (count, 2), (count, 2)];
    put(&mut out, &end);
    put(&mut out, &[(length, 4), (at, 4), (0, 2)]);
    out
}

/// `data` as a gzip file of one stored block.
fn gzip(data: &[u8]) -> Vec<u8> {
    let length = data.len() as u16;
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF, 1];
    out.extend(length.to_le_bytes());
    out.extend((!length).to_le_bytes());
    out.extend(data);
    out.extend(crc(data).to_le_bytes());
    out.extend(u32::from(length).to_le_bytes());
    out
}

/// The `level.dat` of a Java world of this name.
fn level(name: &str) -> Vec<u8> {
    let tag = |kind: u8, name: &str| {
        let mut out = vec![kind];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out
    };
    let mut data = [tag(10, ""), tag(10, "Data"), tag(3, "DataVersion")].concat();
    data.extend(3700i32.to_be_bytes());
    data.extend(tag(8, "LevelName"));
    data.extend((name.len() as u16).to_be_bytes());
    data.extend(name.as_bytes());
    data.extend([0, 0]);
    gzip(&data)
}

/// A region file that lists no chunk.
fn region() -> Vec<u8> {
    vec![0; 8192]
}

/// The entries of a Java world in `dir` of the archive.
fn java(dir: &str, name: &str) -> Vec<Made> {
    vec![
        made(&format!("{dir}level.dat"), &level(name)),
        made(&format!("{dir}region/r.0.0.mca"), &region()),
    ]
}

/// The entries of something a list takes for a Bedrock world.
fn bedrock(dir: &str, name: &str) -> Vec<Made> {
    vec![
        made(&format!("{dir}level.dat"), b"x"),
        made(&format!("{dir}levelname.txt"), name.as_bytes()),
        made(&format!("{dir}db/CURRENT"), b"x"),
    ]
}

/// The relative paths of all files under `dir`, sorted.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path.strip_prefix(base).unwrap();
                out.push(rel.to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn unpacked(world: &crate::OpenWorld) -> PathBuf {
    world.unpacked.as_ref().unwrap().0.clone()
}

#[test]
fn several_worlds_are_listed_and_named_in_the_error() {
    let tmp = Temp::new("several");
    let mut entries = java("A Java/", "Alpha");
    entries.extend(bedrock("deep\\er/town/", "Beta"));
    entries[0].day += 1;
    // Inside a world: no further world.
    entries.extend(java("A Java/inside/", "no"));
    let inner = zip(&java("", "Gamma"));
    entries.push(made("old.MCWORLD", &inner));
    let two = [java("one/", "D"), java("two/", "E")];
    entries.push(made(
        "more.mcworld",
        &zip(&two.into_iter().flatten().collect::<Vec<_>>()),
    ));
    let bytes = zip(&entries);
    let file = tmp.file("several.zip", &bytes);

    let list = tmp.folders().worlds_in_file(Path::new(&file)).unwrap();
    let seen: Vec<_> = list
        .worlds()
        .iter()
        .map(|w| (w.folder.as_str(), w.name.as_deref().unwrap(), w.edition))
        .collect();
    let j = Edition::Java;
    assert_eq!(
        seen,
        [
            ("A Java", "Alpha", j),
            ("town", "Beta", Edition::Bedrock),
            ("one", "D", j),
            ("two", "E", j),
            ("old", "Gamma", j),
        ]
    );
    let texts: Vec<_> = list.worlds().iter().map(|w| w.path.clone()).collect();
    assert_eq!(texts[1], PathBuf::from(text_of(&file, "deep/er/town")));
    assert_eq!(texts[2], PathBuf::from(text_of(&file, "more.mcworld/one")));
    let day = |w: &WorldEntry| w.changed.unwrap();
    let newer = day(&list.worlds()[0]).duration_since(day(&list.worlds()[1]));
    assert_eq!(newer.unwrap(), Duration::from_secs(86_400));
    drop(list);
    assert_eq!(tmp.left(), Vec::<String>::new());

    let error = tmp.folders().open_world(&file).unwrap_err().to_string();
    assert!(error.contains("holds 5 worlds"), "{error}");
    assert_eq!(error.lines().count(), 6, "{error}");
    assert!(error.lines().any(|l| l == text_of(&file, "old.MCWORLD")));
    let error = tmp.folders().open_world(&format!("{file}/more.mcworld"));
    let error = error.unwrap_err().to_string();
    assert!(error.contains("holds 2 worlds"), "{error}");
    for (text, name) in [
        ("A Java", "Alpha"),
        ("old.MCWORLD", "Gamma"),
        ("more.mcworld/two", "E"),
    ] {
        for text in [
            format!("{file}/{text}"),
            format!("{file}\\{text}\\").replace('/', "\\"),
        ] {
            let world = tmp.folders().open_world(&text).unwrap();
            assert_eq!(world.name().as_deref(), Some(name), "{text}");
            assert!(!world.changed_on_disk() && !world.from_snapshot());
        }
    }
    assert_eq!(crate::folder_name(&format!("{file}/old.MCWORLD")), "old");
    assert_eq!(crate::folder_name(&format!("{file}/A Java")), "A Java");
    let missing = format!("{file}/nothing");
    assert_eq!(
        tmp.folders().open_world(&missing).err(),
        Some(Error::NotAWorld(missing))
    );
    assert_eq!(tmp.left(), Vec::<String>::new());
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn many_worlds_are_cut_off_at_ten() {
    let tmp = Temp::new("many");
    let entries: Vec<Made> = (0..12)
        .flat_map(|i| java(&format!("w{i:02}/"), "n"))
        .collect();
    let file = tmp.file("many.zip", &zip(&entries));
    let error = tmp.folders().open_world(&file).unwrap_err().to_string();
    assert_eq!(error.lines().count(), 12, "{error}");
    assert!(error.ends_with("and 2 more"), "{error}");
}

#[test]
fn a_world_at_the_top_is_the_file_and_its_cache_stays() {
    let tmp = Temp::new("top");
    let mut entries = java("", "Top");
    entries.push(made("poi/r.0.0.mca", &region()));
    entries.push(made("playerdata/a.dat", b"x"));
    entries.push(made("data/map_0.dat", b"x"));
    entries.push(made("DIM1/entities/r.0.0.mca", &region()));
    let bytes = zip(&entries);
    let file = tmp.file("Top World.mcworld", &bytes);
    let folders = tmp.folders();
    let list = folders.worlds_in_file(Path::new(&file)).unwrap();
    assert_eq!(list.worlds()[0].folder, "Top World");
    assert_eq!(list.worlds()[0].path, PathBuf::from(&file));
    drop(list);
    assert_eq!(crate::folder_name(&file), "Top World");

    let world = folders.open_world(&file).unwrap();
    let dir = unpacked(&world);
    assert_eq!(
        tree(&dir),
        [
            "DIM1/entities/r.0.0.mca",
            "data/map_0.dat",
            "level.dat",
            "region/r.0.0.mca"
        ]
    );
    // The date of the entry, so that nothing tells of the time of unpacking.
    let time = fs::metadata(dir.join("level.dat"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(time < SystemTime::UNIX_EPOCH + Duration::from_secs(1_580_000_000));
    let cache = folders.map_cache(&file).unwrap();
    assert_eq!(folders.map_cache(&format!("{file}/")), Some(cache.clone()));
    let other = tmp.file("other.mcworld", &bytes);
    assert_ne!(folders.map_cache(&other), Some(cache));
    drop(world);
    assert_eq!(tmp.left(), Vec::<String>::new());
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn a_server_world_is_one_world() {
    let tmp = Temp::new("server");
    for new in [false, true] {
        let (over, nether, end) = if new {
            (
                "dimensions/minecraft/overworld/",
                "dimensions/minecraft/the_nether/",
                "dimensions/minecraft/the_end/",
            )
        } else {
            ("", "DIM-1/", "DIM1/")
        };
        let file = |name: String| made(&name, &region());
        let entries = vec![
            made("s/world/level.dat", &level("Server")),
            file(format!("s/world/{over}region/r.0.0.mca")),
            // Passed over for the one beside the world.
            file(format!("s/world/{nether}region/r.9.9.mca")),
            made("s/world_nether/level.dat", &level("Nether")),
            file("s/world_nether/region/r.5.5.mca".into()),
            file(format!("s/world_nether/{nether}region/r.1.1.mca")),
            file(format!("s/world_the_end/{end}region/r.2.2.mca")),
        ];
        let file = tmp.file(&format!("server-{new}.zip"), &zip(&entries));
        let list = tmp.folders().worlds_in_file(Path::new(&file)).unwrap();
        assert_eq!(list.worlds().len(), 1, "{list:?}");
        drop(list);
        let world = tmp.folders().open_world(&file).unwrap();
        let mut wanted = vec![
            "level.dat".to_string(),
            format!("{over}region/r.0.0.mca"),
            format!("{nether}region/r.1.1.mca"),
            format!("{end}region/r.2.2.mca"),
        ];
        wanted.sort();
        assert_eq!(tree(&unpacked(&world)), wanted);
        drop(world);
        assert_eq!(tmp.left(), Vec::<String>::new());
    }
}

#[test]
fn unsafe_names_and_links_are_refused() {
    let tmp = Temp::new("unsafe");
    let refused = |extra: Made| {
        let mut entries = java("w/", "n");
        entries.push(extra);
        let file = tmp.file("bad.zip", &zip(&entries));
        let error = tmp.folders().open_world(&file).unwrap_err().to_string();
        assert_eq!(tmp.left(), Vec::<String>::new(), "{error}");
        error
    };
    for name in [
        "w/region/../../escape",
        "w/..",
        "w//absolute",
        "w/C:/drive",
        "w\\region\\..\\escape",
        "w/region/NUL",
        "w/region/a?b",
    ] {
        let error = refused(made(name, b"x"));
        assert!(error.contains("may not be unpacked"), "{name}: {error}");
    }
    let mut link = made("w/region/r.1.1.mca", b"/etc");
    link.mode = 0o120_777;
    assert!(refused(link).contains("may not be unpacked"));
    let mut secret = made("w/region/r.1.1.mca", b"x");
    secret.flags = 1;
    assert!(refused(secret).contains("is protected by a password"));
    // Outside the world they are passed over.
    for name in ["../escape", "/absolute", "C:/drive", "other/.."] {
        let mut entries = java("w/", "n");
        entries.push(made(name, b"x"));
        let file = tmp.file("outside.zip", &zip(&entries));
        let opened = tmp.folders().open_world(&file);
        assert!(opened.is_ok(), "{name}: {opened:?}");
    }
    // Nor is a world looked for in such a folder.
    for dir in ["../w/", "/w/", "C:/w/"] {
        let file = tmp.file("away.zip", &zip(&java(dir, "n")));
        let error = tmp.folders().open_world(&file).unwrap_err().to_string();
        assert!(error.ends_with("holds no Minecraft world"), "{error}");
    }
    // A world at the top holds every entry.
    for name in ["../escape", "/absolute", "C:/drive"] {
        let mut entries = java("", "n");
        entries.push(made(name, b"x"));
        let file = tmp.file("top.zip", &zip(&entries));
        assert!(tmp.folders().open_world(&file).is_err(), "{name}");
    }
    assert_eq!(tmp.left(), Vec::<String>::new());
    assert!(!tmp.0.join("escape").exists());
}

#[test]
fn damaged_archives_leave_nothing() {
    let tmp = Temp::new("damaged");
    let fails = |name: &str, bytes: &[u8]| {
        let file = tmp.file(name, bytes);
        let error = tmp.folders().open_world(&file).unwrap_err().to_string();
        assert_eq!(tmp.left(), Vec::<String>::new(), "{error}");
        error
    };
    let with = |change: fn(&mut Made)| {
        let mut entries = java("", "n");
        change(&mut entries[1]);
        zip(&entries)
    };
    let error = fails("sum.zip", &with(|e| e.crc = Some(1)));
    assert!(error.contains("damaged at region/r.0.0.mca"), "{error}");
    let error = fails("long.zip", &with(|e| e.declared = Some(100)));
    assert!(error.contains("damaged at"), "{error}");
    let error = fails("short.zip", &with(|e| e.declared = Some(10_000)));
    assert!(error.contains("damaged at"), "{error}");
    for (name, bytes) in [("empty.zip", zip(&[])), ("x.rar", b"Rar!".to_vec())] {
        assert!(
            fails(name, &bytes).ends_with("holds no Minecraft world"),
            "{name}"
        );
    }
    for (name, bytes) in [("text.zip", &b"no archive"[..]), ("nothing.mcworld", b"")] {
        let error = fails(name, bytes);
        assert!(error.contains("damaged or not a zip file"), "{error}");
    }
}

#[test]
fn an_inner_file_that_cannot_be_read_hides_no_other_world() {
    let tmp = Temp::new("passed");
    let junk = || made("junk.mcworld", b"no archive");
    let secret = || {
        let mut secret = made("secret.mcworld", &zip(&java("", "s")));
        secret.flags = 1;
        secret
    };
    let locked = || {
        let mut entries = java("", "l");
        entries[0].flags = 1;
        made("locked.mcworld", &zip(&entries))
    };
    let mut entries = java("w/", "Good");
    entries.extend([junk(), secret(), locked()]);
    let file = tmp.file("mixed.zip", &zip(&entries));
    let list = tmp.folders().worlds_in_file(Path::new(&file)).unwrap();
    let [only] = list.worlds() else {
        panic!("{list:?}");
    };
    assert_eq!(only.name.as_deref(), Some("Good"));
    let text = only.path.to_str().unwrap().to_string();
    drop(list);
    let world = tmp.folders().open_world(&text).unwrap();
    let facts = world.facts();
    assert_eq!(facts.folder.as_deref(), Some(Path::new(&text)));
    assert_eq!(facts.size, None);
    drop(world);
    // The file alone means its only world, the broken files aside.
    let mut entries = java("w/", "Good");
    entries.extend([junk(), secret()]);
    let one = tmp.file("one.zip", &zip(&entries));
    assert!(tmp.folders().open_world(&one).is_ok());
    for (bad, says) in [
        (junk(), "damaged or not a zip file"),
        (secret(), "is protected by a password"),
        (locked(), "is protected by a password"),
    ] {
        let file = tmp.file("bad.zip", &zip(&[bad]));
        let error = tmp.folders().worlds_in_file(Path::new(&file)).unwrap_err();
        assert!(error.to_string().contains(says), "{error}");
    }
    assert_eq!(file_of(&text), Some(PathBuf::from(&file)));
    assert_eq!(file_of("synthetic:demo"), None);
    assert_eq!(tmp.left(), Vec::<String>::new());
}

#[test]
fn a_folder_named_like_an_archive_stays_a_folder() {
    let tmp = Temp::new("folder");
    let dir = tmp.0.join("w.zip");
    fs::create_dir_all(dir.join("region")).unwrap();
    fs::write(dir.join("level.dat"), level("Real")).unwrap();
    let world = tmp.folders().open_world(dir.to_str().unwrap()).unwrap();
    assert_eq!(world.name().as_deref(), Some("Real"));
    assert!(world.unpacked.is_none());
    assert_eq!(split(dir.to_str().unwrap()), None);
}

#[test]
fn what_a_crash_left_goes_with_the_next_folder() {
    let tmp = Temp::new("left");
    let root = tmp.0.join("unpacked");
    for (name, file) in [("unpacked-1", "db/CURRENT"), ("unpacked-2", "notes.txt")] {
        fs::create_dir_all(root.join(name).join(file).parent().unwrap()).unwrap();
        fs::write(root.join(name).join(file), b"x").unwrap();
        fs::write(root.join(format!("{name}.lock")), b"").unwrap();
    }
    let held = Held::make(&root).unwrap();
    let mine = held
        .dir()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    drop(held);
    let mut left = tmp.left();
    left.sort();
    // The one with a foreign file stays.
    assert_eq!(left, ["unpacked-2", "unpacked-2.lock"], "{mine}");
}

#[test]
fn a_bedrock_world_opens_from_a_file() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let from = Path::new(&data).join("4-chunks");
    let tmp = Temp::new("bedrock");
    let entries: Vec<Made> = tree(&from)
        .iter()
        .map(|n| made(n, &fs::read(from.join(n)).unwrap()))
        .collect();
    let bytes = zip(&entries);
    let file = tmp.file("four.mcworld", &bytes);
    let world = tmp.folders().open_world(&file).unwrap();
    let dim = world::Dimension::Overworld;
    let chunk = world.source().chunks(dim).unwrap()[0];
    assert!(world.source().read_chunk(dim, chunk).unwrap().is_some());
    assert_eq!(world.edition(), Some(Edition::Bedrock));
    let dir = unpacked(&world);
    assert!(dir.join("db/CURRENT").is_file());
    drop(world);
    assert_eq!(tmp.left(), Vec::<String>::new());
    assert_eq!(fs::read(file).unwrap(), bytes);
}
