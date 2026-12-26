//! World listing, pictures and the open-in-game check on made-up world folders.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use project::{Folders, load_picture, open_in_game};

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-worlds-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fake_world(dir: &Path, day: u64) {
    std::fs::create_dir_all(dir.join("db")).unwrap();
    std::fs::write(dir.join("db").join("LOCK"), b"").unwrap();
    std::fs::write(dir.join("level.dat"), b"x").unwrap();
    let file = File::options()
        .write(true)
        .open(dir.join("level.dat"))
        .unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86_400))
        .unwrap();
}

/// Every path below `dir` with its size and time of change.
fn contents(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = path.metadata().unwrap();
        out.push((path.clone(), meta.len(), meta.modified().unwrap()));
        if meta.is_dir() {
            out.extend(contents(&path));
        }
    }
    out.sort();
    out
}

#[test]
fn listing_and_checking_give_dates_and_pictures_and_change_nothing() {
    let tmp = Temp::new("list");
    fake_world(&tmp.0.join("old"), 100);
    fake_world(&tmp.0.join("new"), 300);
    fake_world(&tmp.0.join("middle"), 200);
    std::fs::write(tmp.0.join("new").join("world_icon.jpeg"), b"x").unwrap();
    // A folder of that name is no picture.
    std::fs::create_dir(tmp.0.join("old").join("world_icon.jpeg")).unwrap();
    let before = contents(&tmp.0);
    let folders = Folders {
        worlds_dir: Some(tmp.0.clone()),
        // It has no saves, so the machine's own Java worlds are not listed.
        java_dir: Some(tmp.0.clone()),
        ..Folders::default()
    };
    let worlds = folders.worlds_newest_first().unwrap();
    let order: Vec<&str> = worlds.iter().map(|w| w.folder.as_str()).collect();
    assert_eq!(order, ["new", "middle", "old"]);
    assert_eq!(
        worlds[0].changed,
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(300 * 86_400))
    );
    assert_eq!(
        worlds[0].picture,
        Some(tmp.0.join("new").join("world_icon.jpeg"))
    );
    assert!(worlds[1].picture.is_none() && worlds[2].picture.is_none());
    // The plain list keeps its order, by name then folder.
    let plain = folders.list_worlds().unwrap();
    let order: Vec<&str> = plain.iter().map(|w| w.folder.as_str()).collect();
    assert_eq!(order, ["middle", "new", "old"]);
    for world in &worlds {
        assert!(!open_in_game(&world.path));
    }
    assert_eq!(contents(&tmp.0), before);
}

#[test]
fn a_missing_lock_file_is_not_open_and_is_not_made() {
    let tmp = Temp::new("nolock");
    assert!(!open_in_game(&tmp.0));
    assert!(std::fs::read_dir(&tmp.0).unwrap().next().is_none());
}

#[cfg(windows)]
#[test]
fn a_held_lock_file_means_open_in_the_game() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = Temp::new("lock");
    fake_world(&tmp.0, 100);
    let before = contents(&tmp.0);
    // Read and write access, sharing only reads.
    let held = File::options()
        .read(true)
        .write(true)
        .share_mode(1)
        .open(tmp.0.join("db").join("LOCK"))
        .unwrap();
    assert!(open_in_game(&tmp.0));
    drop(held);
    assert!(!open_in_game(&tmp.0));
    assert_eq!(contents(&tmp.0), before);
}

/// RGB bytes of a smooth gradient.
fn gradient(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [(x * 4) as u8, (y * 4) as u8, 128]))
        .collect()
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 90)
        .write_image(
            &gradient(width, height),
            width,
            height,
            ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            &gradient(width, height),
            width,
            height,
            ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

#[test]
fn jpeg_and_png_are_told_apart_by_content() {
    let tmp = Temp::new("pictures");
    // The names say the opposite of the content.
    let (a, b) = (tmp.0.join("a.png"), tmp.0.join("b.jpeg"));
    std::fs::write(&a, jpeg(40, 24)).unwrap();
    std::fs::write(&b, png(40, 24)).unwrap();
    let from_jpeg = load_picture(&a).unwrap();
    let from_png = load_picture(&b).unwrap();
    let expected: Vec<u8> = gradient(40, 24)
        .chunks(3)
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    assert_eq!((from_png.width, from_png.height), (40, 24));
    assert_eq!(from_png.rgba, expected);
    assert_eq!((from_jpeg.width, from_jpeg.height), (40, 24));
    assert_eq!(from_jpeg.rgba.len(), expected.len());
    assert!(
        from_jpeg
            .rgba
            .iter()
            .zip(&expected)
            .all(|(a, b)| a.abs_diff(*b) <= 12)
    );
}

#[test]
fn an_oversized_picture_is_refused() {
    let tmp = Temp::new("oversized");
    let path = tmp.0.join("p");
    for bytes in [jpeg(4097, 1), png(1, 4097)] {
        std::fs::write(&path, bytes).unwrap();
        let text = load_picture(&path).unwrap_err().to_string();
        assert!(text.contains("the limit is 4096"), "{text}");
    }
    std::fs::write(&path, png(4096, 1)).unwrap();
    assert_eq!(load_picture(&path).unwrap().width, 4096);
}

#[test]
fn a_damaged_picture_is_an_error() {
    let tmp = Temp::new("damaged");
    let path = tmp.0.join("p");
    for whole in [jpeg(64, 64), png(64, 64)] {
        // Cut off at every length short of the last marker or chunk.
        for len in (0..whole.len() - 12).step_by(7).chain([whole.len() - 13]) {
            std::fs::write(&path, &whole[..len]).unwrap();
            assert!(
                load_picture(&path).is_err(),
                "{len} of {} bytes",
                whole.len()
            );
        }
    }
    // A JPEG without just its end marker.
    let whole = jpeg(64, 64);
    std::fs::write(&path, &whole[..whole.len() - 2]).unwrap();
    let text = load_picture(&path).unwrap_err().to_string();
    assert!(text.contains("cut off"), "{text}");
    std::fs::write(&path, b"neither").unwrap();
    assert!(load_picture(&path).is_err());
}

#[test]
fn the_spawn_point_of_a_real_world() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("skipped: LUMLITH_DATA is not set");
        return;
    };
    let tmp = Temp::new("spawn");
    let folders = Folders {
        worlds_dir: Some(tmp.0.clone()),
        ..Folders::default()
    };
    let town = Path::new(&data).join("big-town");
    let opened = folders.open_world(town.to_str().unwrap()).unwrap();
    assert_eq!(opened.spawn(), Some([-17, 68]));
    let synthetic = folders.open_world("synthetic:demo").unwrap();
    assert_eq!(synthetic.spawn(), None);
}
