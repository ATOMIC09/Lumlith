//! The files of a queued render, and the small picture of its result.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::{Error, Picture, SceneFile};

/// The most pixels of the small picture across and down.
const THUMB: [u32; 2] = [224, 126];

/// The temporary files of one render, removed when dropped if they are still there.
pub(crate) struct Parts {
    /// Where the PNG is written first.
    pub(crate) png: PathBuf,
    /// Where the scene file is written first.
    json: PathBuf,
}

impl Parts {
    /// Names in `folder` that no other render uses; `tag` tells the renders of this process apart.
    pub(crate) fn new(folder: &Path, stem: &str, tag: u64) -> Parts {
        let name =
            |ext: &str| folder.join(format!("{stem}.{}-{tag}.{ext}.part", std::process::id()));
        Parts {
            png: name("png"),
            json: name("json"),
        }
    }

    /// Gives the written PNG and then the scene file, if one is wanted, their names,
    /// `<stem>.png` and `<stem>.json`, with a number behind the stem when either is taken, also
    /// without a scene file; returns the PNG's path.
    pub(crate) fn place(
        &self,
        folder: &Path,
        stem: &str,
        scene: Option<&SceneFile>,
    ) -> Result<PathBuf, Error> {
        if let Some(scene) = scene {
            scene.save(&self.json)?;
        }
        let failed = |e: io::Error| {
            Error::Other(format!(
                "cannot write into the folder {}: {e}; choose another folder",
                folder.display()
            ))
        };
        for number in 1u32.. {
            let stem = match number {
                1 => stem.to_string(),
                n => format!("{stem} {n}"),
            };
            let png = folder.join(format!("{stem}.png"));
            let json = folder.join(format!("{stem}.json"));
            if png.try_exists().map_err(failed)? || json.try_exists().map_err(failed)? {
                continue;
            }
            match move_new(&self.png, &png) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                moved => moved.map_err(failed)?,
            }
            if scene.is_some()
                && let Err(e) = move_new(&self.json, &json)
            {
                // Both or neither.
                fs::rename(&png, &self.png).map_err(failed)?;
                if e.kind() == ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(failed(e));
            }
            return Ok(png);
        }
        Err(Error::Other("no file name is free".to_string()))
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        // Best effort; after a success they are gone already.
        let _ = fs::remove_file(&self.png);
        let _ = fs::remove_file(&self.json);
    }
}

/// Moves `from` to `to` unless `to` exists.
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    // A new link never replaces a file, which a rename would.
    match fs::hard_link(from, to) {
        Ok(()) => {
            // The file is in place; the caller's `Parts` removes a name left over.
            let _ = fs::remove_file(from);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        // A file system without links.
        Err(_) if to.try_exists()? => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

/// An RGB8 image of `width` x `height` scaled down to fit [`THUMB`], averaged in linear light; a
/// smaller image keeps its size.
pub(crate) fn thumbnail(width: u32, height: u32, rgb: &[u8]) -> Picture {
    let scale = (f64::from(THUMB[0]) / f64::from(width))
        .min(f64::from(THUMB[1]) / f64::from(height))
        .min(1.0);
    let small = |side: u32, most: u32| ((f64::from(side) * scale).round() as u32).clamp(1, most);
    let (w, h) = (small(width, THUMB[0]), small(height, THUMB[1]));
    let linear: [f32; 256] = std::array::from_fn(|v| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let srgb = |l: f32| {
        let c = if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).round() as u8
    };
    // The source pixels from the start of pixel `at` to the start of the next one.
    let span = |at: u32, out: u32, side: u32| {
        let edge = |i: u32| (u64::from(i) * u64::from(side) / u64::from(out)) as usize;
        edge(at)..edge(at + 1)
    };
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0f32; 3];
            let mut count = 0.0;
            for row in span(y, h, height) {
                for column in span(x, w, width) {
                    let i = (row * width as usize + column) * 3;
                    for (s, &v) in sum.iter_mut().zip(&rgb[i..i + 3]) {
                        *s += linear[usize::from(v)];
                    }
                    count += 1.0;
                }
            }
            rgba.extend(sum.map(|s| srgb(s / count)));
            rgba.push(255);
        }
    }
    Picture {
        width: w,
        height: h,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use world::Dimension;

    use super::{Parts, thumbnail};
    use crate::{SceneBox, SceneFile};

    #[test]
    fn a_scene_file_only_when_asked_and_both_endings_take_a_name() {
        let name = format!("lumlith-parts-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let bounds = SceneBox {
            min: [0; 3],
            max: [16; 3],
        };
        let scene = SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds);
        let place = |tag, scene: Option<&SceneFile>| {
            let parts = Parts::new(&dir, "w", tag);
            fs::write(&parts.png, "png").unwrap();
            let png = parts.place(&dir, "w", scene).unwrap();
            png.file_name().unwrap().to_string_lossy().into_owned()
        };
        let there = |name: &str| dir.join(name).exists();
        assert_eq!(place(0, None), "w.png");
        assert!(!there("w.json"));
        assert_eq!(place(1, Some(&scene)), "w 2.png");
        assert!(there("w 2.json"));
        // A scene file alone takes its name, with and without a new one.
        fs::write(dir.join("w 3.json"), "x").unwrap();
        assert_eq!(place(2, None), "w 4.png");
        fs::write(dir.join("w 5.json"), "x").unwrap();
        assert_eq!(place(3, Some(&scene)), "w 6.png");
        assert!(there("w 6.json") && !there("w 4.json"));
        // No temporary file stays.
        let parts = |e: fs::DirEntry| e.path().extension().is_some_and(|x| x == "part");
        assert!(!fs::read_dir(&dir).unwrap().any(|e| parts(e.unwrap())));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_thumbnail_fits_and_averages_linear_light() {
        // Black and white columns, four to one.
        let rgb: Vec<u8> = (0..896 * 252)
            .flat_map(|i| [if i % 2 == 0 { 0 } else { 255 }; 3])
            .collect();
        let small = thumbnail(896, 252, &rgb);
        assert_eq!((small.width, small.height), (224, 63));
        assert_eq!(small.rgba.len(), 224 * 63 * 4);
        assert_eq!(small.rgba[..4], [188, 188, 188, 255]);
        let same = thumbnail(2, 1, &[10, 20, 30, 40, 50, 60]);
        assert_eq!(same.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
    }
}
