//! Where the tiles of the wall go.

use eframe::egui::{Rect, pos2};

use crate::theme::GAP;

/// The height of a row that holds only the drop tile.
const DROP_ROW: f32 = 72.0;
/// The least width of a world's tile.
const LEAST_WIDTH: f32 = 200.0;
/// The width a tile has at least when the wall scrolls.
const SCROLL_WIDTH: f32 = 240.0;
/// The shape the pictures are taken to have.
const ASPECT: f32 = 16.0 / 9.0;

/// The tiles of the wall, in points, from the top of its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    /// One rectangle per world, newest first, then the drop tile.
    pub tiles: Vec<Rect>,
    /// Height of the content; more than the window's when the wall scrolls.
    pub height: f32,
}

/// Lays out `worlds` worlds and the drop tile in a window of this size.
pub fn layout(worlds: usize, width: f32, height: f32) -> Wall {
    arrange(worlds, true, width, height)
}

/// Lays out `worlds` worlds alone, as the list of a file has them.
pub fn listed(worlds: usize, width: f32, height: f32) -> Wall {
    arrange(worlds, false, width, height)
}

fn arrange(worlds: usize, drop: bool, width: f32, height: f32) -> Wall {
    if worlds == 0 {
        return Wall {
            tiles: vec![Rect::from_min_max(pos2(0.0, 0.0), pos2(width, height))],
            height,
        };
    }
    let fitting = fitting(worlds, drop, width, height);
    // Two worlds alone are both kept in view, however wide the lower one is.
    if let Some((crop, wall)) = &fitting
        && (*crop <= 1.5_f32.ln() || (!drop && worlds == 2))
    {
        return wall.clone();
    }
    // Too many worlds: the wall scrolls. A wall that would not even reach the
    // bottom has not too many, and the best cropped one is kept instead.
    let scrolling = scrolling(worlds, drop, width);
    match fitting {
        Some((_, wall)) if scrolling.height < height => wall,
        _ => scrolling,
    }
}

/// The layout with everything in view whose worst tile is cropped least, and that crop.
fn fitting(worlds: usize, drop: bool, width: f32, height: f32) -> Option<(f32, Wall)> {
    // The items after the newest world: the other worlds and the drop tile.
    let items = worlds - 1 + usize::from(drop);
    let mut best: Option<(f32, Wall)> = None;
    for beside in [4, 2, 0] {
        if beside > items {
            continue;
        }
        let rest = items - beside;
        let fewest = usize::from(rest > 0);
        for rows in fewest..=rest {
            let sizes = spread(rest, rows);
            let Some(wall) = exact(beside, &sizes, drop, width, height) else {
                continue;
            };
            let Some(crop) = worst_crop(&wall, worlds) else {
                continue;
            };
            if best.as_ref().is_none_or(|(c, _)| crop < *c) {
                best = Some((crop, wall));
            }
        }
    }
    best
}

/// The largest crop among the world tiles; `None` if one is too narrow or
/// as large as the newest.
fn worst_crop(wall: &Wall, worlds: usize) -> Option<f32> {
    let newest = wall.tiles[0].area();
    let mut worst: f32 = 0.0;
    for (i, tile) in wall.tiles[..worlds].iter().enumerate() {
        if tile.width() < LEAST_WIDTH || (i > 0 && tile.area() >= newest) {
            return None;
        }
        worst = worst.max((tile.width() / tile.height() / ASPECT).ln().abs());
    }
    Some(worst)
}

/// `count` items in `rows` rows, evenly, the earlier rows getting the fewer.
fn spread(count: usize, rows: usize) -> Vec<usize> {
    (0..rows)
        .map(|i| count / rows + usize::from(i >= rows - count % rows))
        .collect()
}

/// Columns of the top block: all of them, and those the newest world takes.
fn columns(beside: usize) -> (usize, usize) {
    match beside {
        4 => (4, 2),
        2 => (3, 2),
        _ => (1, 1),
    }
}

/// The left edge of column `i` of `n`, on whole points; column `n` ends at the width.
fn edge(i: usize, n: usize, width: f32) -> f32 {
    (i as f32 * (width + GAP) / n as f32).round()
}

/// The tiles from column `i` to column `j` of `n`, between two heights.
fn span(i: usize, j: usize, n: usize, width: f32, top: f32, bottom: f32) -> Rect {
    Rect::from_min_max(
        pos2(edge(i, n, width), top),
        pos2(edge(j, n, width) - GAP, bottom),
    )
}

/// The newest world and the items beside it, in the two rows from `ys`.
fn top_block(beside: usize, width: f32, ys: [(f32, f32); 2]) -> Vec<Rect> {
    let (all, newest) = columns(beside);
    let mut tiles = vec![span(0, newest, all, width, ys[0].0, ys[1].1)];
    if beside > 0 {
        for (top, bottom) in ys {
            for column in newest..all {
                tiles.push(span(column, column + 1, all, width, top, bottom));
            }
        }
    }
    tiles
}

/// One row of `count` tiles of equal width.
fn row(count: usize, width: f32, top: f32, bottom: f32) -> impl Iterator<Item = Rect> {
    (0..count).map(move |i| span(i, i + 1, count, width, top, bottom))
}

/// The layout whose rows fill `height` exactly.
fn exact(beside: usize, sizes: &[usize], drop: bool, width: f32, height: f32) -> Option<Wall> {
    let rows = 2 + sizes.len();
    // A last row of one item holds the drop tile alone.
    let drop_alone = drop && sizes.last() == Some(&1);
    let full = rows - usize::from(drop_alone);
    let taken = if drop_alone { DROP_ROW + GAP } else { 0.0 };
    let each = (height - taken + GAP) / full as f32 - GAP;
    if each < 1.0 {
        return None;
    }
    let y = |j: usize| {
        let top = (j as f32 * (each + GAP)).round();
        if j < full {
            (top, ((j + 1) as f32 * (each + GAP)).round() - GAP)
        } else {
            (height - DROP_ROW, height)
        }
    };
    let mut tiles = top_block(beside, width, [y(0), y(1)]);
    for (i, &count) in sizes.iter().enumerate() {
        let (top, bottom) = y(2 + i);
        tiles.extend(row(count, width, top, bottom));
    }
    Some(Wall { tiles, height })
}

/// The layout for more worlds than fit: rows at 16:9 that scroll like a page.
fn scrolling(worlds: usize, drop: bool, width: f32) -> Wall {
    let items = worlds - 1 + usize::from(drop);
    let wanted = if width < 900.0 { 2 } else { 4 };
    let beside = [wanted, 2, 0]
        .into_iter()
        .find(|&b| b <= wanted && b <= items)
        .unwrap_or(0);
    let fit = ((width + GAP) / (SCROLL_WIDTH + GAP)).floor().max(1.0) as usize;
    let rest = items - beside;
    let sizes = spread(rest, rest.div_ceil(fit));

    let (all, _) = columns(beside);
    let column = (width + GAP) / all as f32 - GAP;
    let each = if beside == 0 {
        (width / ASPECT - GAP) / 2.0
    } else {
        column / ASPECT
    };
    let each = each.round();
    let ys = [(0.0, each), (each + GAP, 2.0 * each + GAP)];
    let mut tiles = top_block(beside, width, ys);
    let mut bottom = ys[1].1;
    for (i, &count) in sizes.iter().enumerate() {
        let drop_alone = drop && count == 1 && i + 1 == sizes.len();
        let tall = if drop_alone {
            DROP_ROW
        } else if count == 1 {
            // A world alone in its row is not to be larger than the newest.
            each
        } else {
            let wide = (width + GAP) / count as f32 - GAP;
            (wide / ASPECT).round()
        };
        let top = bottom + GAP;
        bottom = top + tall;
        tiles.extend(row(count, width, top, bottom));
    }
    Wall {
        tiles,
        height: bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(f32, f32); 4] = [
        (800.0, 500.0),
        (1280.0, 800.0),
        (1600.0, 1000.0),
        (2560.0, 1440.0),
    ];

    fn each_case(mut check: impl FnMut(usize, f32, f32, Wall)) {
        for (w, h) in SIZES {
            for n in 1..=60 {
                check(n, w, h, layout(n, w, h));
            }
        }
    }

    /// Tiles grown by the gap to the right and below tile the grown window exactly.
    #[test]
    fn no_overlap_and_no_hole() {
        each_case(|n, w, h, wall| {
            let grown: Vec<Rect> = wall
                .tiles
                .iter()
                .map(|t| Rect::from_min_max(t.min, pos2(t.max.x + GAP, t.max.y + GAP)))
                .collect();
            let mut area = 0.0_f64;
            for (i, a) in grown.iter().enumerate() {
                assert!(a.min.x >= 0.0 && a.min.y >= 0.0, "{n} {w}x{h}");
                assert!(a.max.x <= w + GAP, "{n} {w}x{h}: {a:?}");
                assert!(a.max.y <= wall.height + GAP, "{n} {w}x{h}: {a:?}");
                area += f64::from(a.width()) * f64::from(a.height());
                for b in &grown[i + 1..] {
                    let both = a.intersect(*b);
                    assert!(
                        both.width() <= 0.0 || both.height() <= 0.0,
                        "{n} {w}x{h}: {a:?} over {b:?}"
                    );
                }
            }
            let whole = f64::from(w + GAP) * f64::from(wall.height + GAP);
            assert_eq!(area, whole, "{n} {w}x{h}");
            assert!(wall.height >= h, "{n} {w}x{h}: ends at {}", wall.height);
        });
    }

    #[test]
    fn newest_is_largest_and_order_is_kept() {
        each_case(|n, w, h, wall| {
            assert_eq!(wall.tiles.len(), n + 1);
            for tile in &wall.tiles[1..] {
                assert!(wall.tiles[0].area() > tile.area(), "{n} {w}x{h}: {tile:?}");
            }
            for pair in wall.tiles.windows(2) {
                let (a, b) = (pair[0].min, pair[1].min);
                assert!((a.y, a.x) < (b.y, b.x), "{n} {w}x{h}: {a:?} {b:?}");
            }
        });
    }

    #[test]
    fn worlds_are_not_narrow() {
        each_case(|n, w, h, wall| {
            for tile in &wall.tiles[..n] {
                assert!(tile.width() >= LEAST_WIDTH, "{n} {w}x{h}: {tile:?}");
            }
        });
    }

    #[test]
    fn few_fit_and_many_scroll() {
        for (w, h) in SIZES {
            assert_eq!(layout(5, w, h).height, h, "{w}x{h}");
            assert!(layout(60, w, h).height >= h);
        }
        assert!(layout(60, 800.0, 500.0).height > 500.0);
    }

    #[test]
    fn a_row_of_the_drop_tile_alone_is_low() {
        let wall = exact(0, &[1, 1], true, 800.0, 500.0).unwrap();
        assert_eq!(wall.tiles.last().unwrap().height(), DROP_ROW);
    }

    #[test]
    fn no_worlds_gives_one_tile() {
        let wall = layout(0, 800.0, 500.0);
        assert_eq!(wall.tiles.len(), 1);
        assert_eq!(wall.tiles[0].width(), 800.0);
        assert_eq!(wall.tiles[0].height(), 500.0);
    }

    #[test]
    fn a_list_has_a_tile_for_each_world_and_no_more() {
        for (w, h) in SIZES {
            for n in 2..=30 {
                let wall = listed(n, w, h);
                assert_eq!(wall.tiles.len(), n, "{n} {w}x{h}");
                assert!(wall.height >= h, "{n} {w}x{h}");
                for tile in &wall.tiles[1..] {
                    assert!(wall.tiles[0].area() > tile.area(), "{n} {w}x{h}");
                }
            }
            // Both of two are in view.
            assert_eq!(listed(2, w, h).height, h, "{w}x{h}");
        }
    }

    #[test]
    fn earlier_rows_get_the_fewer() {
        assert_eq!(spread(13, 3), [4, 4, 5]);
        assert_eq!(spread(6, 2), [3, 3]);
        assert_eq!(spread(0, 0), Vec::<usize>::new());
    }
}
