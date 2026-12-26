//! What is known of an opened world and of the files that draw it, without reading chunks.

use std::path::{Path, PathBuf};

use crate::{Edition, Kind, OpenWorld, Packs};

/// The facts of an opened world; what is not known is `None` or empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The edition; `None` for the synthetic world.
    pub edition: Option<Edition>,
    /// The game version that saved the world, such as `26.4.1` or `1.26.63`.
    pub saved_by: Option<String>,
    /// The data version of a Java world.
    pub data_version: Option<i32>,
    /// The world's own folder, never the snapshot copy; for a world of a file its text.
    pub folder: Option<PathBuf>,
    /// The bytes of all files in the folder.
    pub size: Option<u64>,
    /// The mod loaders that have run a Java world.
    pub mods: Vec<&'static str>,
    /// The world's name, kept out of the report.
    pub(crate) name: Option<String>,
}

/// The game files that draw a world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Textures {
    /// The game and its version, such as `Java 1.20.4`.
    pub name: String,
    /// The folder of the jar, or the resource packs folder.
    pub folder: PathBuf,
}

impl OpenWorld {
    /// The facts that need no chunk. Looks at every file of the folder for the size, so it is
    /// not for the window's own thread.
    pub fn facts(&self) -> Facts {
        let folder = self
            .origin
            .as_ref()
            .map(|(dir, _)| std::path::absolute(dir).unwrap_or_else(|_| dir.clone()));
        let (saved_by, data_version, mods) = match &self.kind {
            Kind::Synthetic(_) => (None, None, Vec::new()),
            Kind::Bedrock(w, _) => (w.version_name().map(str::to_owned), None, Vec::new()),
            Kind::Java(w) => (
                w.version_name().map(str::to_owned),
                Some(w.data_version()).filter(|v| *v > 0),
                w.mods().to_vec(),
            ),
        };
        Facts {
            size: folder.as_deref().and_then(size_of),
            // The unpacked copy is neither named nor measured.
            folder: folder.or_else(|| self.in_file.clone()),
            edition: self.edition(),
            saved_by,
            data_version,
            mods,
            name: self.name(),
        }
    }
}

/// The bytes of all files in `dir`; `None` when a part cannot be read. Links are not followed.
fn size_of(dir: &Path) -> Option<u64> {
    let mut size = 0;
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            size += size_of(&entry.path())?;
        } else if kind.is_file() {
            size += entry.metadata().ok()?.len();
        }
    }
    Some(size)
}

impl Packs {
    /// What a world is drawn with. Reads the game's manifest for a Bedrock version.
    pub fn textures(&self) -> Textures {
        match self.java_version() {
            Some(version) => Textures {
                name: format!("Java {}", version.id),
                folder: self.dir().parent().unwrap_or(self.dir()).to_owned(),
            },
            None => Textures {
                name: match bedrock_version(self.dir()) {
                    Some(version) => format!("Bedrock {version}"),
                    None => "Bedrock".to_owned(),
                },
                folder: self.dir().to_owned(),
            },
        }
    }
}

/// The game's version, from the `appxmanifest.xml` two folders above the resource packs.
fn bedrock_version(packs: &Path) -> Option<String> {
    version_in(&manifest_text(packs)?)
}

/// The whole version number the manifest gives the game, build and all.
pub(crate) fn manifest_version(packs: &Path) -> Option<String> {
    identity_version(&manifest_text(packs)?).map(str::to_string)
}

/// The `appxmanifest.xml` of the game whose resource packs are in `packs`.
fn manifest_text(packs: &Path) -> Option<String> {
    let game = packs.parent()?.parent()?;
    let manifest = std::fs::read_dir(game).ok()?.flatten().find(|entry| {
        let name = entry.file_name();
        name.to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case("appxmanifest.xml"))
    })?;
    std::fs::read_to_string(manifest.path()).ok()
}

/// The version of the `Identity` element: `1.26.7101.0` is 1.26.71, the third number being
/// 100 times the last of the version, plus the build.
fn version_in(manifest: &str) -> Option<String> {
    let value = identity_version(manifest)?;
    let mut numbers = value.split('.').map(|n| n.parse::<u32>().ok());
    let (major, minor, third) = (numbers.next()??, numbers.next()??, numbers.next()??);
    Some(format!("{major}.{minor}.{}", third / 100))
}

/// The `Version` attribute of the `Identity` element, as written.
fn identity_version(manifest: &str) -> Option<&str> {
    let element = &manifest[manifest.find("<Identity")?..];
    let element = &element[..element.find('>')?];
    let (at, _) = element
        .match_indices("Version=")
        .find(|(at, _)| element[..*at].ends_with(char::is_whitespace))?;
    let mut value = element[at + "Version=".len()..].chars();
    let quote = value.next()?;
    let value = value.as_str();
    Some(&value[..value.find(quote)?])
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
