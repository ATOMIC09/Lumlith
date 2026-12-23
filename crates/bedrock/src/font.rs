//! The game's bitmap font, read at runtime from the packs, and the picture of a few lines of text.
//!
//! A texel of a picture is half a font pixel: the sheet of the Latin letters has one dot per
//! font pixel, the sheets of the other scripts have two.

use std::collections::HashMap;
use std::path::Path;

use crate::packs::{PackStack, RgbaImage, decode_image, read_pack_file};

/// Texels from the top of one line to the top of the next (10 font pixels).
pub const LINE_TEXELS: i32 = 20;

/// The most rows a picture holds.
const LINES: usize = 4;

/// Room above the first line for letters and outlines that reach above it.
const HEAD: i32 = 12;

/// The advance of a space or of a character the sheets do not hold, in texels (4 font pixels).
const BLANK: i32 = 8;

/// The smallest side of a picture: smaller images would cost the whole atlas its mip levels.
const MIN_SIDE: i32 = 16;

/// The colour of the outline of glowing black text.
const BLACK_OUTLINE: [u8; 3] = [240, 235, 204];

/// What reads a sheet of the font by its file name, such as `glyph_0E.png`.
type Loader = Box<dyn Fn(&str) -> Option<RgbaImage> + Send>;

/// The font: sheets of 16 cells across, loaded when a character first needs them.
pub struct Font {
    load: Loader,
    /// The height of a cell of the Latin sheet and where its top lies under the top of a line, in
    /// font pixels.
    latin_cell: (u32, i32),
    sheets: HashMap<String, Option<RgbaImage>>,
}

/// One character, ready to be placed.
struct Glyph {
    /// The dots: texel position in the cell (x from the cell's left, y from the line's top),
    /// colour of the sheet and the side of a dot in texels.
    dots: Vec<(i32, i32, [u8; 3])>,
    dot: i32,
    /// The first inked column, in texels from the cell's left.
    left: i32,
    /// How far the pen moves.
    advance: i32,
}

/// One character of a row.
struct Letter {
    c: char,
    colour: [u8; 3],
    /// `None` for a space or a character the sheets do not hold.
    glyph: Option<Glyph>,
    /// How far the pen moves, in texels; 0 for a mark.
    advance: i32,
}

/// One row of a picture.
struct Row {
    letters: Vec<Letter>,
    /// The stored line it comes from is all ASCII (see `Font::rows`).
    latin: bool,
}

/// One dot of the sheets per texel position of a picture being drawn.
struct Canvas {
    width: i32,
    height: i32,
    fill: Vec<Option<[u8; 3]>>,
    outline: Vec<Option<[u8; 3]>>,
}

/// A picture of text and where it lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPicture {
    /// The pixels: opaque where there is ink, else clear. At least 16 wide and high, and never
    /// higher than wide.
    pub image: RgbaImage,
    /// The side of a pixel in texels: 2 (one font pixel) when the ink allows it, else 1.
    pub scale: i32,
    /// The left edge, in texels from the middle of the lines.
    pub left: i32,
    /// The top edge, in texels from the top of the first line (negative above it).
    pub top: i32,
}

/// How the text is to look.
#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    /// The text colour, RGB.
    pub colour: [u8; 3],
    /// Glow ink: the full colour with an outline; without it the colour is darkened.
    pub glow: bool,
    /// The widest a row may be, in font pixels; a wider line goes on in the next row.
    pub max_width: i32,
}

/// The darkened form of a colour that the game shows text without glow ink in.
fn darken(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| ((u32::from(v) * 126 + 128) / 256) as u8)
}

/// The outline colour of glowing text.
fn outline_of(c: [u8; 3]) -> [u8; 3] {
    if c == [0; 3] {
        BLACK_OUTLINE
    } else {
        c.map(|v| (u32::from(v) * 2 / 5) as u8)
    }
}

/// The colour of a formatting code.
fn code_colour(code: char) -> Option<[u8; 3]> {
    let rgb: u32 = match code {
        '0' => 0x000000,
        '1' => 0x0000AA,
        '2' => 0x00AA00,
        '3' => 0x00AAAA,
        '4' => 0xAA0000,
        '5' => 0xAA00AA,
        '6' => 0xFFAA00,
        '7' => 0xAAAAAA,
        '8' => 0x555555,
        '9' => 0x5555FF,
        'a' => 0x55FF55,
        'b' => 0x55FFFF,
        'c' => 0xFF5555,
        'd' => 0xFF55FF,
        'e' => 0xFFFF55,
        'f' => 0xFFFFFF,
        _ => return None,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Some([r, g, b])
}

/// The characters of a line with the colour of each, formatting codes applied and removed.
fn coloured(line: &str, base: [u8; 3]) -> Vec<(char, [u8; 3])> {
    let mut colour = base;
    let mut chars = line.chars();
    let mut out = Vec::new();
    while let Some(c) = chars.next() {
        if c == '\u{a7}' {
            match chars.next() {
                Some('r') => colour = base,
                Some(code) => colour = code_colour(code).unwrap_or(colour),
                None => {}
            }
        } else if !c.is_control() {
            out.push((c, colour));
        }
    }
    out
}

/// The width of letters in texels.
fn width(letters: &[Letter]) -> i32 {
    letters.iter().map(|l| l.advance).sum()
}

/// Whether a character is drawn over the one before it instead of after it.
fn is_mark(c: char) -> bool {
    matches!(u32::from(c),
        0x0300..=0x036F
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECD)
}

impl Canvas {
    fn new(width: i32, height: i32) -> Canvas {
        let n = (width * height) as usize;
        Canvas {
            width,
            height,
            fill: vec![None; n],
            outline: vec![None; n],
        }
    }

    fn square(
        layer: &mut [Option<[u8; 3]>],
        size: (i32, i32),
        at: (i32, i32),
        side: i32,
        c: [u8; 3],
    ) {
        for y in at.1.max(0)..(at.1 + side).min(size.1) {
            for x in at.0.max(0)..(at.0 + side).min(size.0) {
                layer[(y * size.0 + x) as usize] = Some(c);
            }
        }
    }

    /// Draws a glyph with its cell's left at `x` and its line's top at `y`; with `outline` each
    /// dot also marks the eight dots around it.
    fn draw(&mut self, glyph: &Glyph, x: i32, y: i32, colour: [u8; 3], outline: Option<[u8; 3]>) {
        let size = (self.width, self.height);
        let d = glyph.dot;
        for &(gx, gy, sheet) in &glyph.dots {
            // White sheets take the text colour; coloured symbols keep their shades.
            let c =
                std::array::from_fn(|k| (u32::from(sheet[k]) * u32::from(colour[k]) / 255) as u8);
            Canvas::square(&mut self.fill, size, (x + gx, y + gy), d, c);
            if let Some(o) = outline {
                Canvas::square(&mut self.outline, size, (x + gx - d, y + gy - d), 3 * d, o);
            }
        }
    }

    /// The inked part; `None` when nothing was drawn. `centre` and `head` are where the middle
    /// of the lines and the top of the first line lie on the canvas. When every dot of the ink
    /// is two texels wide, the picture has one pixel for them.
    fn crop(&self, centre: i32, head: i32) -> Option<TextPicture> {
        let ink: Vec<Option<[u8; 3]>> = self
            .fill
            .iter()
            .zip(&self.outline)
            .map(|(f, o)| f.or(*o))
            .collect();
        let width = self.width;
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (i, _) in ink.iter().enumerate().filter(|(_, c)| c.is_some()) {
            let (x, y) = (i as i32 % width, i as i32 / width);
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x), y1.max(y));
        }
        if x1 < x0 {
            return None;
        }
        let at = |x: i32, y: i32| {
            if x < width && y < self.height {
                ink[(y * width + x) as usize]
            } else {
                None
            }
        };
        // Blocks of 2 x 2 texels, counted from an even column and row.
        let even = (x0 & !1, y0 & !1);
        let coarse = (even.1..=y1).step_by(2).all(|y| {
            (even.0..=x1).step_by(2).all(|x| {
                let c = at(x, y);
                at(x + 1, y) == c && at(x, y + 1) == c && at(x + 1, y + 1) == c
            })
        });
        let scale = if coarse { 2 } else { 1 };
        if coarse {
            (x0, y0) = even;
        }
        let used = ((x1 - x0) / scale + 1, (y1 - y0) / scale + 1);
        let high = used.1.max(MIN_SIDE);
        let wide = used.0.max(high);
        let mut pixels = vec![0u8; (wide * high * 4) as usize];
        for y in 0..used.1 {
            for x in 0..used.0 {
                if let Some([r, g, b]) = at(x0 + x * scale, y0 + y * scale) {
                    let i = ((y * wide + x) * 4) as usize;
                    pixels[i..i + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
        Some(TextPicture {
            image: RgbaImage {
                width: wide as u32,
                height: high as u32,
                pixels,
            },
            scale,
            left: x0 - centre,
            top: y0 - head,
        })
    }
}

impl Font {
    /// A font whose sheets `load` reads; the Latin cells are `height` dots high and start
    /// `offset` font pixels under the top of a line.
    pub fn new(
        height: u32,
        offset: i32,
        load: impl Fn(&str) -> Option<RgbaImage> + Send + 'static,
    ) -> Font {
        Font {
            load: Box::new(load),
            latin_cell: (height.max(1), offset),
            sheets: HashMap::new(),
        }
    }

    /// The font of the game's packs; a later pack's file wins.
    pub fn from_packs(packs_dir: &Path, stack: &PackStack) -> Font {
        let dir = packs_dir.to_path_buf();
        let names: Vec<String> = stack.packs.iter().rev().map(|p| p.name.clone()).collect();
        let read = move |file: &str| {
            let path = format!("font/{file}");
            names
                .iter()
                .find_map(|pack| read_pack_file(&dir, pack, &path).ok())
        };
        let json = read("default8.json")
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let number = |key: &str| json.as_ref().and_then(|v| v.get(key)?.as_i64());
        let height = number("ascii_character_height").unwrap_or(8);
        let offset = number("ascii_character_y_offset").unwrap_or(0);
        Font::new(height as u32, offset as i32, move |file| {
            decode_image(&read(file)?, "png").ok()
        })
    }

    /// The glyph of `c`, from the Latin sheet when `latin_line` and it is there; `None` when no
    /// sheet holds it.
    fn glyph(&mut self, c: char, latin_line: bool) -> Option<Glyph> {
        let code = u32::from(c);
        let latin = latin_line && (0x21..0x7f).contains(&code);
        if code > 0xffff || c == ' ' {
            return None;
        }
        let file = if latin {
            "default8.png".to_string()
        } else {
            format!("glyph_{:02X}.png", code >> 8)
        };
        let load = &self.load;
        let sheet = self
            .sheets
            .entry(file)
            .or_insert_with_key(|f| load(f))
            .as_ref()?;
        let width = sheet.width / 16;
        let (height, offset, dot) = if latin {
            (self.latin_cell.0, self.latin_cell.1, 2)
        } else {
            // A cell is 8 font pixels high, whatever its resolution.
            (width, 0, (16 / width.max(1)).max(1) as i32)
        };
        let cell = code & 0xff;
        let (cx, cy) = (cell % 16 * width, cell / 16 * height);
        if width == 0 || cx + width > sheet.width || cy + height > sheet.height {
            return None;
        }
        let mut dots = Vec::new();
        let (mut first, mut last) = (i32::MAX, i32::MIN);
        for y in 0..height {
            for x in 0..width {
                let i = (((cy + y) * sheet.width + cx + x) * 4) as usize;
                let p = &sheet.pixels[i..i + 4];
                if p[3] < 128 {
                    continue;
                }
                let (tx, ty) = (x as i32 * dot, y as i32 * dot + offset * 2);
                dots.push((tx, ty, [p[0], p[1], p[2]]));
                first = first.min(tx);
                last = last.max(tx + dot);
            }
        }
        if dots.is_empty() {
            return None;
        }
        // One font pixel of space follows a letter. Latin letters keep the blank left of them in
        // their cell, the others are moved against the pen.
        let advance = if latin { last + 2 } else { last - first + 2 };
        Some(Glyph {
            dots,
            dot,
            left: if latin { 0 } else { first },
            advance,
        })
    }

    fn letter(&mut self, c: char, colour: [u8; 3], latin: bool) -> Letter {
        let glyph = self.glyph(c, latin);
        let advance = match &glyph {
            _ if is_mark(c) => 0,
            Some(g) => g.advance,
            None => BLANK,
        };
        Letter {
            c,
            colour,
            glyph,
            advance,
        }
    }

    /// The first four rows of the stored lines: a line wider than `max_width` font pixels is
    /// broken at a space, and a word wider than a row is cut and given a hyphen.
    fn rows(&mut self, lines: &[String], colour: [u8; 3], max_width: i32) -> Vec<Row> {
        // Widths count in whole font pixels, so half a pixel more still fits.
        let limit = max_width.max(1) * 2 + 1;
        let mut rows = Vec::new();
        for line in lines {
            if rows.len() >= LINES {
                break;
            }
            let chars = coloured(line, colour);
            // A line with any other character is drawn wholly from the sheets of all scripts,
            // so that its Latin letters and digits have the same size as the rest.
            let latin = chars.iter().all(|(c, _)| c.is_ascii());
            let mut rest: Vec<Letter> = chars
                .into_iter()
                .map(|(c, colour)| self.letter(c, colour, latin))
                .collect();
            loop {
                let (end, hyphen) = if width(&rest) <= limit {
                    (rest.len(), false)
                } else if let Some(space) = (0..rest.len())
                    .rev()
                    .find(|&i| rest[i].c == ' ' && width(&rest[..i]) <= limit)
                {
                    // The space ends the row: it takes part in the centring, not in the fit.
                    (space + 1, false)
                } else {
                    self.cut(&rest, latin, limit)
                };
                let mut letters: Vec<Letter> = rest.drain(..end).collect();
                if hyphen {
                    let before = letters.last().map_or(colour, |l| l.colour);
                    letters.push(self.letter('-', before, latin));
                }
                rows.push(Row { letters, latin });
                if rest.is_empty() || rows.len() >= LINES {
                    break;
                }
            }
        }
        rows
    }

    /// Where a word wider than a row is cut: how many of `letters` stay, and whether a hyphen
    /// follows them. At least one letter stays, so that every loop over the rows ends.
    fn cut(&mut self, letters: &[Letter], latin: bool, limit: i32) -> (usize, bool) {
        let hyphen = self.letter('-', [0; 3], latin).advance;
        let mut end = 0;
        while end < letters.len() {
            // A letter and the marks over it stay together.
            let marks = letters[end + 1..].iter().take_while(|l| is_mark(l.c));
            let next = end + 1 + marks.count();
            if end > 0 && width(&letters[..next]) + hyphen > limit {
                break;
            }
            end = next;
        }
        match letters.get(end) {
            // Only a letter wider than a whole row gets here: the space ends its row.
            Some(l) if l.c == ' ' => (end + 1, false),
            next => (end, next.is_some()),
        }
    }

    /// The picture of up to four rows, each centred; `None` when there is nothing to show.
    pub fn picture(&mut self, lines: &[String], style: TextStyle) -> Option<TextPicture> {
        let max = style.max_width.max(1) * 2;
        let centre = max / 2 + HEAD;
        let mut canvas = Canvas::new(centre * 2, HEAD + LINE_TEXELS * LINES as i32 + HEAD);
        let rows = self.rows(lines, style.colour, style.max_width);
        for (row, Row { letters, latin }) in rows.iter().enumerate() {
            // Latin lines are centred on whole font pixels, so that they need no half ones.
            let pen_end = width(letters);
            let start = if *latin {
                (centre - pen_end / 2) & !1
            } else {
                centre - pen_end / 2
            };
            let top = HEAD + row as i32 * LINE_TEXELS;
            let (mut pen, mut origin) = (0, 0);
            for letter in letters {
                // A mark sits in the cell of the letter before it.
                if !is_mark(letter.c) {
                    origin = pen - letter.glyph.as_ref().map_or(0, |g| g.left);
                    pen += letter.advance;
                }
                let Some(glyph) = &letter.glyph else {
                    continue;
                };
                let (ink, outline) = if style.glow {
                    (letter.colour, Some(outline_of(letter.colour)))
                } else {
                    (darken(letter.colour), None)
                };
                canvas.draw(glyph, start + origin, top, ink, outline);
            }
        }
        canvas.crop(centre, HEAD)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up font. Latin cells are 8 x 8 with a block of `w` columns and 7 rows, where `w`
    /// is 1 for `i`, else 5. Page 0 holds an `A` of 6 x 10 dots, page 0x0E a letter of 6 x 8 dots
    /// at U+0E01 and a mark of 2 x 2 dots at U+0E31.
    pub(crate) fn made_up() -> Font {
        Font::new(8, 0, |file| {
            let (cell, inks): (u32, Vec<(u32, [u32; 4])>) = match file {
                "default8.png" => (
                    8,
                    (0x21..0x7f)
                        .map(|c| {
                            let w = if c == u32::from('i') { 1 } else { 5 };
                            (c, [0, 0, w, 7])
                        })
                        .collect(),
                ),
                "glyph_00.png" => (16, vec![(0x41, [1, 4, 7, 14])]),
                "glyph_0E.png" => (16, vec![(0x01, [2, 6, 8, 14]), (0x31, [4, 2, 6, 4])]),
                _ => return None,
            };
            let side = cell * 16;
            let mut pixels = vec![0u8; (side * side * 4) as usize];
            for (c, [x0, y0, x1, y1]) in inks {
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (px, py) = (c % 16 * cell + x, c / 16 * cell + y);
                        let i = ((py * side + px) * 4) as usize;
                        pixels[i..i + 4].copy_from_slice(&[255; 4]);
                    }
                }
            }
            Some(RgbaImage {
                width: side,
                height: side,
                pixels,
            })
        })
    }

    const PLAIN: TextStyle = TextStyle {
        colour: [200, 100, 0],
        glow: false,
        max_width: 90,
    };

    fn pixel(p: &TextPicture, x: i32, y: i32) -> [u8; 4] {
        let (x, y) = ((x - p.left) / p.scale, (y - p.top) / p.scale);
        let i = ((y * p.image.width as i32 + x) * 4) as usize;
        p.image.pixels[i..i + 4].try_into().unwrap()
    }

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_letter_has_its_size_and_is_centred() {
        let p = made_up().picture(&lines(&["A"]), PLAIN).unwrap();
        // 5 x 7 font pixels, one pixel each; the advance of 6 font pixels is centred.
        assert_eq!((p.left, p.top, p.scale), (-6, 0, 2));
        assert_eq!((p.image.width, p.image.height), (16, 16));
        assert_eq!(pixel(&p, -6, 0), [98, 49, 0, 255]);
        assert_eq!(pixel(&p, 3, 13), [98, 49, 0, 255]);
        assert_eq!(pixel(&p, 4, 0)[3], 0);
        assert_eq!(pixel(&p, -6, 14)[3], 0);
    }

    #[test]
    fn lines_are_ten_font_pixels_apart_and_only_four_show() {
        let p = made_up()
            .picture(&lines(&["A", "", "iA", "A", "A"]), PLAIN)
            .unwrap();
        assert_eq!(p.top, 0);
        assert_eq!(p.image.height as i32 * p.scale, 3 * LINE_TEXELS + 14);
        // "iA" advances 2 and 6 font pixels.
        assert_eq!(pixel(&p, -8, 2 * LINE_TEXELS)[3], 255);
        assert_eq!(pixel(&p, -6, 2 * LINE_TEXELS)[3], 0);
        assert_eq!(pixel(&p, -4, 2 * LINE_TEXELS)[3], 255);
    }

    #[test]
    fn glow_has_the_full_colour_and_an_outline() {
        let glow = TextStyle {
            glow: true,
            colour: [0, 0, 0],
            ..PLAIN
        };
        let p = made_up().picture(&lines(&["A"]), glow).unwrap();
        assert_eq!((p.left, p.top), (-8, -2));
        assert_eq!(pixel(&p, -6, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(&p, -8, -2), [240, 235, 204, 255]);
        assert_eq!(pixel(&p, 5, 15), [240, 235, 204, 255]);
        let coloured = TextStyle {
            colour: [100, 200, 50],
            ..glow
        };
        let p = made_up().picture(&lines(&["A"]), coloured).unwrap();
        assert_eq!(pixel(&p, -6, 0), [100, 200, 50, 255]);
        assert_eq!(pixel(&p, -8, 0), [40, 80, 20, 255]);
    }

    #[test]
    fn colour_codes_and_reset_are_followed_and_others_skipped() {
        let got = coloured("a\u{a7}cb\u{a7}lc\u{a7}rd\u{a7}", [1, 2, 3]);
        let red = [255, 85, 85];
        assert_eq!(
            got,
            [('a', [1, 2, 3]), ('b', red), ('c', red), ('d', [1, 2, 3])]
        );
    }

    /// The rows as texts.
    fn shown(font: &mut Font, text: &[&str], max_width: i32) -> Vec<String> {
        let rows = font.rows(&lines(text), PLAIN.colour, max_width);
        rows.iter()
            .map(|r| r.letters.iter().map(|l| l.c).collect())
            .collect()
    }

    // In the made-up font a letter advances 6 font pixels, an `i` 2 and a space 4.

    #[test]
    fn a_wide_line_breaks_at_a_space_that_takes_part_in_the_centring() {
        let mut font = made_up();
        assert_eq!(shown(&mut font, &["AA AA A"], 16), ["AA ", "AA ", "A"]);
        assert_eq!(shown(&mut font, &["AA AA A"], 28), ["AA AA ", "A"]);
        let narrow = TextStyle {
            max_width: 14,
            ..PLAIN
        };
        let p = font.picture(&lines(&["AA AA"]), narrow).unwrap();
        // 12 font pixels of letters and 4 of the space: 2 left of the middle.
        assert_eq!((p.left, p.top), (-16, 0));
        assert_eq!(pixel(&p, -16, LINE_TEXELS)[3], 0);
        assert_eq!(pixel(&p, -12, LINE_TEXELS)[3], 255);
    }

    #[test]
    fn a_line_that_fits_exactly_stays_whole() {
        let mut font = made_up();
        assert_eq!(shown(&mut font, &["AA A"], 22), ["AA A"]);
        assert_eq!(shown(&mut font, &["AA A"], 21), ["AA ", "A"]);
    }

    #[test]
    fn a_long_word_starts_its_own_row_and_is_cut_with_a_hyphen() {
        let mut font = made_up();
        assert_eq!(shown(&mut font, &["A AAAA"], 18), ["A ", "AA-", "AA"]);
        // The hyphen takes the colour of the letter before it and counts for the centring.
        let narrow = TextStyle {
            max_width: 14,
            ..PLAIN
        };
        let p = font.picture(&lines(&["\u{a7}cAAA"]), narrow).unwrap();
        assert_eq!(p.left, -12);
        assert_eq!(pixel(&p, 0, 0), [126, 42, 42, 255]);
    }

    #[test]
    fn a_colour_code_goes_on_in_the_next_row() {
        let narrow = TextStyle {
            max_width: 6,
            ..PLAIN
        };
        let p = made_up().picture(&lines(&["\u{a7}cA A"]), narrow).unwrap();
        assert_eq!(pixel(&p, -6, LINE_TEXELS), [126, 42, 42, 255]);
    }

    #[test]
    fn four_rows_show_and_empty_lines_are_rows() {
        let mut font = made_up();
        assert_eq!(
            shown(&mut font, &["A A", "", "A A"], 6),
            ["A ", "A", "", "A "]
        );
    }

    #[test]
    fn a_width_under_one_letter_still_ends() {
        let mut font = made_up();
        assert_eq!(shown(&mut font, &["AA A"], 0), ["A-", "A ", "A"]);
        assert_eq!(
            shown(&mut font, &["\u{e01}\u{e31}\u{e01}"], 1)[0],
            "\u{e01}\u{e31}-"
        );
    }

    #[test]
    fn signs_break_as_in_the_game() {
        let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            return;
        };
        let stack = PackStack::open(dir.as_ref()).unwrap();
        let mut font = Font::from_packs(stack.dir(), &stack);
        for (text, width, rows) in [
            ("KITCHEN AREA", 60, &["KITCHEN ", "AREA"][..]),
            ("Bar & Beverage", 60, &["Bar & ", "Beverage"]),
            ("=========ddd", 60, &["=========-", "ddd"]),
            ("is no longer in use", 60, &["is no ", "longer in ", "use"]),
            ("==========", 60, &["=========="]),
            (
                "High-speed rail in nether",
                90,
                &["High-speed rail in ", "nether"],
            ),
            ("A lot of spruce logs", 90, &["A lot of spruce ", "logs"]),
        ] {
            assert_eq!(shown(&mut font, &[text], width), rows, "{text}");
        }
    }

    #[test]
    fn a_mark_lies_over_its_letter_and_takes_no_room() {
        let alone = made_up().picture(&lines(&["\u{e01}"]), PLAIN).unwrap();
        let marked = made_up()
            .picture(&lines(&["\u{e01}\u{e31}"]), PLAIN)
            .unwrap();
        // The letter starts at the pen: 6 dots and 2 of space, centred.
        assert_eq!((alone.left, alone.top), (-4, 6));
        assert_eq!(marked.left, -4);
        assert_eq!(marked.top, 2);
        // The mark's column 4 lies 2 right of the letter's first column (2).
        assert_eq!(pixel(&marked, -2, 2)[3], 255);
    }

    #[test]
    fn a_line_with_another_script_takes_every_letter_from_the_script_sheets() {
        let p = made_up().picture(&lines(&["A\u{e01}"]), PLAIN).unwrap();
        // Both letters are 6 dots with 2 of space: the A from page 0 starts at dot row 4.
        assert_eq!((p.left, p.top), (-8, 4));
        assert_eq!(pixel(&p, -8, 4)[3], 255);
        assert_eq!(pixel(&p, -2, 6)[3], 0);
        assert_eq!(pixel(&p, 0, 6)[3], 255);
    }

    #[test]
    fn nothing_to_show_gives_no_picture() {
        let mut font = made_up();
        assert_eq!(font.picture(&[], PLAIN), None);
        assert_eq!(font.picture(&lines(&["  ", "\u{4e00}"]), PLAIN), None);
    }
}
