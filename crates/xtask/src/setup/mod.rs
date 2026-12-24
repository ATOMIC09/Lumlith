//! The installer for Windows: a Windows Installer package, written here table by table.

mod codes;
mod ico;
mod package;
mod table;
mod ui;

use std::io::{self, Cursor, Read, Write};
use std::path::Path;

use msi::{Column, Insert, Package, PackageType, Value};
use uuid::Uuid;

use package::{CABINET, File, ICON, Product};

/// What one package is made of.
pub struct Setup<'a> {
    /// The program's name: of the folders, the shortcuts and the entry in Windows' settings.
    pub name: &'a str,
    /// The version as text.
    pub version: &'a str,
    /// The workspace, with the licence files and the picture in it.
    pub root: &'a Path,
    /// The window's program.
    pub app: &'a Path,
    /// The package to write.
    pub output: &'a Path,
    /// Whether the last page offers to open the program.
    pub open: bool,
}

/// The picture at the left of the pages, in the workspace.
const PICTURE_FILE: &str = "crates/xtask/installer.jpg";

/// Writes the package.
pub fn build(setup: &Setup) -> Result<(), String> {
    // The name goes into folders, registry keys and formatted texts.
    if setup.name.is_empty() || !setup.name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("the name of a package is letters and digits".to_string());
    }
    let version = codes::version_numbers(setup.version)?;
    let read = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        std::fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))
    };
    // Key, installed name, name in the 8.3 form, source and version details.
    let sources = [
        (
            package::APP,
            "lumlith-app.exe",
            "LUMLIT~1.EXE",
            setup.app.to_path_buf(),
            Some(format!("{version}.0")),
        ),
        (
            "license",
            "LICENSE.txt",
            "LICENSE.txt",
            setup.root.join("LICENSE"),
            None,
        ),
        (
            "third_party",
            "THIRD-PARTY-LICENCES.txt",
            "THIRD-~1.TXT",
            setup.root.join("THIRD-PARTY-LICENCES.txt"),
            None,
        ),
    ];
    let mut files = Vec::new();
    let mut contents = Vec::new();
    for (key, name, short, source, version) in sources {
        let data = read(&source)?;
        files.push(File {
            key,
            name,
            short,
            size: data.len() as u64,
            version,
        });
        contents.push(data);
    }
    let product = Product {
        name: setup.name,
        version: &version,
        files,
        open: setup.open,
    };
    let picture = read(&setup.root.join(PICTURE_FILE))?;
    write(&product, &contents, &picture, setup.output)
        .map_err(|e| format!("cannot write the package: {e}"))
}

fn write(product: &Product, contents: &[Vec<u8>], picture: &[u8], output: &Path) -> io::Result<()> {
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(output)?;
    let mut msi = Package::create(PackageType::Installer, file)?;
    summary(&mut msi, product);
    for table in package::tables(product).iter().chain(&ui::tables(product)) {
        table.write(&mut msi)?;
    }
    // Tables whose values are streams of their own.
    for (table, name, data) in [
        ("Icon", ICON, ico::program_icon().as_slice()),
        ("Binary", ui::PICTURE, picture),
    ] {
        msi.create_table(
            table,
            vec![table::key("Name"), Column::build("Data").binary()],
        )?;
        msi.insert_rows(Insert::into(table).row(vec![table::s(name), Value::Binary]))?;
        msi.write_stream(&format!("{table}.{name}"))?
            .write_all(data)?;
    }
    let keys: Vec<&str> = product.files.iter().map(|f| f.key).collect();
    msi.write_stream(CABINET)?
        .write_all(&cabinet(&keys, contents)?)?;
    msi.flush()
}

/// The package's description of itself.
fn summary(msi: &mut Package<std::fs::File>, product: &Product) {
    let Product { name, version, .. } = *product;
    let summary = msi.summary_info_mut();
    summary.set_codepage(msi::CodePage::Windows1252);
    summary.set_title(format!("{name} {version} installer"));
    summary.set_subject(format!("{name}, a renderer for Minecraft worlds"));
    summary.set_author("Lumlith");
    summary.set_keywords(&["Installer".to_string()]);
    summary.set_comments(format!("Installs {name} for the current user."));
    summary.set_creating_application("xtask");
    summary.set_arch("x64");
    summary.set_languages(&[msi::LanguageId::from_id(1033)]);
    summary.set_uuid(Uuid::new_v4()); // the package code, new for each build
    summary.set_creation_time_to_now();
    summary.set_last_save_time_to_now();
    summary.set_page_count(500); // the oldest Windows Installer it needs: 5.0
    summary.set_word_count(2 | 8); // compressed, no administrator needed
    summary.set_doc_security(2);
}

/// The files in one MSZIP cabinet, named by their keys, in sequence order.
fn cabinet(keys: &[&str], contents: &[Vec<u8>]) -> io::Result<Vec<u8>> {
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(cab::CompressionType::MsZip);
    for key in keys {
        folder.add_file(*key);
    }
    let mut writer = builder.build(Cursor::new(Vec::new()))?;
    let mut remaining = contents.iter();
    while let Some(mut entry) = writer.next_file()? {
        let data = remaining.next().expect("one entry per file");
        entry.write_all(data)?;
    }
    Ok(writer.finish()?.into_inner())
}

/// Everything in a package, unpacked: the texts of its tables, its streams and the files of
/// its cabinet. Each part has a name.
pub fn unpack(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    parts(path).map_err(|e| format!("cannot unpack the package: {e}"))
}

fn parts(path: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut msi = msi::open(path)?;
    let mut parts = Vec::new();
    let tables: Vec<String> = msi.tables().map(|t| t.name().to_string()).collect();
    for table in tables {
        let mut texts = String::new();
        for row in msi.select_rows(msi::Select::table(table.clone()))? {
            for i in 0..row.len() {
                if let Value::Str(text) = &row[i] {
                    texts.push_str(text);
                    texts.push('\n');
                }
            }
        }
        parts.push((format!("table {table}"), texts.into_bytes()));
    }
    let streams: Vec<String> = msi.streams().collect();
    for stream in streams {
        let mut data = Vec::new();
        msi.read_stream(&stream)?.read_to_end(&mut data)?;
        if stream == CABINET {
            let mut cabinet = cab::Cabinet::new(Cursor::new(&data))?;
            let names: Vec<String> = cabinet
                .folder_entries()
                .flat_map(|f| f.file_entries())
                .map(|f| f.name().to_string())
                .collect();
            for name in names {
                let mut file = Vec::new();
                cabinet.read_file(&name)?.read_to_end(&mut file)?;
                parts.push((format!("file {name}"), file));
            }
        }
        parts.push((format!("stream {stream}"), data));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests;
