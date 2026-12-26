//! The world's `level.dat` file.

use std::path::Path;

use world::WorldError;

use crate::nbt::{Tag, read_root};

/// The parsed `level.dat` of a Bedrock world.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelDat {
    /// Storage version from the file header.
    pub storage_version: u32,
    /// The `LevelName` field, if present and a string.
    pub level_name: Option<String>,
    /// The whole root compound.
    pub root: Tag,
}

impl LevelDat {
    /// Parses the bytes of a `level.dat` file.
    pub fn parse(bytes: &[u8]) -> Result<LevelDat, WorldError> {
        if bytes.len() < 8 {
            return Err(WorldError::Corrupt(format!(
                "level.dat is {} bytes, need at least 8",
                bytes.len()
            )));
        }
        let storage_version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let rest = &bytes[8..];
        if declared != rest.len() {
            return Err(WorldError::Corrupt(format!(
                "level.dat length field is {declared}, but {} bytes follow the header",
                rest.len()
            )));
        }
        let (_name, root, used) = read_root(rest)?;
        if used != rest.len() {
            return Err(WorldError::Corrupt(format!(
                "level.dat NBT uses {used} bytes, but the length field says {declared}"
            )));
        }
        let level_name = root
            .get("LevelName")
            .and_then(|t| t.as_str())
            .map(str::to_owned);
        Ok(LevelDat {
            storage_version,
            level_name,
            root,
        })
    }

    /// The first three numbers of the game version that opened the world last, such as
    /// `1.26.63`; `None` when the file does not say.
    pub fn last_opened_version(&self) -> Option<String> {
        let Some(Tag::List(list)) = self.root.get("lastOpenedWithVersion") else {
            return None;
        };
        match list.as_slice() {
            [Tag::Int(a), Tag::Int(b), Tag::Int(c), ..] => Some(format!("{a}.{b}.{c}")),
            _ => None,
        }
    }

    /// Reads and parses a `level.dat` file (opened read-only).
    pub fn read(path: &Path) -> Result<LevelDat, WorldError> {
        let bytes = std::fs::read(path)?;
        LevelDat::parse(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny NBT body: root compound with LevelName and StorageVersion.
    fn sample_nbt() -> Vec<u8> {
        let mut n = vec![10, 0, 0];
        // String LevelName = "Test"
        n.push(8);
        n.extend_from_slice(&9u16.to_le_bytes());
        n.extend_from_slice(b"LevelName");
        n.extend_from_slice(&4u16.to_le_bytes());
        n.extend_from_slice(b"Test");
        // Int StorageVersion = 10
        n.push(3);
        n.extend_from_slice(&14u16.to_le_bytes());
        n.extend_from_slice(b"StorageVersion");
        n.extend_from_slice(&10i32.to_le_bytes());
        n.push(0);
        n
    }

    fn file(version: u32, len_delta: i64, nbt: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&version.to_le_bytes());
        f.extend_from_slice(&((nbt.len() as i64 + len_delta) as u32).to_le_bytes());
        f.extend_from_slice(nbt);
        f
    }

    #[test]
    fn parses_hand_made_file() {
        let lv = LevelDat::parse(&file(10, 0, &sample_nbt())).unwrap();
        assert_eq!(lv.storage_version, 10);
        assert_eq!(lv.level_name.as_deref(), Some("Test"));
        assert_eq!(lv.root.get("StorageVersion"), Some(&Tag::Int(10)));
    }

    #[test]
    fn wrong_length_field_is_error() {
        assert!(LevelDat::parse(&file(10, 1, &sample_nbt())).is_err());
        assert!(LevelDat::parse(&file(10, -1, &sample_nbt())).is_err());
    }

    #[test]
    fn trailing_bytes_inside_declared_length_are_error() {
        let mut nbt = sample_nbt();
        nbt.push(0);
        assert!(LevelDat::parse(&file(10, 0, &nbt)).is_err());
    }

    #[test]
    fn last_opened_version_takes_three_numbers() {
        let level = |list: Vec<Tag>| LevelDat {
            storage_version: 10,
            level_name: None,
            root: Tag::Compound(vec![("lastOpenedWithVersion".to_owned(), Tag::List(list))]),
        };
        let numbers = [1, 26, 63, 1, 0].map(Tag::Int).to_vec();
        assert_eq!(
            level(numbers).last_opened_version().as_deref(),
            Some("1.26.63")
        );
        assert_eq!(level(vec![Tag::Int(1)]).last_opened_version(), None);
    }

    #[test]
    fn short_file_is_error() {
        assert!(LevelDat::parse(&[1, 2, 3]).is_err());
        assert!(LevelDat::parse(&[]).is_err());
    }
}
