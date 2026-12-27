//! Where the player whose world it is was last.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use world::Dimension;

use crate::nbt::{Tag, read_root};

/// The largest unpacked player file that is read.
const MAX_PLAYER: u64 = 16 << 20;
/// Beyond this a position is taken for damaged.
const FARTHEST: f64 = 3.2e7;
/// The folders of the player files: since release 26.1, and before it.
const FOLDERS: [&str; 2] = ["players/data", "playerdata"];

/// A dimension and a block in it.
pub(crate) type Position = (Dimension, [i32; 3]);

/// What `level.dat` says of its player.
pub(crate) enum InLevel {
    /// The player is stored in it.
    Stored(Option<Position>),
    /// It names the player's file.
    Owner([i32; 4]),
    Nothing,
}

impl InLevel {
    /// Reads the `Data` of `level.dat`.
    pub(crate) fn of(data: &Tag) -> InLevel {
        if let Some(player) = data.get("Player") {
            return InLevel::Stored(position(player));
        }
        match data.get("singleplayer_uuid").and_then(Tag::as_int_array) {
            Some(&[a, b, c, d]) => InLevel::Owner([a, b, c, d]),
            _ => InLevel::Nothing,
        }
    }
}

/// The position in a player's data.
fn position(player: &Tag) -> Option<Position> {
    let dimension = player.get("Dimension")?;
    let dim = match (dimension.as_str(), dimension.as_int()) {
        (Some("minecraft:overworld"), _) | (_, Some(0)) => Dimension::Overworld,
        (Some("minecraft:the_nether"), _) | (_, Some(-1)) => Dimension::Nether,
        (Some("minecraft:the_end"), _) | (_, Some(1)) => Dimension::End,
        _ => return None,
    };
    let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = player.get("Pos")?.as_list()? else {
        return None;
    };
    let block = |v: f64| (v.is_finite() && v.abs() < FARTHEST).then(|| v.floor() as i32);
    Some((dim, [block(*x)?, block(*y)?, block(*z)?]))
}

/// The file's name of the player with this id.
fn file_name(id: [i32; 4]) -> String {
    let hex: String = id.iter().map(|v| format!("{:08x}", *v as u32)).collect();
    format!(
        "{}-{}-{}-{}-{}.dat",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// The player files of one folder.
fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let paths = entries.filter_map(|e| Some(e.ok()?.path()));
    paths
        .filter(|p| p.extension().is_some_and(|e| e == "dat") && p.is_file())
        .collect()
}

fn read(path: &Path) -> Option<Position> {
    let mut bytes = Vec::new();
    GzDecoder::new(fs::File::open(path).ok()?)
        .take(MAX_PLAYER)
        .read_to_end(&mut bytes)
        .ok()?;
    position(&read_root(&bytes).ok()?.1)
}

/// Where the player of the world in `folder` was last: as `level.dat` stores it, else as the
/// file of the player it names does, else as the only player file does.
pub(crate) fn find(folder: &Path, level: &InLevel) -> Option<Position> {
    match level {
        InLevel::Stored(position) => *position,
        InLevel::Owner(id) => {
            let name = file_name(*id);
            FOLDERS
                .iter()
                .find_map(|f| read(&folder.join(f).join(&name)))
        }
        InLevel::Nothing => {
            let found = FOLDERS.iter().map(|f| files(&folder.join(f)));
            match found.into_iter().find(|f| !f.is_empty())?.as_slice() {
                [only] => read(only),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    /// A gzipped player file at this place in the overworld.
    fn player(x: f64) -> Vec<u8> {
        let name = |out: &mut Vec<u8>, ty: u8, name: &str| {
            out.push(ty);
            out.extend_from_slice(&(name.len() as u16).to_be_bytes());
            out.extend_from_slice(name.as_bytes());
        };
        let mut out = vec![10, 0, 0];
        name(&mut out, 3, "Dimension");
        out.extend_from_slice(&0i32.to_be_bytes());
        name(&mut out, 9, "Pos");
        out.push(6);
        out.extend_from_slice(&3i32.to_be_bytes());
        for v in [x, 64.0, -0.5] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.push(0);
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(&out).unwrap();
        packed.finish().unwrap()
    }

    #[test]
    fn the_stored_one_the_named_one_or_the_only_one() {
        let dir = std::env::temp_dir().join(format!("lumlith-player-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let files = dir.join("players").join("data");
        fs::create_dir_all(&files).unwrap();
        assert_eq!(find(&dir, &InLevel::Nothing), None);
        let id = [1, -1, 2, 3];
        assert_eq!(file_name(id), "00000001-ffff-ffff-0000-000200000003.dat");
        fs::write(files.join(file_name(id)), player(5.5)).unwrap();
        let at = |x| Some((Dimension::Overworld, [x, 64, -1]));
        assert_eq!(find(&dir, &InLevel::Nothing), at(5));
        fs::write(files.join("other.dat"), player(9.0)).unwrap();
        assert_eq!(find(&dir, &InLevel::Nothing), None);
        assert_eq!(find(&dir, &InLevel::Owner(id)), at(5));
        assert_eq!(find(&dir, &InLevel::Owner([0; 4])), None);
        fs::write(files.join(file_name(id)), b"damaged").unwrap();
        assert_eq!(find(&dir, &InLevel::Owner(id)), None);
        assert_eq!(find(&dir, &InLevel::Stored(at(7))), at(7));
        fs::remove_dir_all(&dir).unwrap();
    }
}
