//! The versions of the game installed in a `.minecraft` folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::zip::{Archive, Error};

/// The data version of release 1.14, the oldest that `newest` takes: the first whose jar says
/// its own version, and whose block states and models have today's form.
const OLDEST_DATA_VERSION: u32 = 1952;

/// One installed version, as the `version.json` inside its jar describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The name of the version, such as `1.20.4`.
    pub id: String,
    /// The number of the version of the game's data; newer versions have higher ones.
    pub data_version: u32,
    /// True for releases.
    pub stable: bool,
    /// The jar file.
    pub jar: PathBuf,
}

impl Version {
    /// Reads the description of `jar` from the `version.json` of an archive of it.
    pub(crate) fn of(archive: &Archive, jar: &Path) -> Result<Version, Error> {
        let json: Value = serde_json::from_slice(&archive.read("version.json")?)
            .map_err(|e| Error::Bad(format!("version.json: {e}")))?;
        let id = json["id"].as_str();
        let data_version = json["world_version"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok());
        let stable = json["stable"].as_bool();
        match (id, data_version, stable) {
            (Some(id), Some(data_version), Some(stable)) => Ok(Version {
                // The jar of 1.14 says a long number of its own after the name.
                id: id.split(" / ").next().unwrap_or(id).to_string(),
                data_version,
                stable,
                jar: jar.to_path_buf(),
            }),
            _ => Err(Error::Bad("version.json lacks a field".to_string())),
        }
    }

    /// True when the folder of the jar is named like the version, so it is not a modified copy.
    fn in_own_folder(&self) -> bool {
        let folder = self.jar.parent().and_then(Path::file_name);
        folder.is_some_and(|f| f == self.id.as_str())
    }
}

/// What `jar` says of its version, if that can be read.
pub fn of_jar(jar: &Path) -> Option<Version> {
    let archive = Archive::open(jar, |n| n == "version.json").ok()?;
    Version::of(&archive, jar).ok()
}

/// The versions under `game/versions`, newest first; jars that cannot be read are left out.
pub fn installed(game: &Path) -> Vec<Version> {
    let Ok(folders) = fs::read_dir(game.join("versions")) else {
        return Vec::new();
    };
    let mut found: Vec<Version> = folders
        .filter_map(|folder| {
            let folder = folder.ok()?;
            let mut name = folder.file_name();
            name.push(".jar");
            let jar = folder.path().join(name);
            of_jar(&jar)
        })
        .collect();
    found.sort_by(|a, b| {
        (b.data_version, b.in_own_folder())
            .cmp(&(a.data_version, a.in_own_folder()))
            .then_with(|| a.jar.cmp(&b.jar))
    });
    found
}

/// The newest installed release from 1.14 on.
pub fn newest(game: &Path) -> Option<Version> {
    installed(game)
        .into_iter()
        .find(|v| v.stable && v.data_version >= OLDEST_DATA_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempDir, install};

    #[test]
    fn choosing_among_versions() {
        let dir = TempDir::new("choose");
        let game = dir.path();
        assert_eq!(newest(game), None);
        install(game, "1.13.2", "1.13.2", 1631, true);
        assert_eq!(newest(game), None);
        install(game, "1.14", "1.14 / 0a1b2c", 1952, true);
        assert_eq!(newest(game).unwrap().id, "1.14");
        install(game, "1.20.4", "1.20.4", 3700, true);
        // Copies sort before and after the folder of the same version.
        install(game, "0-copy", "1.20.4", 3700, true);
        install(game, "1.20.4-mod", "1.20.4", 3700, true);
        install(game, "24w-next", "24w-next", 3800, false);
        // A jar without `version.json`, a file that is no archive and an empty folder.
        let versions = game.join("versions");
        fs::create_dir_all(versions.join("1.12.2")).unwrap();
        let old = crate::testing::archive(&[crate::testing::Entry::stored("a", b"a")]);
        fs::write(versions.join("1.12.2/1.12.2.jar"), old).unwrap();
        fs::create_dir_all(versions.join("broken")).unwrap();
        fs::write(versions.join("broken/broken.jar"), b"not a zip").unwrap();
        fs::create_dir_all(versions.join("empty")).unwrap();

        let ids: Vec<u32> = installed(game).iter().map(|v| v.data_version).collect();
        assert_eq!(ids, [3800, 3700, 3700, 3700, 1952, 1631]);
        let chosen = newest(game).unwrap();
        assert_eq!((chosen.id.as_str(), chosen.stable), ("1.20.4", true));
        assert_eq!(chosen.jar, versions.join("1.20.4").join("1.20.4.jar"));
        assert_eq!(of_jar(&chosen.jar), Some(chosen));
        assert_eq!(of_jar(&versions.join("broken/broken.jar")), None);
    }
}
