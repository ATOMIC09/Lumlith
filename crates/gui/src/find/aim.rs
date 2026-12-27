//! Where the block of a chosen hit is brought to: not under the field and its card.

use eframe::egui::{Rect, Vec2, pos2};

use super::marks::REACH;

/// How far from the middle of `area` the block is to lie, so that its ring is clear of `field`,
/// the field with its card: nothing, or to the middle of the larger part beside or below it.
pub(super) fn aside(area: Rect, field: Rect) -> Vec2 {
    let middle = area.center();
    if !field.expand(REACH).contains(middle) {
        return Vec2::ZERO;
    }
    let beside = Rect::from_min_max(pos2(field.right(), area.top()), area.max);
    let below = Rect::from_min_max(pos2(area.left(), field.bottom()), area.max);
    // Not `Rect::area`: a part that is not there has none.
    let size = |r: Rect| r.width().max(0.0) * r.height().max(0.0);
    let free = if size(beside) >= size(below) {
        beside
    } else {
        below
    };
    free.center() - middle
}

#[cfg(test)]
mod tests {
    use eframe::egui::vec2;

    use super::*;

    /// Where the block comes to lie in a picture of this size with a card `high` points high,
    /// and the field with that card.
    fn lies(size: [f32; 2], high: f32) -> (Rect, Rect, eframe::egui::Pos2) {
        let area = Rect::from_min_size(pos2(0.0, 48.0), vec2(size[0], size[1]));
        let field = Rect::from_min_size(area.min + vec2(16.0, 16.0), vec2(300.0, high));
        (area, field, area.center() + aside(area, field))
    }

    #[test]
    fn in_a_large_window_it_is_the_middle() {
        let (area, _, at) = lies([1300.0, 900.0], 224.0);
        assert_eq!(at, area.center());
    }

    #[test]
    fn in_a_small_window_it_is_clear_of_the_card() {
        // Beside the card, or below it where that part is larger.
        for (size, high) in [([540.0, 420.0], 224.0), ([380.0, 600.0], 320.0)] {
            let (area, field, at) = lies(size, high);
            assert!(field.contains(area.center()));
            assert!(area.contains(at), "{at:?}");
            assert!(!field.expand(REACH).contains(at), "{at:?}");
        }
    }

    #[test]
    fn in_a_low_wide_window_it_is_beside_the_card() {
        let (area, field, at) = lies([560.0, 240.0], 260.0);
        assert_eq!(at.y, area.center().y);
        assert_eq!(at.x, (field.right() + area.right()) / 2.0);
    }
}
