//! The file of a queued render, and the small picture of its result.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::{Error, Picture, RenderFile};

/// The most pixels of the small picture across and down.
pub(crate) const THUMB: [u32; 2] = [224, 126];

/// The temporary file of one render, removed when dropped if it is still there.
pub(crate) struct Parts {
    /// Where the file is written first.
    pub(crate) path: PathBuf,
    /// Its ending once named.
    extension: &'static str,
}

impl Parts {
    /// A name in `folder` that no other render uses; `tag` tells the renders of this process apart.
    pub(crate) fn new(folder: &Path, stem: &str, file: RenderFile, tag: u64) -> Parts {
        let extension = file.extension();
        let id = std::process::id();
        Parts {
            path: folder.join(format!("{stem}.{id}-{tag}.{extension}.part")),
            extension,
        }
    }

    /// Gives the written file its name, `<stem>.png` or `<stem>.exr`, with a number behind the
    /// stem when either of the two is taken; returns the path.
    pub(crate) fn place(&self, folder: &Path, stem: &str) -> Result<PathBuf, Error> {
        let failed = |e: io::Error| {
            Error::Other(format!(
                "cannot write into the folder {}: {e}; choose another folder",
                folder.display()
            ))
        };
        for number in 1u32.. {
            let name = match number {
                1 => stem.to_string(),
                n => format!("{stem} {n}"),
            };
            let named = |ext: &str| folder.join(format!("{name}.{ext}"));
            if named("png").try_exists().map_err(failed)?
                || named("exr").try_exists().map_err(failed)?
            {
                continue;
            }
            let file = named(self.extension);
            match move_new(&self.path, &file) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                moved => moved.map_err(failed)?,
            }
            return Ok(file);
        }
        Err(Error::Other("no file name is free".to_string()))
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        // Best effort; after a success it is gone already.
        let _ = fs::remove_file(&self.path);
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

    use super::{Parts, thumbnail};
    use crate::RenderFile;

    #[test]
    fn a_taken_name_gets_a_number_and_a_scene_file_takes_none() {
        let name = format!("lumlith-parts-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let place = |tag| {
            let file = [RenderFile::Png, RenderFile::Exr, RenderFile::Png16][tag as usize];
            let parts = Parts::new(&dir, "w 1", file, tag);
            fs::write(&parts.path, "png").unwrap();
            let named = parts.place(&dir, "w 1").unwrap();
            named.file_name().unwrap().to_string_lossy().into_owned()
        };
        // The scene "w 1" may be saved in the folder of the renders.
        fs::write(dir.join("w 1.json"), "x").unwrap();
        assert_eq!(place(0), "w 1.png");
        // A name taken with one ending is taken with both.
        assert_eq!(place(1), "w 1 2.exr");
        assert_eq!(place(2), "w 1 3.png");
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
