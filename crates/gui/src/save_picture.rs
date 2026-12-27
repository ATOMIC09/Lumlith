//! Saving what is shown as a PNG: the map and the isometric view from their tiles, the preview
//! from its image.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Event};
use map::{MapLevel, TILE_PIXELS, TileKey};
use project::{SceneFile, file_stem, numbered_name};

use crate::chunk_grid::{self, Lines};
use crate::iso_worker::IsoOf;
use crate::map_worker::{MapOf, MapPicture};
use crate::save::write_chosen;
use crate::saving::Write;
use crate::view::MapView;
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
        /// The chunk grid's lines, if they are shown.
        lines: Option<Lines>,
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
        /// "Remove noise" is on.
        remove_noise: bool,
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

/// The pixels as a PNG at the path chosen.
fn write_png(chosen: &Path, pixels: Pixels) -> Result<PathBuf, String> {
    let [width, height] = pixels.size;
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_raw(width, height, pixels.rgb)
        .ok_or("the screenshot has the wrong size")?
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    write_chosen(chosen, "png", png.get_ref()).map_err(|e| e.to_string())
}

/// The map's picture from its tiles, each read by `read` as RGBA.
pub fn compose<T>(picture: MapPicture, read: T)
where
    T: Fn(&gpu::MapTile) -> Result<Vec<u8>, String>,
{
    let view = MapView::resting(picture.level, picture.origin, picture.size);
    let pixels = map_pixels(&view, picture.lines, &picture.tiles, |tile| read(tile));
    (picture.take)(pixels);
}

/// The pixels of the resting `view`: its tiles, black where nothing is drawn, and the chunk
/// grid's lines over both.
fn map_pixels<T>(
    view: &MapView,
    lines: Option<Lines>,
    tiles: &[(TileKey, T)],
    read: impl Fn(&T) -> Result<Vec<u8>, String>,
) -> Result<Pixels, String> {
    let size = view.size();
    let mut rgb = vec![0; size[0] as usize * size[1] as usize * 3];
    for (key, tile) in tiles {
        place(&mut rgb, size, view.origin(), *key, &read(tile)?);
    }
    if let Some(lines) = lines {
        chunk_grid::draw(&mut rgb, view, lines);
    }
    Ok(Pixels { size, rgb })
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
    /// Those with a place and not yet done.
    writing: Arc<AtomicUsize>,
}

impl Default for Saves {
    fn default() -> Saves {
        let (send, done) = channel();
        Saves {
            send,
            done,
            writing: Arc::default(),
        }
    }
}

impl Saves {
    /// The two ends of the picture `of`: what takes its pixels, and what writes them to the
    /// path chosen, on a thread of its own, once they are there; `ctx` is woken after that.
    /// Either may come first.
    pub fn take(&self, of: Of, ctx: egui::Context) -> (Take, Write) {
        let (give, pixels) = channel();
        let send = self.send.clone();
        let writing = Arc::clone(&self.writing);
        let take: Take = Box::new(move |pixels| {
            // Nobody waits after a cancel.
            let _ = give.send(pixels);
        });
        let write: Write = Box::new(move |chosen| {
            writing.fetch_add(1, Ordering::SeqCst);
            let unwritten = Unwritten::new();
            std::thread::spawn(move || {
                let _unwritten = unwritten;
                let file = pixels
                    .recv()
                    .unwrap_or_else(|_| Err("The screenshot could not be taken.".to_string()))
                    .and_then(|pixels| write_png(&chosen, pixels));
                let _ = send.send(SavedPicture { of, file });
                ctx.request_repaint();
            });
        });
        (take, write)
    }

    /// The next picture that is done.
    pub fn next(&mut self) -> Option<SavedPicture> {
        let saved = self.done.try_recv().ok()?;
        self.writing.fetch_sub(1, Ordering::SeqCst);
        Some(saved)
    }

    /// Whether a file is still to come.
    pub fn writing(&self) -> bool {
        self.writing.load(Ordering::SeqCst) > 0
    }
}

/// The name filled in for a picture of `of` to be saved in `folder`:
/// `<world> <kind> <number>.png`.
pub fn picture_name(world_name: &str, of: &Of, folder: &Path) -> String {
    file_name(world_name, of.kind(), folder)
}

/// The name filled in for a picture of the whole map or a part of it, numbered like the others.
pub fn map_name(world_name: &str, folder: &Path) -> String {
    file_name(world_name, "map", folder)
}

/// The same for a picture of the isometric view.
pub fn iso_name(world_name: &str, folder: &Path) -> String {
    file_name(world_name, "isometric", folder)
}

/// The world's name is made valid before the kind is added, so that a long one keeps the kind.
fn file_name(world_name: &str, kind: &str, folder: &Path) -> String {
    let stem = format!("{} {kind}", file_stem(world_name));
    numbered_name(folder, &stem, "png", &[])
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Key, Modifiers};

    use super::*;

    #[test]
    fn the_file_is_named_after_the_world_with_the_kind_and_a_number() {
        // A folder that is not there: no number is in use.
        let none = std::env::temp_dir().join(format!("lumlith-gui-none-{}", std::process::id()));
        let name = |world, kind| file_name(world, kind, &none);
        assert_eq!(name("My World", "map"), "My World map 1.png");
        assert_eq!(name("a/b: c.", "3D"), "a_b_ c 3D 1.png");
        assert_eq!(name("", "map"), "world map 1.png");
        let of = Of::Iso {
            of: IsoOf::new(world::Dimension::Overworld, None, 135, 0.0, 0),
            level: MapLevel::ONE,
            origin: [0; 2],
            size: [1; 2],
        };
        assert_eq!(picture_name("w", &of, &none), "w isometric 1.png");
    }

    #[test]
    fn the_pixels_at_the_press_are_written_once_a_place_is_chosen() {
        let dir = std::env::temp_dir().join(format!("lumlith-gui-pic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let of = Of::Iso {
            of: IsoOf::new(world::Dimension::Overworld, None, 135, 0.0, 0),
            level: MapLevel::ONE,
            origin: [0; 2],
            size: [1; 2],
        };
        let mut saves = Saves::default();
        let (take, write) = saves.take(of.clone(), egui::Context::default());
        take(Ok(Pixels {
            size: [1, 1],
            rgb: vec![1, 2, 3],
        }));
        assert!(
            !saves.writing(),
            "nothing to wait for before a place is chosen"
        );
        write(dir.join("a.png"));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let saved = loop {
            if let Some(saved) = saves.next() {
                break saved;
            }
            assert!(std::time::Instant::now() < until, "nothing was written");
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(!saves.writing());
        let read = image::open(saved.file.unwrap()).unwrap().into_rgb8();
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

    /// The picture of `view` from tiles that are `grey` all over, where `land`.
    fn grey_picture(view: &MapView, lines: Option<Lines>, land: bool, grey: u8) -> Vec<u8> {
        let tiles: Vec<(TileKey, ())> = if land {
            view.wanted(None).into_iter().map(|k| (k, ())).collect()
        } else {
            Vec::new()
        };
        let read = |_: &()| Ok([grey, grey, grey, 255].repeat(TILE_PIXELS * TILE_PIXELS));
        map_pixels(view, lines, &tiles, read).unwrap().rgb
    }

    #[test]
    fn lines_are_blended_over_the_tiles_as_in_the_window() {
        // Chunks of 64 pixels, with borders at these pixels of the picture.
        let level = MapLevel::new(1, 4).unwrap();
        let lines = chunk_grid::lines(true, level, 1.0);
        for (origin, [bx, bz]) in [([-20, -10], [20, 10]), ([50, 30], [14, 34])] {
            let view = MapView::resting(level, origin, [40, 40]);
            let rgb = grey_picture(&view, lines, true, 100);
            let at = |x: usize, z: usize| {
                let from = (z * 40 + x) * 3;
                assert_eq!(rgb[from..from + 3], [rgb[from]; 3]);
                rgb[from]
            };
            // Off and beside the borders.
            assert_eq!([at(bx + 5, bz + 5), at(bx - 2, bz + 5)], [100, 100]);
            assert_eq!([at(bx + 1, bz + 5), at(bx + 5, bz + 1)], [100, 100]);
            // The light line starts a border and the dark one ends there.
            assert_eq!([at(bx, bz + 5), at(bx - 1, bz + 5)], [147, 60]);
            assert_eq!([at(bx + 5, bz), at(bx + 5, bz - 1)], [147, 60]);
            // Crossings are blended twice, the line across x first.
            assert_eq!([at(bx, bz), at(bx - 1, bz - 1)], [180, 36]);
            assert_eq!([at(bx, bz - 1), at(bx - 1, bz)], [88, 119]);
        }
    }

    #[test]
    fn the_line_pixels_are_those_of_the_resting_view() {
        for (ppb, ppp) in [(1, 1.0), (2, 1.5), (16, 2.0)] {
            let level = MapLevel::new(1, ppb).unwrap();
            for centre in [[0, 0], [-12_345, -678], [700, -9]] {
                let view = MapView::new(level, centre, [101, 70]);
                let wide = (crate::pixels::width(ppp, 1.0) * ppp).round() as f64;
                let lines = chunk_grid::lines(true, level, ppp);
                assert!(lines.is_some());
                let rgb = grey_picture(&view, lines, true, 100);
                let on = |axis: usize, pixel: usize| {
                    chunk_grid::places(&view, axis, wide, 0.0).any(|border| {
                        let p = pixel as f64;
                        p >= border - wide && p < border + wide
                    })
                };
                for z in 0..70 {
                    for x in 0..101 {
                        let changed = rgb[(z * 101 + x) * 3] != 100;
                        assert_eq!(changed, on(0, x) || on(1, z), "{ppb} {centre:?} {x} {z}");
                    }
                }
            }
        }
    }

    #[test]
    fn without_lines_only_the_tiles_are_in_the_picture() {
        let view = MapView::new(MapLevel::ONE, [-3, 5], [40, 30]);
        assert_eq!(grey_picture(&view, None, true, 100), [100; 40 * 30 * 3]);
        assert_eq!(grey_picture(&view, None, false, 100), [0; 40 * 30 * 3]);
    }

    #[test]
    fn missing_land_has_lines_too() {
        let level = MapLevel::new(1, 4).unwrap();
        let view = MapView::resting(level, [-20, -10], [40, 40]);
        let lines = chunk_grid::lines(true, level, 1.0);
        let rgb = grey_picture(&view, lines, false, 100);
        let at = |x: usize, z: usize| rgb[(z * 40 + x) * 3];
        // The light line shows on black; the dark one leaves it black.
        assert_eq!(
            [at(20, 15), at(25, 10), at(19, 15), at(25, 15)],
            [77, 77, 0, 0]
        );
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
