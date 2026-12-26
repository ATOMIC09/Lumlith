//! Which colour multiplies the faces that ask for a tint.

use blocks::{Rgb, Tint};
use world::BlockState;

use crate::state::{number, short_name};

/// The tint of a face with this `tintindex`; [`Tint::None`] for one the table does not know.
pub fn kind(state: &BlockState, tintindex: i32) -> Tint {
    let name = short_name(state);
    if matches!(name, "pink_petals" | "wildflowers") {
        return if tintindex == 1 {
            Tint::Grass
        } else {
            Tint::None
        };
    }
    if tintindex != 0 {
        return Tint::None;
    }
    match name {
        "grass_block" | "short_grass" | "fern" | "tall_grass" | "large_fern" | "potted_fern"
        | "sugar_cane" | "bush" => Tint::Grass,
        "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves"
        | "mangrove_leaves" | "vine" => Tint::Foliage,
        "birch_leaves" => Tint::Birch,
        "spruce_leaves" => Tint::Evergreen,
        "leaf_litter" => Tint::DryFoliage,
        "water_cauldron" | "water" | "bubble_column" => Tint::Water,
        "lily_pad" => Tint::Fixed(Rgb([0x20, 0x80, 0x30])),
        "attached_melon_stem" | "attached_pumpkin_stem" => Tint::Fixed(Rgb([0xE0, 0xC7, 0x1C])),
        "melon_stem" | "pumpkin_stem" => {
            let age = number(state, "age").min(7) as u8;
            Tint::Fixed(Rgb([age * 32, 255 - age * 8, age * 4]))
        }
        "redstone_wire" => Tint::Fixed(redstone(number(state, "power").min(15))),
        _ => Tint::None,
    }
}

/// The colour of redstone wire at a power from 0 to 15.
fn redstone(power: u32) -> Rgb {
    let f = power as f32 / 15.0;
    let red = f * 0.6 + if power == 0 { 0.3 } else { 0.4 };
    let green = f * f * 0.7 - 0.5;
    let blue = f * f * 0.6 - 0.7;
    Rgb([red, green, blue].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::PropValue;

    fn state(name: &str, key: &str, value: &str) -> BlockState {
        let property = (key.to_string(), PropValue::Str(value.to_string()));
        BlockState::new(format!("minecraft:{name}"), vec![property])
    }

    #[test]
    fn fixed_colours_follow_the_state() {
        let stem = kind(&state("melon_stem", "age", "7"), 0);
        assert_eq!(stem, Tint::Fixed(Rgb([224, 199, 28])));
        let off = kind(&state("redstone_wire", "power", "0"), 0);
        assert_eq!(off, Tint::Fixed(Rgb([77, 0, 0])));
        let full = kind(&state("redstone_wire", "power", "15"), 0);
        assert_eq!(full, Tint::Fixed(Rgb([255, 51, 0])));
    }

    #[test]
    fn the_index_matters() {
        let petals = state("pink_petals", "flower_amount", "1");
        assert_eq!(kind(&petals, 0), Tint::None);
        assert_eq!(kind(&petals, 1), Tint::Grass);
        let fern = state("fern", "a", "b");
        assert_eq!(kind(&fern, 0), Tint::Grass);
        assert_eq!(kind(&fern, 1), Tint::None);
    }
}
