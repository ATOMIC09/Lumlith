//! Beacons: a glass shell the size of the block with an obsidian base and a glowing core inside.
//! Only the core gives off light.

use blocks::{Face, Material, Model, Opacity};

use super::{parts_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The model of a beacon; `level` is the light its core gives.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    level: u8,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    // The game's table puts the core's image on the top, the base's on the bottom and the
    // shell's on the sides.
    let core = slot_image(&entry, Face::Up, 0)?;
    let base = slot_image(&entry, Face::Down, 0)?;
    let shell = slot_image(&entry, Face::North, 0)?;
    // The shell is glass like the glass block.
    let glass = Material {
        ior: 1.5,
        ..Material::plain(Opacity::Blend)
    };
    let solid = Material::plain(Opacity::Opaque);
    let glow = Material {
        emission: f32::from(level),
        ..solid
    };
    Some(parts_model(vec![
        placed([0.0; 3], [16.0; 3], |_| Some(shell.clone()), glass),
        placed(
            [2.0, 0.0, 2.0],
            [14.0, 3.0, 14.0],
            |_| Some(base.clone()),
            solid,
        ),
        placed([3.0; 3], [13.0; 3], |_| Some(core.clone()), glow),
    ]))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{bounds, image_of, resolve};
    use super::*;

    #[test]
    fn a_shell_a_base_and_a_core_that_alone_emits() {
        let model = model(&resolve, "beacon", 15).unwrap();
        let [shell, base, core] = &model.parts[..] else {
            panic!("three parts");
        };
        assert_eq!(bounds(shell), ([0.0; 3], [16.0; 3]));
        assert_eq!(shell.material.opacity, Opacity::Blend);
        assert_eq!(image_of(shell, Face::Up), "beacon_north");
        assert_eq!(bounds(base), ([2.0, 0.0, 2.0], [14.0, 3.0, 14.0]));
        assert_eq!(image_of(base, Face::Up), "beacon_down");
        assert_eq!(bounds(core), ([3.0; 3], [13.0; 3]));
        assert_eq!(image_of(core, Face::North), "beacon_up");
        let emission = [shell, base, core].map(|p| p.material.emission);
        assert_eq!(emission, [0.0, 0.0, 15.0]);
    }
}
