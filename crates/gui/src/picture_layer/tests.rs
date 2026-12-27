use eframe::egui::{Align2, Color32, Pos2, RawInput, pos2, vec2};

use super::*;
use crate::pins::{Kind, Pin, Pins};

const SIZE: [u32; 2] = [200, 120];
const GREY: u8 = 100;

fn blank() -> Pixels {
    let bytes = SIZE[0] as usize * SIZE[1] as usize * 3;
    Pixels {
        size: SIZE,
        rgb: vec![GREY; bytes],
    }
}

/// The picture with what `paint` paints in one frame of a window at `ppp`.
fn pictured(ppp: f32, mut paint: impl FnMut(&Painter)) -> Pixels {
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::fonts::system_fonts().unwrap());
    ctx.set_pixels_per_point(ppp);
    let mut picture = blank();
    for _ in 0..2 {
        picture = blank();
        let mut output = ctx.run_ui(RawInput::default(), |_| {
            Layer::painted(&ctx, [0.0; 2], &mut paint).draw(&mut picture);
        });
        output.textures_delta.clear();
    }
    picture
}

fn at(picture: &Pixels, x: u32, y: u32) -> [u8; 3] {
    let from = (y * SIZE[0] + x) as usize * 3;
    std::array::from_fn(|c| picture.rgb[from + c])
}

#[test]
fn a_square_fills_its_pixels_at_the_screens_scale() {
    for ppp in [1.0, 1.25, 2.0] {
        let picture = pictured(ppp, |painter| {
            let square = Rect::from_min_size(pos2(8.0, 8.0), vec2(16.0, 16.0));
            painter.rect_filled(square, 0.0, Color32::from_rgb(255, 0, 0));
        });
        let px = |v: f32| (v * ppp) as u32;
        assert_eq!(at(&picture, px(16.0), px(16.0)), [255, 0, 0]);
        assert_eq!(at(&picture, px(28.0), px(16.0)), [GREY; 3]);
    }
}

#[test]
fn half_alpha_is_laid_once_over_every_pixel() {
    let picture = pictured(1.0, |painter| {
        // Two triangles with an edge through the pixels' middles.
        let mut mesh = egui::Mesh::default();
        let square = Rect::from_min_size(pos2(10.0, 10.0), vec2(20.0, 20.0));
        mesh.add_colored_rect(square, Color32::from_rgba_premultiplied(128, 0, 0, 128));
        painter.add(mesh);
    });
    let half = at(&picture, 20, 20);
    assert!(half[0].abs_diff(178) <= 1 && half[1].abs_diff(50) <= 1);
    for y in 10..30 {
        for x in 10..30 {
            assert_eq!(at(&picture, x, y), half, "{x} {y}");
        }
    }
    assert_eq!(at(&picture, 30, 20), [GREY; 3]);
}

#[test]
fn a_letter_is_taken_from_the_atlas() {
    let picture = pictured(1.0, |painter| {
        let font = crate::fonts::regular(32.0);
        let middle = pos2(50.0, 50.0);
        painter.text(middle, Align2::CENTER_CENTER, "H", font, Color32::WHITE);
    });
    let light = picture.rgb.iter().filter(|&&v| v > 230).count();
    let changed = picture.rgb.iter().filter(|&&v| v != GREY).count();
    assert!(light > 30, "{light}");
    // The letter, not its whole box.
    assert!(changed < 32 * 32 * 3 / 2, "{changed}");
}

#[test]
fn a_pin_changes_the_picture_only_around_itself() {
    let tip = pos2(100.0, 90.0);
    let pins = [Pin {
        kind: Kind::Spawn,
        name: "World spawn".to_string(),
        x: 0,
        y: Some(0),
        z: 0,
    }];
    let mut held = Pins::new(None, "w");
    let clip = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 120.0));
    let picture = pictured(1.0, |painter| {
        let dim = world::Dimension::Overworld;
        held.paint(dim, &pins, painter, clip, |_| tip, &mut Vec::new());
    });
    let around = Rect::from_min_max(pos2(40.0, 35.0), pos2(160.0, 92.0));
    let mut changed = 0;
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            if at(&picture, x, y) != [GREY; 3] {
                changed += 1;
                assert!(around.contains(pos2(x as f32, y as f32)), "{x} {y}");
            }
        }
    }
    assert!(changed > 500, "{changed}");
    let nothing = pictured(1.0, |_| {});
    assert_eq!(nothing.rgb, blank().rgb);
}
