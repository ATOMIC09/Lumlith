//! The list of the licences of all libraries inside the two programs.

#[cfg(test)]
use std::collections::BTreeSet;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::{Workspace, output, sysroot};

/// The crates whose programs are released.
const PROGRAMS: [&str; 2] = ["gui", "cli"];
/// The starts of the names of licence and notice files, in capitals.
const FILE_NAMES: [&str; 6] = [
    "LICENSE",
    "LICENCE",
    "COPYING",
    "COPYRIGHT",
    "NOTICE",
    "UNLICENSE",
];
/// Folders of a crate that are not built into the programs.
const NOT_BUILT: [&str; 4] = ["tests", "test", "examples", "benches"];
/// Where the list is written, in the workspace's root; git shows when it changes.
pub const FILE: &str = "THIRD-PARTY-LICENCES.txt";

/// A crate of another author that ends up in a program.
#[derive(Debug)]
struct Library {
    name: String,
    version: String,
    licence: String,
    authors: Vec<String>,
    folder: PathBuf,
    /// A licence file the crate names itself.
    named_file: Option<String>,
}

/// Each licence text once, with what it belongs to, in the order first seen.
#[derive(Default)]
struct Texts {
    all: Vec<(String, Vec<String>)>,
    /// The place of a text in `all`, by its words.
    places: HashMap<String, usize>,
}

impl Texts {
    fn add(&mut self, owner: String, text: &str) {
        // Line breaks and indents do not make a text another one.
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            return;
        }
        let place = *self.places.entry(words).or_insert_with(|| {
            let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
            self.all
                .push((lines.join("\n").trim_matches('\n').to_string(), Vec::new()));
            self.all.len() - 1
        });
        self.all[place].1.push(owner);
    }
}

/// Writes the list to [`FILE`] and says what it holds.
pub fn write(workspace: &Workspace) -> Result<(), String> {
    let (list, summary) = make(workspace)?;
    std::fs::write(workspace.root.join(FILE), list)
        .map_err(|e| format!("cannot write {FILE}: {e}"))?;
    print!("{summary}");
    Ok(())
}

/// Packages for another platform must leave the tracked Windows list alone.
pub fn print(workspace: &Workspace) -> Result<(), String> {
    let (list, summary) = make(workspace)?;
    print!("{list}");
    eprint!("{summary}");
    Ok(())
}

/// Makes the text of the list and of what is said about it, and writes nothing.
fn make(workspace: &Workspace) -> Result<(String, String), String> {
    let libraries = libraries(&workspace.metadata)?;
    let mut texts = Texts::default();
    let mut without = Vec::new();
    // The plain text of BSL-1.0, for a crate that brings none.
    let mut boost = None;
    for library in &libraries {
        let mut files = licence_files(&library.folder, library.named_file.as_deref())
            .map_err(|e| format!("cannot read the licence files of {}: {e}", library.name))?;
        // Of a choice of licences, the GPL is never the one taken here, so its text stays out.
        if offers_without_gpl(&library.licence) {
            files.retain(|(file, _)| !file.to_ascii_uppercase().contains("GPL"));
        }
        if files.is_empty() {
            without.push(library);
        }
        for (file, text) in files {
            if boost.is_none() && plain_boost(&text) {
                boost = Some(text.clone());
            }
            texts.add(
                format!("{} {} ({file})", library.name, library.version),
                &text,
            );
        }
    }
    let rust = std_library(&mut texts)?;

    // A crate without a file goes under the plain text of a licence it offers.
    let apache = sysroot()?.join("share/doc/rust/licenses/Apache-2.0.txt");
    let apache = std::fs::read_to_string(apache)
        .map_err(|e| format!("cannot read the toolchain's Apache-2.0 text: {e}"))?;
    let mut used = HashMap::new();
    for library in &without {
        let chosen = used_licence(&library.licence).and_then(|licence| {
            let text = match licence {
                "Apache-2.0" => Some(&apache),
                _ => boost.as_ref(),
            };
            Some((licence, text?))
        });
        let Some((licence, text)) = chosen else {
            return Err(format!(
                "{} {} has no licence file, and there is no standard text for '{}'",
                library.name, library.version, library.licence
            ));
        };
        let authors = if library.authors.is_empty() {
            String::new()
        } else {
            format!(", authors: {}", library.authors.join(", "))
        };
        texts.add(
            format!(
                "{} {}{authors} (no licence file; used under {licence})",
                library.name, library.version
            ),
            text,
        );
        used.insert((&library.name, &library.version), licence);
    }

    let mut out = String::from(
        "Lumlith contains the work of others: the libraries listed here and the Rust standard \
         library.\nTheir licences and copyright notices follow.\n\n\
         Libraries (name, version, licence, source)\n\n",
    );
    out += &format!(
        "Rust standard library, {rust}, MIT OR Apache-2.0, https://github.com/rust-lang/rust\n"
    );
    for l in &libraries {
        let under = used
            .get(&(&l.name, &l.version))
            .map_or_else(String::new, |u| format!(" (used under {u})"));
        out += &format!(
            "{}, {}, {}{under}, https://crates.io/crates/{}/{}\n",
            l.name, l.version, l.licence, l.name, l.version
        );
    }
    for (number, (text, owners)) in texts.all.iter().enumerate() {
        out += &format!("\n{}\nText {}. Belongs to:\n", "=".repeat(78), number + 1);
        for owner in owners {
            out += &format!("  {owner}\n");
        }
        out += &format!("\n{text}\n");
    }
    let mut summary = format!(
        "{FILE}: {} crates, {} texts, {} bytes\n",
        libraries.len(),
        texts.all.len(),
        out.len()
    );
    summary += &format!("crates without a licence file: {}\n", without.len());
    for l in without {
        let under = used[&(&l.name, &l.version)];
        summary += &format!(
            "  {} {}: {}, used under {under}\n",
            l.name, l.version, l.licence
        );
    }
    Ok((out, summary))
}

/// The licences an expression lets one choose from.
fn choices(expression: &str) -> impl Iterator<Item = &str> {
    expression
        .split(" OR ")
        .flat_map(|part| part.split('/'))
        .map(str::trim)
}

/// The licence whose standard text stands for a missing file, if the crate offers one.
fn used_licence(expression: &str) -> Option<&'static str> {
    // With an `AND` more than one text is owed, which this does not do.
    if expression.contains(" AND ") {
        return None;
    }
    ["Apache-2.0", "BSL-1.0"]
        .into_iter()
        .find(|known| choices(expression).any(|c| c == *known))
}

/// True when there is a choice and part of it is not the GPL or a relative of it.
fn offers_without_gpl(expression: &str) -> bool {
    !expression.contains(" AND ")
        && choices(expression).count() > 1
        && choices(expression).any(|c| !c.contains("GPL"))
}

/// True for the Boost licence alone, with nobody's copyright line in it.
fn plain_boost(text: &str) -> bool {
    text.trim_start().starts_with("Boost Software License")
        && !text
            .lines()
            .any(|l| l.trim_start().starts_with("Copyright"))
}

/// The crates outside the workspace that the programs need when they run, sorted.
fn libraries(metadata: &Value) -> Result<Vec<Library>, String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let packages: HashMap<String, Value> = list(&metadata["packages"])
        .into_iter()
        .map(|p| (text(&p["id"]), p))
        .collect();
    let nodes: HashMap<String, Value> = list(&metadata["resolve"]["nodes"])
        .into_iter()
        .map(|n| (text(&n["id"]), n))
        .collect();
    let ours: HashSet<String> = list(&metadata["workspace_members"])
        .iter()
        .map(text)
        .collect();
    let mut to_see: Vec<String> = ours
        .iter()
        .filter(|id| {
            packages
                .get(*id)
                .is_some_and(|p| PROGRAMS.contains(&p["name"].as_str().unwrap_or_default()))
        })
        .cloned()
        .collect();
    if to_see.len() != PROGRAMS.len() {
        return Err("cargo metadata lacks a program's crate".to_string());
    }
    let mut seen = HashSet::new();
    let mut found = BTreeMap::new();
    while let Some(id) = to_see.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let package = packages.get(&id).ok_or("a package is missing")?;
        // A macro runs while the program is built and is not inside it, nor is what it uses.
        let is_macro = list(&package["targets"])
            .iter()
            .any(|t| list(&t["kind"]).iter().any(|k| k == "proc-macro"));
        if is_macro {
            continue;
        }
        if !ours.contains(&id) {
            let manifest = PathBuf::from(text(&package["manifest_path"]));
            let library = Library {
                name: text(&package["name"]),
                version: text(&package["version"]),
                licence: package["license"]
                    .as_str()
                    .unwrap_or("see its licence file")
                    .to_string(),
                authors: list(&package["authors"]).iter().map(text).collect(),
                folder: manifest.parent().ok_or("a crate has no folder")?.into(),
                named_file: package["license_file"].as_str().map(str::to_string),
            };
            found.insert((library.name.clone(), library.version.clone()), library);
        }
        for dep in list(&nodes.get(&id).ok_or("a node is missing")?["deps"]) {
            // A normal dependency has no kind; `dev` and `build` are the others.
            if list(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                to_see.push(text(&dep["pkg"]));
            }
        }
    }
    Ok(found.into_values().collect())
}

/// The licence and notice files of a crate's folder and of the built folders in it, as path and
/// text, sorted by path.
fn licence_files(folder: &Path, named: Option<&str>) -> std::io::Result<Vec<(String, String)>> {
    let mut paths = BTreeMap::new();
    find_files(folder, "", &mut paths)?;
    if let Some(named) = named {
        paths.insert(named.to_string(), folder.join(named));
    }
    paths
        .into_iter()
        .map(|(name, path)| {
            let bytes = std::fs::read(path)?;
            Ok((name, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect()
}

/// Adds the licence files under `folder` to `paths`; `under` is its path in the crate.
fn find_files(
    folder: &Path,
    under: &str,
    paths: &mut BTreeMap<String, PathBuf>,
) -> std::io::Result<()> {
    // All that lies in a folder of licences is one.
    let of_licences = |name: &str| {
        let upper = name.to_ascii_uppercase();
        upper == "LICENSES" || upper == "LICENCES"
    };
    let all = under.split('/').any(of_licences);
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let upper = name.to_ascii_uppercase();
        if entry.path().is_dir() {
            if !NOT_BUILT.contains(&name.as_str()) {
                find_files(&entry.path(), &format!("{under}{name}/"), paths)?;
            }
        // A source file may be named after a licence.
        } else if all
            || !upper.ends_with(".RS") && FILE_NAMES.iter().any(|start| upper.starts_with(start))
        {
            paths.insert(format!("{under}{name}"), entry.path());
        }
    }
    Ok(())
}

/// Adds the notices and licences of the standard library from the toolchain's folder, and
/// returns the compiler's version.
fn std_library(texts: &mut Texts) -> Result<String, String> {
    let folder = sysroot()?.join("share/doc/rust");
    let read = |file: &str| {
        std::fs::read_to_string(folder.join(file))
            .map_err(|e| format!("cannot read the toolchain's {file}: {e}"))
    };
    let page = read("COPYRIGHT-library.html")?;
    let (own, others) = page
        .split_once("<h2 id=\"out-of-tree-dependencies\">")
        .ok_or("the toolchain's COPYRIGHT-library.html has another shape")?;
    let own = own.split_once("<body>").map_or(own, |(_, body)| body);
    texts.add(
        "Rust standard library (COPYRIGHT-library.html)".to_string(),
        &plain(own),
    );
    for (name, file, text) in notices(others) {
        texts.add(format!("Rust standard library: {name} ({file})"), &text);
    }
    // The licences the page names, as far as the toolchain has their texts.
    let named: HashSet<&str> = page
        .split("License:</b> ")
        .skip(1)
        .filter_map(|rest| rest.split('<').next())
        .flat_map(|expression| expression.split([' ', '(', ')', '/']))
        .collect();
    let mut named: Vec<&str> = named.into_iter().collect();
    named.sort_unstable();
    for licence in named {
        let file = format!("licenses/{licence}.txt");
        if folder.join(&file).is_file() {
            texts.add(format!("Rust standard library ({file})"), &read(&file)?);
        }
    }
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let version = output(Command::new(rustc).arg("--version"))?;
    Ok(version.split_whitespace().nth(1).unwrap_or("").to_string())
}

/// The notice files quoted in the page of the standard library: crate, file name and text.
fn notices(page: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for part in page.split("<h3>").skip(1) {
        let name = part.split("</h3>").next().unwrap_or_default();
        let name = name.trim_start_matches(['📦', ' ']);
        for quoted in part.split("<summary><code>").skip(1) {
            let file = quoted.split("</code>").next().unwrap_or_default();
            let text = quoted
                .split_once("<pre>")
                .and_then(|(_, rest)| rest.split_once("</pre>"));
            if let Some((text, _)) = text {
                found.push((name.to_string(), file.to_string(), unescape(text)));
            }
        }
    }
    found
}

/// A piece of a web page as plain text.
fn plain(page: &str) -> String {
    let mut text = String::new();
    for (i, part) in page.split('<').enumerate() {
        text += match part.split_once('>') {
            Some((_, after)) if i > 0 => after,
            _ => part,
        };
    }
    let mut out = String::new();
    let mut blank = false;
    for line in unescape(&text).lines().map(str::trim) {
        if line.is_empty() {
            blank = true;
            continue;
        }
        if blank && !out.is_empty() {
            out.push('\n');
        }
        blank = false;
        out += line;
        out.push('\n');
    }
    out
}

/// Turns the page's `&...;` back into characters.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let known = rest.find(';').filter(|&end| end <= 8).and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                code => char::from_u32(code.strip_prefix('#')?.parse().ok()?)?,
            };
            Some((c, end))
        });
        let (c, end) = known.unwrap_or(('&', 0));
        out.push(c);
        rest = &rest[end + 1..];
    }
    out + rest
}

/// What to say when the list in the file is not the one made now; `None` when it is.
#[cfg(test)]
fn difference(made: &str, file: &str) -> Option<String> {
    // A checkout on Windows may end the lines with `\r\n`.
    let file = file.replace("\r\n", "\n");
    if made == file {
        return None;
    }
    // Name and version of each line of the table of libraries.
    fn table(list: &str) -> BTreeSet<String> {
        list.lines()
            .skip_while(|line| !line.starts_with("Libraries ("))
            .skip(2)
            .take_while(|line| !line.is_empty())
            .map(|line| line.splitn(3, ", ").take(2).collect::<Vec<_>>().join(" "))
            .collect()
    }
    let (now, before) = (table(made), table(&file));
    let mut message = format!("{FILE} is out of date.\n");
    for (what, one, other) in [
        ("missing in the file", &now, &before),
        ("no longer used", &before, &now),
    ] {
        let names: Vec<&str> = one.difference(other).map(String::as_str).collect();
        if !names.is_empty() {
            message += &format!("{what}: {}\n", names.join(", "));
        }
    }
    if now == before {
        let same = made.split('\n').zip(file.split('\n'));
        let line = same.take_while(|(a, b)| a == b).count() + 1;
        message += &format!("the first line that differs: {line}\n");
    }
    message += &format!("run `cargo run -p xtask -- licences` and commit {FILE}");
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_a_made_up_crate() {
        let folder = std::env::temp_dir().join(format!("xtask-licences-{}", std::process::id()));
        for sub in ["LICENSES", "src/spin", "tests"] {
            std::fs::create_dir_all(folder.join(sub)).unwrap();
        }
        for (file, text) in [
            ("LICENSE-MIT", "Copyright (c) A\nsame words"),
            ("notice.txt", "Copyright (c) A same  words"),
            ("LICENSES/x.txt", "another"),
            ("README.md", "not one"),
            ("license.rs", "not one"),
            ("src/spin/LICENSE", "another"),
            ("tests/COPYRIGHT", "not built"),
        ] {
            std::fs::write(folder.join(file), text).unwrap();
        }
        let files = licence_files(&folder, None).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "LICENSE-MIT",
                "LICENSES/x.txt",
                "notice.txt",
                "src/spin/LICENSE"
            ]
        );
        let mut texts = Texts::default();
        for (name, text) in files {
            texts.add(name, &text);
        }
        assert_eq!(texts.all.len(), 2);
        assert_eq!(texts.all[0].1, ["LICENSE-MIT", "notice.txt"]);
    }

    #[test]
    fn choice_of_licence() {
        assert_eq!(used_licence("MIT OR Apache-2.0"), Some("Apache-2.0"));
        assert_eq!(used_licence("MIT/Apache-2.0"), Some("Apache-2.0"));
        assert_eq!(used_licence("BSL-1.0"), Some("BSL-1.0"));
        assert_eq!(used_licence("MIT"), None);
        assert_eq!(used_licence("Apache-2.0 AND MIT"), None);
        assert!(offers_without_gpl("Apache-2.0 OR GPL-2.0-only"));
        assert!(!offers_without_gpl("GPL-2.0-only"));
        assert!(!offers_without_gpl("MIT"));
        assert!(plain_boost(
            "Boost Software License - Version 1.0\n\nPermission"
        ));
        assert!(!plain_boost("Boost Software License\nCopyright (c) A"));
    }

    #[test]
    fn the_list_is_up_to_date() {
        let workspace = crate::workspace().unwrap();
        let (made, _) = make(&workspace).unwrap();
        let file = std::fs::read_to_string(workspace.root.join(FILE)).unwrap();
        if let Some(message) = difference(&made, &file) {
            panic!("{message}");
        }
    }

    #[test]
    fn what_differs_in_a_list() {
        let list = |rows: &str, text: &str| {
            format!("Head\n\nLibraries (name, version)\n\n{rows}\n{text}\n")
        };
        let made = list("a, 1.0, MIT\nb, 2.0, MIT\n", "words");
        assert_eq!(difference(&made, &made), None);
        assert_eq!(difference(&made, &made.replace('\n', "\r\n")), None);
        let said = |file: String| {
            let message = difference(&made, &file).unwrap();
            let lines: Vec<&str> = message.lines().collect();
            // Between the first line, which names the file, and the last, which says what to do.
            lines[1..lines.len() - 1].join("\n")
        };
        assert_eq!(
            said(list("a, 1.0, MIT\n", "words")),
            "missing in the file: b 2.0"
        );
        assert_eq!(
            said(list("a, 1.0, MIT\nb, 2.0, MIT\nc, 3.0, MIT\n", "words")),
            "no longer used: c 3.0"
        );
        assert_eq!(
            said(list("a, 1.0, MIT\nb, 2.0, MIT\n", "other words")),
            "the first line that differs: 8"
        );
    }

    #[test]
    fn page_to_text() {
        let page =
            "<h3>📦 a-1.0</h3><summary><code>L</code></summary><pre>x &#34;y&#34; &amp; z</pre>";
        assert_eq!(
            notices(page),
            [("a-1.0".into(), "L".into(), "x \"y\" & z".into())]
        );
        assert_eq!(
            plain("<p>\n  <b>a</b> &lt;b&gt;\n\n\n</p>c & d"),
            "a <b>\n\nc & d\n"
        );
    }
}
