//! Saving what is shown as a PNG: the map and the isometric view from their tiles, the preview
//! from its image.

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Event};
use map::{MapLevel, TILE_PIXELS, TileKey};
use project::{SceneFile, scene_file_name};

use crate::iso_worker::IsoOf;
use crate::map_worker::{MapOf, MapPicture};
use crate::save::{NO_FOLDER, free_path};
use crate::view_keys::{self, Press};

/// The pixels of a picture: RGB, row by row.
pub struct Pixels {
    /// Width and height.
    pub size: [u32; 2],
    /// Three bytes per pixel.
    pub rgb: Vec<u8>,
}

/// Gets the pixels of a picture, or why there are none, on a worker's thread.
pub type Take = Box<dyn FnOnce(Result<Pixels, String>) + Send>;

/// The pictures asked for that are not yet written.
static UNWRITTEN: AtomicUsize = AtomicUsize::new(0);

/// Counts one of them, for as long as it lives.
struct Unwritten;

impl Unwritten {
    fn new() -> Unwritten {
        UNWRITTEN.fetch_add(1, Ordering::SeqCst);
        Unwritten
    }
}

impl Drop for Unwritten {
    fn drop(&mut self) {
        UNWRITTEN.fetch_sub(1, Ordering::SeqCst);
    }
}

/// True while a picture that was asked for is still to be written: the program must not end.
pub fn unwritten() -> bool {
    UNWRITTEN.load(Ordering::SeqCst) > 0
}

/// What a picture is of; its note is shown for as long as this is on screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// The resting view of the map.
    Map {
        /// What is drawn.
        of: MapOf,
        /// The zoom level.
        level: MapLevel,
        /// The top left corner in pixels of the level.
        origin: [i64; 2],
        /// The size in pixels.
        size: [u32; 2],
    },
    /// The resting isometric view.
    Iso {
        /// What the tiles show.
        of: IsoOf,
        /// The zoom level.
        level: MapLevel,
        /// The top left corner in pixels of the level.
        origin: [i64; 2],
        /// The size in pixels.
        size: [u32; 2],
    },
    /// The preview.
    Preview {
        /// The box, the camera and the sun.
        scene: Box<SceneFile>,
        /// The size in pixels.
        size: [u32; 2],
    },
}

impl Of {
    /// The kind as the file's name has it.
    fn kind(&self) -> &'static str {
        match self {
            Of::Map { .. } => "map",
            Of::Iso { .. } => "isometric",
            Of::Preview { .. } => "3D",
        }
    }
}

/// `<world> <kind> <time>.png`, the world's name made valid as for a scene.
fn file_name(world_name: &str, kind: &str, time: &str) -> String {
    let scene = scene_file_name(world_name, time);
    let end = format!(" {time}.json");
    let world = scene.strip_suffix(&end).unwrap_or(&scene);
    format!("{world} {kind} {time}.png")
}

/// Writes `bytes` to a new file `name` in `dir`, or a numbered one: never over a file.
fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    loop {
        let path = free_path(dir, name);
        let new = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        let mut file = match new {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            // Half a picture is of no use; the write's error is the one to tell.
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        return Ok(std::path::absolute(&path).unwrap_or(path));
    }
}

/// The pixels as a PNG in `dir`.
fn write_png(dir: &Path, name: &str, pixels: Pixels) -> Result<PathBuf, String> {
    let [width, height] = pixels.size;
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_raw(width, height, pixels.rgb)
        .ok_or("the picture has the wrong size")?
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    write_new(dir, name, png.get_ref()).map_err(|e| e.to_string())
}

/// The map's pixels from its tiles, each read by `read` as RGBA; black where nothing is drawn.
pub fn compose<T>(picture: MapPicture, read: T)
where
    T: Fn(&gpu::MapTile) -> Result<Vec<u8>, String>,
{
    let [width, height] = picture.size;
    let mut rgb = vec![0; width as usize * height as usize * 3];
    let done = picture.tiles.iter().try_for_each(|(key, tile)| {
        place(&mut rgb, picture.size, picture.origin, *key, &read(tile)?);
        Ok(())
    });
    (picture.take)(done.map(|()| Pixels {
        size: picture.size,
        rgb,
    }));
}

/// Puts the drawn pixels of a tile's RGBA bytes where the view has them.
pub fn place(rgb: &mut [u8], size: [u32; 2], origin: [i64; 2], key: TileKey, rgba: &[u8]) {
    let side = TILE_PIXELS as i64;
    let left = i64::from(key.x) * side - origin[0];
    let top = i64::from(key.z) * side - origin[1];
    let width = i64::from(size[0]);
    for z in top.max(0)..(top + side).min(i64::from(size[1])) {
        for x in left.max(0)..(left + side).min(width) {
            let from = (((z - top) * side + (x - left)) * 4) as usize;
            let to = ((z * width + x) * 3) as usize;
            if rgba[from + 3] != 0 {
                rgb[to..to + 3].copy_from_slice(&rgba[from..from + 3]);
            }
        }
    }
}

/// Whether P was pressed, by its place on the keyboard, while nothing is being typed.
pub fn key_pressed(events: &[Event], typing: bool) -> bool {
    !typing && view_keys::presses(events).contains(&Press::Picture)
}

/// What became of a picture.
pub struct SavedPicture {
    /// What it was of.
    pub of: Of,
    /// The file written, or what to tell.
    pub file: Result<PathBuf, String>,
}

/// The pictures on their way to files.
pub struct Saves {
    send: Sender<SavedPicture>,
    done: Receiver<SavedPicture>,
    /// Those asked for and not yet done.
    writing: usize,
}

impl Default for Saves {
    fn default() -> Saves {
        let (send, done) = channel();
        Saves {
            send,
            done,
            writing: 0,
        }
    }
}

impl Saves {
    /// What takes the pixels of the picture `of` to a file in `dir`, on a thread of its own;
    /// `ctx` is woken once it is there.
    pub fn take(
        &mut self,
        dir: Option<&Path>,
        world_name: &str,
        time: &str,
        of: Of,
        ctx: egui::Context,
    ) -> Take {
        self.writing += 1;
        let dir = dir.map(Path::to_path_buf);
        let name = file_name(world_name, of.kind(), time);
        let send = self.send.clone();
        let unwritten = Unwritten::new();
        Box::new(move |pixels| {
            std::thread::spawn(move || {
                let _unwritten = unwritten;
                let file = dir.ok_or_else(|| NO_FOLDER.to_string()).and_then(|dir| {
                    let pixels = pixels?;
                    write_png(&dir, &name, pixels)
                });
                let _ = send.send(SavedPicture { of, file });
                ctx.request_repaint();
            });
        })
    }

    /// The next picture that is done.
    pub fn next(&mut self) -> Option<SavedPicture> {
        let saved = self.done.try_recv().ok()?;
        self.writing = self.writing.saturating_sub(1);
        Some(saved)
    }

    /// Whether a file is still to come.
    pub fn writing(&self) -> bool {
        self.writing > 0
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Key, Modifiers};

    use super::*;

    #[test]
    fn the_file_is_named_like_a_scene_with_the_kind() {
        assert_eq!(file_name("My World", "map", "t"), "My World map t.png");
        assert_eq!(file_name("a/b: c.", "3D", "t"), "a_b_ c 3D t.png");
        assert_eq!(file_name("", "map", "t"), "world map t.png");
        let of = Of::Iso {
            of: IsoOf::new(world::Dimension::Overworld, None, 135, 0.0, 0),
            level: MapLevel::ONE,
            origin: [0; 2],
            size: [1; 2],
        };
        assert_eq!(file_name("w", of.kind(), "t"), "w isometric t.png");
    }

    #[test]
    fn a_picture_never_takes_a_file() {
        let dir = std::env::temp_dir().join(format!("chunkray-gui-pic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pixels = || Pixels {
            size: [1, 1],
            rgb: vec![1, 2, 3],
        };
        let first = write_png(&dir, "w map t.png", pixels()).unwrap();
        let second = write_png(&dir, "w map t.png", pixels()).unwrap();
        assert_eq!(first.file_name().unwrap(), "w map t.png");
        assert_eq!(second.file_name().unwrap(), "w map t 2.png");
        let read = image::open(&second).unwrap().into_rgb8();
        assert_eq!(read.into_raw(), [1, 2, 3]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tile_lands_where_the_view_has_it() {
        let key = TileKey {
            level: MapLevel::ONE,
            x: 0,
            z: 0,
        };
        let mut rgba = vec![0; TILE_PIXELS * TILE_PIXELS * 4];
        // The tile's last pixel, and one that stays empty beside it.
        let last = rgba.len() - 4;
        rgba[last..].copy_from_slice(&[9, 8, 7, 255]);
        let mut rgb = vec![1; 2 * 2 * 3];
        let side = TILE_PIXELS as i64;
        place(&mut rgb, [2, 2], [side - 1, side - 1], key, &rgba);
        assert_eq!(&rgb[..3], &[9, 8, 7]);
        assert_eq!(&rgb[3..], &[1; 9]);
    }

    #[test]
    fn p_saves_unless_something_is_typed() {
        let press = |key, physical_key| {
            [Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        };
        assert!(key_pressed(&press(Key::P, None), false));
        assert!(!key_pressed(&press(Key::P, None), true));
        // By its place, whatever the layout writes there.
        assert!(key_pressed(&press(Key::R, Some(Key::P)), false));
        assert!(!key_pressed(&press(Key::P, Some(Key::R)), false));
    }
}
