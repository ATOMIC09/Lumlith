//! The text of one side of a sign as a picture, made from its key alone.

use blocks::image::RgbaImage;

use crate::GameFiles;
use crate::font::Glyph;
use crate::things::{Run, Side};

/// The start of the keys of text pictures.
pub(crate) const PREFIX: &str = "lumlith:text/";

/// The pictures' room around the text, in font pixels, for accents, leaning and outlines.
const MARGIN: u32 = 4;
/// The outline of glowing black text.
const BLACK_OUTLINE: [u8; 3] = [0xF0, 0xEB, 0xCC];

/// The two sizes of signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Board {
    Sign,
    Hanging,
}

impl Board {
    /// The widest a line may be, in font pixels.
    pub(crate) fn widest(self) -> u32 {
        match self {
            Board::Sign => 90,
            Board::Hanging => 60,
        }
    }

    /// From one line to the next.
    pub(crate) fn line(self) -> u32 {
        match self {
            Board::Sign => 10,
            Board::Hanging => 9,
        }
    }

    /// The picture's size in font pixels. It is wider than high: a taller picture would be
    /// taken for a strip of frames.
    pub(crate) fn size(self) -> [u32; 2] {
        [self.widest() + 2 * MARGIN, 4 * self.line() + 2 * MARGIN]
    }

    fn word(self) -> &'static str {
        match self {
            Board::Sign => "sign",
            Board::Hanging => "hanging",
        }
    }
}

/// The key of the picture of a side.
pub(crate) fn key(board: Board, side: &Side) -> String {
    format!("{PREFIX}{}/{}", board.word(), side.to_text())
}

/// True when the side has something to see.
pub(crate) fn says(side: &Side) -> bool {
    let mut runs = side.lines.iter().flatten();
    runs.any(|r| r.underlined || r.strikethrough || !r.text.trim().is_empty())
}

/// The colour of a dye as a text has it.
fn dye(name: &str) -> Option<[u8; 3]> {
    let rgb: u32 = match name {
        "white" => 0xFFFFFF,
        "orange" => 0xFF681F,
        "magenta" => 0xFF00FF,
        "light_blue" => 0x9AC0CD,
        "yellow" => 0xFFFF00,
        "lime" => 0xBFFF00,
        "pink" => 0xFF69B4,
        "gray" => 0x808080,
        "light_gray" => 0xD3D3D3,
        "cyan" => 0x00FFFF,
        "purple" => 0xA020F0,
        "blue" => 0x0000FF,
        "brown" => 0x8B4513,
        "green" => 0x00FF00,
        "red" => 0xFF0000,
        "black" => 0x000000,
        _ => return None,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Some([r, g, b])
}

fn hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

fn dimmed(colour: [u8; 3]) -> [u8; 3] {
    colour.map(|c| (u16::from(c) * 2 / 5) as u8)
}

/// The colour of a run's letters and that of their outline.
pub(crate) fn colours(side: &Side, run: &Run) -> ([u8; 3], Option<[u8; 3]>) {
    let own = run
        .colour
        .as_deref()
        .and_then(|c| dye(c).or_else(|| hex(c)));
    let full = own.or_else(|| dye(&side.colour)).unwrap_or([0; 3]);
    if !side.glowing {
        return (own.unwrap_or_else(|| dimmed(full)), None);
    }
    let outline = if full == [0; 3] {
        BLACK_OUTLINE
    } else {
        dimmed(full)
    };
    (full, Some(outline))
}

/// A character with the run it is of.
struct Letter<'a> {
    c: char,
    glyph: Glyph,
    run: &'a Run,
}

impl Letter<'_> {
    fn advance(&self) -> f32 {
        self.glyph.advance + f32::from(u8::from(self.run.bold))
    }
}

/// The letters of a line that fit: it is cut where the next word, or in a long word the next
/// character, would not.
fn fitting(mut letters: Vec<Letter<'_>>, widest: f32) -> Vec<Letter<'_>> {
    let mut width = 0.0;
    let over = letters.iter().position(|l| {
        width += l.advance();
        width > widest
    });
    if let Some(over) = over {
        let space = letters[..=over].iter().rposition(|l| l.c == ' ');
        letters.truncate(space.filter(|&s| s > 0).unwrap_or(over));
    }
    letters
}

/// The picture being drawn, with `scale` pixels for one font pixel.
struct Canvas {
    image: RgbaImage,
    scale: u32,
}

impl Canvas {
    /// Fills the pixels of a box for which `wanted` says yes of their middle.
    fn fill(
        &mut self,
        [left, top]: [i32; 2],
        [width, height]: [i32; 2],
        colour: [u8; 3],
        wanted: impl Fn(f32, f32) -> bool,
    ) {
        for y in 0..height {
            for x in 0..width {
                let (px, py) = (left + x, top + y);
                if px < 0
                    || py < 0
                    || px >= self.image.width as i32
                    || py >= self.image.height as i32
                {
                    continue;
                }
                let s = self.scale as f32;
                if wanted((x as f32 + 0.5) / s, (y as f32 + 0.5) / s) {
                    let at = (py as u32 * self.image.width + px as u32) as usize * 4;
                    let [r, g, b] = colour;
                    self.image.pixels[at..at + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }

    /// One letter with its pen at `pen`, the top of its line at `top`, both in pixels.
    fn letter(&mut self, letter: &Letter<'_>, pen: i32, top: i32, colour: [u8; 3]) {
        let (glyph, run) = (&letter.glyph, letter.run);
        let s = self.scale as f32;
        let pixels = |v: f32| (v * s).round() as i32;
        let height = glyph.rows as f32 * glyph.dot;
        let size = [pixels(glyph.columns as f32 * glyph.dot), pixels(height)];
        let y = top + pixels(glyph.top);
        for row in 0..size[1] {
            // Italic letters lean by a quarter of their height.
            let lean = if run.italic {
                pixels((height - (row as f32 + 0.5) / s) / 4.0)
            } else {
                0
            };
            for twice in 0..=i32::from(run.bold) {
                let left = pen + lean + twice * self.scale as i32;
                self.fill([left, y + row], [size[0], 1], colour, |x, _| {
                    glyph.at(x, (row as f32 + 0.5) / s)
                });
            }
        }
        let width = pixels(letter.advance());
        for (on, down) in [(run.underlined, 8), (run.strikethrough, 3)] {
            if on {
                let at = [pen, top + down * self.scale as i32];
                self.fill(at, [width, self.scale as i32], colour, |_, _| true);
            }
        }
    }
}

/// The picture of a side: clear where nothing is written, one pixel for a font pixel, or two
/// when a letter of the wide font needs them.
fn draw(files: &GameFiles, board: Board, side: &Side) -> RgbaImage {
    let font = files.font();
    let lines: Vec<Vec<Letter<'_>>> = side
        .lines
        .iter()
        .map(|runs| {
            let letters = runs
                .iter()
                .flat_map(|run| run.text.chars().map(move |c| (c, run)))
                .filter(|(c, _)| !c.is_control())
                .map(|(c, run)| Letter {
                    c,
                    glyph: font.glyph(files, c),
                    run,
                });
            fitting(letters.collect(), board.widest() as f32)
        })
        .collect();
    let scale = 1 + u32::from(lines.iter().flatten().any(|l| l.glyph.fine));
    let [width, height] = board.size().map(|v| v * scale);
    let mut canvas = Canvas {
        image: RgbaImage {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        },
        scale,
    };
    let s = scale as i32;
    let mut placed = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        let long: f32 = line.iter().map(Letter::advance).sum();
        let mut pen = width as i32 / 2 - (long * scale as f32 / 2.0) as i32;
        let top = (MARGIN + number as u32 * board.line()) as i32 * s;
        for letter in line {
            placed.push((letter, pen, top));
            pen += (letter.advance() * scale as f32).round() as i32;
        }
    }
    // All outlines lie under all letters.
    for &(letter, pen, top) in &placed {
        if let (_, Some(outline)) = colours(side, letter.run) {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    canvas.letter(letter, pen + dx * s, top + dy * s, outline);
                }
            }
        }
    }
    for &(letter, pen, top) in &placed {
        canvas.letter(letter, pen, top, colours(side, letter.run).0);
    }
    canvas.image
}

/// The picture of the key after [`PREFIX`].
pub(crate) fn picture(files: &GameFiles, spec: &str) -> Result<RgbaImage, String> {
    let read = || {
        let (word, side) = spec.split_once('/')?;
        let board = [Board::Sign, Board::Hanging]
            .into_iter()
            .find(|b| b.word() == word)?;
        Some((board, Side::from_text(side)?))
    };
    let (board, side) = read().ok_or_else(|| format!("{spec} is not the text of a sign"))?;
    Ok(draw(files, board, &side))
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
