//! Lines and shapes on whole physical pixels, at every display scale.

use eframe::egui::{Rect, pos2};

/// `points` as the nearest whole number of physical pixels, at least one, in points.
pub fn width(ppp: f32, points: f32) -> f32 {
    (points * ppp).round().max(1.0) / ppp
}

/// The pixel edge nearest to the place `at`, in points.
pub fn edge(ppp: f32, at: f32) -> f32 {
    (at * ppp).round() / ppp
}

/// `rect` with every side on its nearest pixel edge.
pub fn rect(ppp: f32, rect: Rect) -> Rect {
    let [left, right] = [rect.left(), rect.right()].map(|x| edge(ppp, x));
    let [top, bottom] = [rect.top(), rect.bottom()].map(|y| edge(ppp, y));
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

/// A square or other box of a fixed size around `centre`: the same number of pixels wherever
/// the centre lies.
pub fn around(ppp: f32, centre: eframe::egui::Pos2, size: eframe::egui::Vec2) -> Rect {
    let size = eframe::egui::vec2(width(ppp, size.x), width(ppp, size.y));
    let min = centre - size / 2.0;
    Rect::from_min_size(pos2(edge(ppp, min.x), edge(ppp, min.y)), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_whole_pixels() {
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            for points in [1.0, 2.0, 3.0, 4.0] {
                let pixels = width(ppp, points) * ppp;
                assert!((pixels - pixels.round()).abs() < 1e-4 && pixels >= 1.0);
            }
        }
        assert_eq!(width(1.0, 1.0), 1.0);
        assert_eq!(width(2.0, 1.0), 1.0);
        assert_eq!(width(1.25, 2.0) * 1.25, 3.0);
    }

    #[test]
    fn a_shape_keeps_its_size_wherever_it_is() {
        for x in [10.0, 10.3, 10.55, 11.9] {
            let square = around(1.25, pos2(x, x), eframe::egui::vec2(12.0, 12.0));
            assert!((square.width() * 1.25 - 15.0).abs() < 1e-3);
            assert!((square.left() * 1.25 - (square.left() * 1.25).round()).abs() < 1e-3);
        }
    }
}
