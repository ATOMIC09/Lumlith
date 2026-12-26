//! The text for a problem report. It is made to be posted in public.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::{Counts, Facts, Textures, dimension_name};

/// Who must not be named in a path.
struct Hidden {
    home: Option<PathBuf>,
    users: Vec<String>,
    world: Option<String>,
}

impl Hidden {
    fn of_this_computer(world: Option<String>) -> Hidden {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let home = var("USERPROFILE")
            .or_else(|| var("HOME"))
            .map(PathBuf::from);
        let mut users: Vec<String> = ["USERNAME", "USER"]
            .into_iter()
            .filter_map(|name| var(name)?.into_string().ok())
            .collect();
        // The home folder's name is not always the user's.
        let folder = home.as_deref().and_then(Path::file_name);
        users.extend(folder.and_then(|n| n.to_str()).map(str::to_owned));
        Hidden { home, users, world }
    }

    /// The path with `/` between its parts, the home folder as `~`, and nothing that names the
    /// user, an account or the world.
    fn path(&self, path: &Path) -> String {
        let text = path.to_string_lossy();
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        let mut parts: Vec<&str> = text.split(['/', '\\']).collect();
        let mut out = Vec::new();
        if let Some(home) = &self.home {
            let home = home.to_string_lossy();
            let home: Vec<&str> = home
                .trim_end_matches(['/', '\\'])
                .split(['/', '\\'])
                .collect();
            let inside =
                parts.len() >= home.len() && home.iter().zip(&parts).all(|(a, b)| same(a, b));
            if inside {
                parts.drain(..home.len());
                out.push("~".to_owned());
            }
        }
        let mut after_users = false;
        for part in parts {
            let account = after_users && part.len() > 5 && part.bytes().all(|b| b.is_ascii_digit());
            after_users = same(part, "Users");
            out.push(if account {
                "<id>".to_owned()
            } else if self.world.as_deref().is_some_and(|w| same(w, part)) {
                "<world>".to_owned()
            } else {
                self.users
                    .iter()
                    .fold(part.to_owned(), |part, user| without(part, user))
            });
        }
        out.join("/")
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `part` with the name `user` replaced. A very short name is replaced only when it is the
/// whole part, or it would eat letters of other words.
fn without(part: String, user: &str) -> String {
    if same(&part, user) {
        return "<user>".to_owned();
    }
    let (lower, name) = (part.to_ascii_lowercase(), user.to_ascii_lowercase());
    if name.len() < 3 || !lower.contains(&name) {
        return part;
    }
    // ASCII lowering keeps every byte's place.
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in lower.match_indices(&name) {
        out.push_str(&part[from..at]);
        out.push_str("<user>");
        from = at + name.len();
    }
    out.push_str(&part[from..]);
    out
}

impl Facts {
    /// The plain lines of a problem report. `counts`, `textures` and `card` are what is known of
    /// them; `missing` are the identifiers of blocks that are not drawn.
    pub fn report(
        &self,
        counts: Option<&Counts>,
        textures: Option<&Textures>,
        missing: &[String],
        card: Option<&str>,
    ) -> String {
        let hidden = Hidden::of_this_computer(self.name.clone());
        self.report_hiding(&hidden, counts, textures, missing, card)
    }

    fn report_hiding(
        &self,
        hidden: &Hidden,
        counts: Option<&Counts>,
        textures: Option<&Textures>,
        missing: &[String],
        card: Option<&str>,
    ) -> String {
        let mut out = String::new();
        let mut line = |text: std::fmt::Arguments| {
            // Writing to a text cannot fail.
            let _ = writeln!(out, "{text}");
        };
        if let Some(edition) = self.edition {
            let version = self.saved_by.as_ref().map(|v| format!(" {v}"));
            let data = self.data_version.map(|v| format!(" (data version {v})"));
            line(format_args!(
                "World: {}{}{}",
                edition.name(),
                version.unwrap_or_default(),
                data.unwrap_or_default()
            ));
        }
        // Without the last part, which is the world's own.
        if let Some(folder) = self.folder.as_deref().and_then(Path::parent) {
            line(format_args!("Folder: {}", hidden.path(folder)));
        }
        if let Some(size) = self.size {
            line(format_args!("Size: {size} bytes"));
        }
        if !self.mods.is_empty() {
            line(format_args!("Mods: {}", self.mods.join(", ")));
        }
        if let Some(c) = counts {
            let chunks: Vec<String> = c
                .chunks
                .iter()
                .map(|(dim, n)| format!("{} {n}", dimension_name(*dim)))
                .collect();
            if !chunks.is_empty() {
                line(format_args!("Chunks: {}", chunks.join(", ")));
            }
            line(format_args!("Blocks: {}", c.blocks));
            line(format_args!("Kinds of blocks: {}", c.kinds));
            line(format_args!("Biomes: {}", c.biomes));
        }
        if !missing.is_empty() {
            line(format_args!("Missing blocks: {}", missing.join(", ")));
        }
        if let Some(textures) = textures {
            line(format_args!("Drawn with: {}", textures.name));
            line(format_args!(
                "Game files: {}",
                hidden.path(&textures.folder)
            ));
        }
        if let Some(card) = card {
            line(format_args!("Graphics card: {card}"));
        }
        line(format_args!("Lumlith {}", env!("CARGO_PKG_VERSION")));
        line(format_args!(
            "System: {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Edition;

    #[test]
    fn a_report_names_no_user_account_or_world() {
        let hidden = Hidden {
            home: Some(PathBuf::from(r"C:\Users\Somebody")),
            users: vec!["Somebody".to_owned()],
            world: Some("My Castle".to_owned()),
        };
        let facts = Facts {
            edition: Some(Edition::Java),
            saved_by: Some("26.4.1".to_owned()),
            data_version: Some(5141),
            folder: Some(PathBuf::from(
                r"c:\users\somebody\Users\1234567890\backup-SOMEBODY\My Castle\world",
            )),
            size: Some(12),
            mods: vec!["Fabric"],
            name: None,
        };
        let textures = Textures {
            name: "Java 1.20.4".to_owned(),
            folder: PathBuf::from("/mnt/somebody/versions/1.20.4"),
        };
        let counts = Counts {
            chunks: vec![(world::Dimension::Overworld, 3)],
            blocks: 7,
            kinds: 2,
            biomes: 1,
        };
        let missing = ["mod:thing".to_owned()];
        let text = facts.report_hiding(
            &hidden,
            Some(&counts),
            Some(&textures),
            &missing,
            Some("A card"),
        );
        let expected = format!(
            "World: Java 26.4.1 (data version 5141)\n\
             Folder: ~/Users/<id>/backup-<user>/<world>\n\
             Size: 12 bytes\n\
             Mods: Fabric\n\
             Chunks: overworld 3\n\
             Blocks: 7\n\
             Kinds of blocks: 2\n\
             Biomes: 1\n\
             Missing blocks: mod:thing\n\
             Drawn with: Java 1.20.4\n\
             Game files: /mnt/<user>/versions/1.20.4\n\
             Graphics card: A card\n\
             Lumlith {}\n\
             System: {} {}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        assert_eq!(text, expected);

        // What is not known or not counted yet has no line.
        let text = Facts::default().report_hiding(&hidden, None, None, &[], None);
        assert_eq!(text.lines().count(), 2, "{text}");
    }
}
