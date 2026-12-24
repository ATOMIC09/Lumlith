//! What the package installs, as tables: files, folders, shortcuts, registry values, the
//! upgrade rules and the order of the standard actions. Nothing here runs a program, but for
//! the one action of the variant that opens Lumlith at the end.

use msi::{Column, Value};

use super::codes;
use super::table::{Table, id, int, key, key_int, n, nullable, optional, s, text};
use super::ui::ERROR_PAGE;

/// The component with everything but the desktop shortcut.
const PROGRAM: &str = "program";
/// The component of the desktop shortcut, installed unless it was ticked off.
const DESKTOP: &str = "desktop";
/// The key of the program in the file table.
pub const APP: &str = "app";
/// The stream with the cabinet of the files.
pub const CABINET: &str = "files.cab";
/// The name of the program's icon in the package.
pub const ICON: &str = "lumlith.ico";
/// The action that opens the program, in the variant that has it.
pub const OPEN_ACTION: &str = "OpenProgram";

/// One installed file.
pub struct File {
    /// The key in the tables and the name in the cabinet.
    pub key: &'static str,
    /// The installed name.
    pub name: &'static str,
    /// The name in the old 8.3 form.
    pub short: &'static str,
    /// The content's length.
    pub size: u64,
    /// The version of the file's own version details, if it has any.
    pub version: Option<String>,
}

/// What the tables are made from.
pub struct Product<'a> {
    /// Of the folders, the shortcuts, the registry keys and the entry in Windows' settings.
    pub name: &'a str,
    /// Three numbers.
    pub version: &'a str,
    /// The files, in the order they have in the cabinet.
    pub files: Vec<File>,
    /// Whether the last page offers to open the program.
    pub open: bool,
}

/// All tables of the files, shortcuts, registry and order of actions.
pub fn tables(product: &Product) -> Vec<Table> {
    let mut tables = vec![
        properties(product),
        directories(product.name),
        components(product.name),
        features(product.name),
        feature_components(),
        files(&product.files),
        media(product.files.len()),
        remove_folders(),
        registry(product),
        shortcuts(product.name),
        app_search(),
        signatures(),
        reg_locator(product.name),
        upgrade(product.name, product.version),
        launch_condition(product.name),
        execute_sequence(),
    ];
    if product.open {
        tables.push(custom_action());
    }
    tables
}

fn properties(product: &Product) -> Table {
    let Product { name, version, .. } = product;
    // No ALLUSERS property: that is what makes the package per user.
    let mut rows = vec![
        ("ProductName", name.to_string()),
        ("ProductVersion", version.to_string()),
        ("Manufacturer", "Lumlith".to_string()),
        ("ProductLanguage", "1033".to_string()),
        ("ProductCode", codes::product(name, version)),
        ("UpgradeCode", codes::upgrade(name)),
        ("ARPPRODUCTICON", ICON.to_string()),
        // Windows' own entry is hidden: the package writes one that asks about the data.
        ("ARPSYSTEMCOMPONENT", "1".to_string()),
        ("ARPNOMODIFY", "1".to_string()),
        ("ARPNOREPAIR", "1".to_string()),
        // What the pages find or choose and the installation must see.
        (
            "SecureCustomProperties",
            "DESKTOPCHOICE;INSTALLDIR;NEWERFOUND;OLDERFOUND".to_string(),
        ),
        ("DefaultUIFont", "Body".to_string()),
        ("ErrorDialog", ERROR_PAGE.to_string()),
        // The tick of the first page; see the pages for why the choice is another property.
        ("DESKTOP", "1".to_string()),
        ("RMOPTION", "UseRM".to_string()),
        // No system restore point (bit 1): for a small program in the user's own folder,
        // saving one takes far longer than the installation.
        ("MSIFASTINSTALL", "1".to_string()),
    ];
    if product.open {
        rows.push(("LAUNCH", "1".to_string()));
    }
    Table {
        name: "Property",
        columns: vec![key("Property"), text("Value")],
        rows: rows.into_iter().map(|(k, v)| vec![s(k), s(v)]).collect(),
    }
}

fn directories(name: &str) -> Table {
    let rows = [
        ("TARGETDIR", "", "SourceDir".to_string()),
        ("LocalAppDataFolder", "TARGETDIR", ".".to_string()),
        ("ProgramsDir", "LocalAppDataFolder", "Programs".to_string()),
        ("INSTALLDIR", "ProgramsDir", codes::short_long(name)),
        ("ProgramMenuFolder", "TARGETDIR", ".".to_string()),
        ("DesktopFolder", "TARGETDIR", ".".to_string()),
    ];
    Table {
        name: "Directory",
        columns: vec![
            key("Directory"),
            nullable("Directory_Parent").id_string(72),
            text("DefaultDir"),
        ],
        rows: rows
            .into_iter()
            .map(|(dir, parent, default)| vec![s(dir), s(parent), s(default)])
            .collect(),
    }
}

fn components(name: &str) -> Table {
    // Per user: the key path of a component is a registry value of the user, not a file.
    let row = |component: &str, condition: &str, key_path: &str| {
        vec![
            s(component),
            s(codes::fixed(name, &format!("component/{component}"))),
            s("INSTALLDIR"),
            n(4 | 256), // registry key path, 64-bit
            s(condition),
            s(key_path),
        ]
    };
    Table {
        name: "Component",
        columns: vec![
            key("Component"),
            optional("ComponentId"),
            id("Directory_"),
            int("Attributes"),
            optional("Condition"),
            optional("KeyPath"),
        ],
        rows: vec![
            row(PROGRAM, "", "installed"),
            row(DESKTOP, "DESKTOPCHOICE <> \"0\"", "desktop"),
        ],
    }
}

fn features(name: &str) -> Table {
    Table {
        name: "Feature",
        columns: vec![
            key("Feature"),
            optional("Feature_Parent"),
            optional("Title"),
            optional("Description"),
            nullable("Display").int16(),
            int("Level"),
            optional("Directory_"),
            int("Attributes"),
        ],
        rows: vec![vec![
            s("Complete"),
            s(""),
            s(name),
            s(""),
            n(0),
            n(1),
            s("INSTALLDIR"),
            n(8), // never advertised
        ]],
    }
}

fn feature_components() -> Table {
    Table {
        name: "FeatureComponents",
        columns: vec![key("Feature_"), key("Component_")],
        rows: [PROGRAM, DESKTOP].map(|c| vec![s("Complete"), s(c)]).into(),
    }
}

fn files(files: &[File]) -> Table {
    let rows = files.iter().zip(1..).map(|(file, sequence)| {
        let name = if file.short == file.name {
            file.name.to_string()
        } else {
            format!("{}|{}", file.short, file.name)
        };
        let language = if file.version.is_some() { "1033" } else { "" };
        vec![
            s(file.key),
            s(PROGRAM),
            s(name),
            n(i32::try_from(file.size).unwrap_or(i32::MAX)),
            s(file.version.clone().unwrap_or_default()),
            s(language),
            n(512 | 16384), // vital, compressed
            n(sequence),
        ]
    });
    Table {
        name: "File",
        columns: vec![
            key("File"),
            id("Component_"),
            text("FileName"),
            Column::build("FileSize").int32(),
            optional("Version"),
            optional("Language"),
            nullable("Attributes").int16(),
            int("Sequence"),
        ],
        rows: rows.collect(),
    }
}

fn media(files: usize) -> Table {
    Table {
        name: "Media",
        columns: vec![
            key_int("DiskId"),
            int("LastSequence"),
            optional("DiskPrompt"),
            optional("Cabinet"),
            optional("VolumeLabel"),
            optional("Source"),
        ],
        rows: vec![vec![
            n(1),
            n(i32::try_from(files).unwrap_or(i32::MAX)),
            s(""),
            s(format!("#{CABINET}")), // "#": a stream inside the package
            s(""),
            s(""),
        ]],
    }
}

/// Folders of the user's profile must be listed for removal. Without a file name only the
/// folder goes, and only when it is empty: the program's own data is never touched.
fn remove_folders() -> Table {
    Table {
        name: "RemoveFile",
        columns: vec![
            key("FileKey"),
            id("Component_"),
            optional("FileName"),
            id("DirProperty"),
            int("InstallMode"),
        ],
        rows: ["INSTALLDIR", "ProgramsDir"]
            .map(|dir| {
                let row = format!("remove_{dir}");
                vec![s(row), s(PROGRAM), s(""), s(dir), n(2)] // at uninstalling
            })
            .into(),
    }
}

/// The command line of the entry in Windows' settings: the program asks, then has Windows
/// Installer remove the package. A test name's data lies in a folder of its own.
fn uninstall_command(name: &str) -> String {
    let mut command = format!("\"[#{APP}]\" --uninstall [ProductCode]");
    if name != "Lumlith" {
        command.push_str(&format!(" --uninstall-data \"[LocalAppDataFolder]{name}\""));
    }
    command
}

fn registry(product: &Product) -> Table {
    let own = format!("Software\\{}", product.name);
    let entry = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
        product.name
    );
    let size: u64 = product.files.iter().map(|f| f.size).sum();
    // Row, key, value's name, value ("#" starts a number), component.
    let mut rows: Vec<(&str, &str, &str, String, &str)> = vec![
        ("installed", &own, "Installed", "#1".into(), PROGRAM),
        ("folder", &own, "InstallDir", "[INSTALLDIR]".into(), PROGRAM),
        (
            "choice",
            &own,
            "DesktopShortcut",
            "[DESKTOPCHOICE]".into(),
            PROGRAM,
        ),
        ("desktop", &own, "Desktop", "#1".into(), DESKTOP),
    ];
    let values = [
        ("name", "DisplayName", product.name.to_string()),
        ("version", "DisplayVersion", product.version.to_string()),
        ("publisher", "Publisher", "Lumlith".to_string()),
        ("icon", "DisplayIcon", format!("[#{APP}]")),
        ("location", "InstallLocation", "[INSTALLDIR]".to_string()),
        ("size", "EstimatedSize", format!("#{}", size / 1024)),
        ("no_modify", "NoModify", "#1".to_string()),
        ("no_repair", "NoRepair", "#1".to_string()),
        (
            "uninstall",
            "UninstallString",
            uninstall_command(product.name),
        ),
        (
            "quiet",
            "QuietUninstallString",
            "msiexec.exe /x [ProductCode] /qn".to_string(),
        ),
    ];
    rows.extend(values.map(|(row, name, value)| (row, entry.as_str(), name, value, PROGRAM)));
    Table {
        name: "Registry",
        columns: vec![
            key("Registry"),
            int("Root"),
            text("Key"),
            optional("Name"),
            optional("Value"),
            id("Component_"),
        ],
        rows: rows
            .into_iter()
            .map(|(row, path, name, value, component)| {
                // 1: HKEY_CURRENT_USER
                vec![s(row), n(1), s(path), s(name), s(value), s(component)]
            })
            .collect(),
    }
}

fn shortcuts(name: &str) -> Table {
    let row = |shortcut: &str, folder: &str, component: &str| {
        vec![
            s(shortcut),
            s(folder),
            s(codes::short_long(name)),
            s(component),
            s(format!("[#{APP}]")), // a path, so the shortcut is not advertised
            s(""),
            s("Render Minecraft worlds"),
            Value::Null,
            s(""),
            Value::Null,
            Value::Null,
            s("INSTALLDIR"),
        ]
    };
    Table {
        name: "Shortcut",
        columns: vec![
            key("Shortcut"),
            id("Directory_"),
            text("Name"),
            id("Component_"),
            text("Target"),
            optional("Arguments"),
            optional("Description"),
            nullable("Hotkey").int16(),
            optional("Icon_"),
            nullable("IconIndex").int16(),
            nullable("ShowCmd").int16(),
            optional("WkDir"),
        ],
        rows: vec![
            row("start_menu", "ProgramMenuFolder", PROGRAM),
            row("on_desktop", "DesktopFolder", DESKTOP),
        ],
    }
}

/// What an installed version remembers: its folder and the choice of the desktop shortcut.
fn app_search() -> Table {
    Table {
        name: "AppSearch",
        columns: vec![key("Property"), key("Signature_")],
        rows: vec![
            vec![s("INSTALLDIR"), s("saved_folder")],
            vec![s("DESKTOPCHOICE"), s("saved_choice")],
        ],
    }
}

/// The searches are of registry values, not of files: Windows Installer still asks this table
/// about each of them, so it has to be there.
fn signatures() -> Table {
    Table {
        name: "Signature",
        columns: vec![
            key("Signature"),
            text("FileName"),
            optional("MinVersion"),
            optional("MaxVersion"),
            nullable("MinSize").int32(),
            nullable("MaxSize").int32(),
            nullable("MinDate").int32(),
            nullable("MaxDate").int32(),
            optional("Languages"),
        ],
        rows: Vec::new(),
    }
}

fn reg_locator(name: &str) -> Table {
    let row = |signature: &str, value: &str| {
        vec![
            s(signature),
            n(1), // HKEY_CURRENT_USER
            s(format!("Software\\{name}")),
            s(value),
            n(2 | 16), // the value itself, 64-bit
        ]
    };
    Table {
        name: "RegLocator",
        columns: vec![
            key("Signature_"),
            int("Root"),
            text("Key"),
            optional("Name"),
            nullable("Type").int16(),
        ],
        rows: vec![
            row("saved_folder", "InstallDir"),
            row("saved_choice", "DesktopShortcut"),
        ],
    }
}

fn upgrade(name: &str, version: &str) -> Table {
    let code = codes::upgrade(name);
    let part_of_key = |column: &str| Column::build(column).primary_key().nullable();
    Table {
        name: "Upgrade",
        columns: vec![
            Column::build("UpgradeCode").primary_key().text_string(38),
            part_of_key("VersionMin").text_string(20),
            part_of_key("VersionMax").text_string(20),
            part_of_key("Language").text_string(255),
            Column::build("Attributes").primary_key().int32(),
            optional("Remove"),
            id("ActionProperty"),
        ],
        rows: vec![
            // Older versions are found and removed.
            vec![
                s(code.clone()),
                s("0.0.0"),
                s(version),
                s(""),
                n(1 | 256), // keep features, lower bound included
                s(""),
                s("OLDERFOUND"),
            ],
            // Newer versions are only detected.
            vec![
                s(code),
                s(version),
                s(""),
                s(""),
                n(2), // detect only
                s(""),
                s("NEWERFOUND"),
            ],
        ],
    }
}

fn launch_condition(name: &str) -> Table {
    Table {
        name: "LaunchCondition",
        columns: vec![
            Column::build("Condition").primary_key().text_string(255),
            text("Description"),
        ],
        rows: vec![vec![
            s("Installed OR NOT NEWERFOUND"),
            s(format!(
                "A newer version of {name} is already installed, so nothing was changed."
            )),
        ]],
    }
}

/// An action table from names, conditions and places in the order.
pub fn sequence(name: &'static str, actions: &[(&str, &str, i32)]) -> Table {
    Table {
        name,
        columns: vec![
            key("Action"),
            optional("Condition"),
            nullable("Sequence").int16(),
        ],
        rows: actions
            .iter()
            .map(|&(action, condition, at)| vec![s(action), s(condition), n(at)])
            .collect(),
    }
}

fn execute_sequence() -> Table {
    let actions = [
        ("FindRelatedProducts", 25),
        ("AppSearch", 50),
        ("LaunchConditions", 100),
        ("ValidateProductID", 700),
        ("CostInitialize", 800),
        ("FileCost", 900),
        ("CostFinalize", 1000),
        ("MigrateFeatureStates", 1200),
        ("InstallValidate", 1400),
        ("InstallInitialize", 1500),
        ("RemoveExistingProducts", 1501),
        ("ProcessComponents", 1600),
        ("UnpublishFeatures", 1800),
        ("RemoveRegistryValues", 2600),
        ("RemoveShortcuts", 3200),
        ("RemoveFiles", 3500),
        ("InstallFiles", 4000),
        ("CreateShortcuts", 4500),
        ("WriteRegistryValues", 5000),
        ("RegisterUser", 6000),
        ("RegisterProduct", 6100),
        ("PublishFeatures", 6300),
        ("PublishProduct", 6400),
        ("InstallFinalize", 6600),
    ];
    sequence(
        "InstallExecuteSequence",
        &actions.map(|(action, at)| (action, "", at)),
    )
}

/// Starts the installed program and does not wait for it: type 18 (a program of the File
/// table), plus 192 (no waiting, no result).
fn custom_action() -> Table {
    Table {
        name: "CustomAction",
        columns: vec![
            key("Action"),
            int("Type"),
            optional("Source"),
            optional("Target"),
        ],
        rows: vec![vec![s(OPEN_ACTION), n(18 + 192), s(APP), s("")]],
    }
}
