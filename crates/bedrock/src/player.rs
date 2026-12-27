//! Where the player whose world it is was last.

use world::Dimension;

use crate::nbt::{Tag, read_root};

/// The key of the player of the world itself.
pub(crate) const LOCAL_PLAYER: &[u8] = b"~local_player";
/// The stored position is that of the eyes, this far above the feet.
const EYES: f64 = 1.62;
/// Beyond this a position is taken for damaged.
const FARTHEST: f64 = 3.2e7;

/// The dimension and the block the player's feet were in, from the player's record.
pub(crate) fn player_of(record: &[u8]) -> Option<(Dimension, [i32; 3])> {
    let (_, root, _) = read_root(record).ok()?;
    let dim = match root.get("DimensionId")?.as_int()? {
        0 => Dimension::Overworld,
        1 => Dimension::Nether,
        2 => Dimension::End,
        _ => return None,
    };
    let Some(Tag::List(pos)) = root.get("Pos") else {
        return None;
    };
    let [Tag::Float(x), Tag::Float(y), Tag::Float(z)] = pos.as_slice() else {
        return None;
    };
    let block = |v: f64| (v.is_finite() && v.abs() < FARTHEST).then(|| v.floor() as i32);
    // A little is added, as the eyes' height is not held exactly.
    let feet = f64::from(*y) - EYES + 0.01;
    Some((
        dim,
        [block((*x).into())?, block(feet)?, block((*z).into())?],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(dim: i32, pos: [f32; 3]) -> Vec<u8> {
        let name = |out: &mut Vec<u8>, ty: u8, name: &str| {
            out.push(ty);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        };
        let mut out = vec![10, 0, 0];
        name(&mut out, 3, "DimensionId");
        out.extend_from_slice(&dim.to_le_bytes());
        name(&mut out, 9, "Pos");
        out.push(5);
        out.extend_from_slice(&3i32.to_le_bytes());
        for v in pos {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(0);
        out
    }

    #[test]
    fn the_block_is_that_of_the_feet() {
        assert_eq!(
            player_of(&record(1, [-0.5, 65.62, 12.9])),
            Some((Dimension::Nether, [-1, 64, 12]))
        );
    }

    #[test]
    fn a_damaged_record_gives_none() {
        let good = record(0, [1.0, 70.0, 1.0]);
        assert_eq!(player_of(&good[..good.len() - 4]), None);
        assert_eq!(player_of(&record(7, [1.0, 70.0, 1.0])), None);
        assert_eq!(player_of(&record(0, [f32::NAN, 70.0, 1.0])), None);
        assert_eq!(player_of(b""), None);
    }
}
