//! The tables hang together, and a package written from small files unpacks to them.

use std::collections::HashSet;

use super::package::{APP, File, Product};
use super::table::Table;
use super::*;

fn product(open: bool) -> Product<'static> {
    let file = |key, name| File {
        key,
        name,
        short: name,
        size: 3000,
        version: None,
    };
    Product {
        name: "Name",
        version: "1.2.3",
        files: vec![file(APP, "a.exe"), file("license", "l.txt")],
        open,
    }
}

fn all(open: bool) -> Vec<Table> {
    let product = product(open);
    let mut tables = package::tables(&product);
    tables.extend(ui::tables(&product));
    tables
}

/// The text of one column of every row of a table, "" for no value.
fn column(tables: &[Table], table: &str, column: &str) -> Vec<String> {
    let table = tables.iter().find(|t| t.name == table).unwrap();
    let at = table
        .columns
        .iter()
        .position(|c| c.name() == column)
        .unwrap();
    table
        .rows
        .iter()
        .map(|row| row[at].as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn keys_are_unique_and_rows_complete() {
    for table in all(true) {
        let mut keys = HashSet::new();
        for row in &table.rows {
            assert_eq!(row.len(), table.columns.len(), "{}", table.name);
            let key: Vec<String> = table
                .columns
                .iter()
                .zip(row)
                .filter(|(c, _)| c.is_primary_key())
                .map(|(_, v)| v.to_string())
                .collect();
            assert!(keys.insert(key), "{}", table.name);
        }
    }
}

#[test]
fn every_file_and_component_belongs_somewhere() {
    let tables = all(true);
    let components = column(&tables, "Component", "Component");
    for table in ["File", "Registry", "Shortcut", "RemoveFile"] {
        for c in column(&tables, table, "Component_") {
            assert!(components.contains(&c), "{table}: {c}");
        }
    }
    let in_feature = column(&tables, "FeatureComponents", "Component_");
    assert!(components.iter().all(|c| in_feature.contains(c)));
    // A key path is a registry value of its own component.
    let values = column(&tables, "Registry", "Registry");
    let owners = column(&tables, "Registry", "Component_");
    let paths = column(&tables, "Component", "KeyPath");
    for (component, path) in components.iter().zip(paths) {
        let at = values.iter().position(|v| *v == path).unwrap();
        assert_eq!(&owners[at], component);
    }
}

#[test]
fn pages_have_their_controls() {
    for open in [false, true] {
        let tables = all(open);
        let pages = column(&tables, "Dialog", "Dialog");
        let owners = column(&tables, "Control", "Dialog_");
        let names = column(&tables, "Control", "Control");
        let next = column(&tables, "Control", "Control_Next");
        let has = |page: &str, control: &str| {
            owners
                .iter()
                .zip(&names)
                .any(|(p, c)| p == page && c == control)
        };
        for which in ["Control_First", "Control_Default", "Control_Cancel"] {
            for (page, control) in pages.iter().zip(column(&tables, "Dialog", which)) {
                // The page of messages has no default: see there.
                let none = control.is_empty() && page == "ErrorDlg";
                assert!(none || has(page, &control), "{page}: {which} {control}");
            }
        }
        for table in ["ControlEvent", "EventMapping"] {
            let pages = column(&tables, table, "Dialog_");
            for (page, control) in pages.iter().zip(column(&tables, table, "Control_")) {
                assert!(has(page, &control), "{table}: {page} {control}");
            }
        }
        // The Tab key goes round: from the first control back to it, over all with a next.
        for (page, first) in pages.iter().zip(column(&tables, "Dialog", "Control_First")) {
            if page == "ErrorDlg" {
                continue;
            }
            let of = |control: &str| {
                (0..names.len())
                    .find(|&i| owners[i] == *page && names[i] == control)
                    .unwrap()
            };
            let mut seen = HashSet::new();
            let mut at = of(&first);
            while seen.insert(at) {
                at = of(&next[at]);
            }
            assert_eq!(at, of(&first), "{page}");
            let linked = (0..names.len())
                .filter(|&i| owners[i] == *page && !next[i].is_empty())
                .count();
            assert_eq!(seen.len(), linked, "{page}");
        }
        // Pages that are opened exist.
        let events = column(&tables, "ControlEvent", "Event");
        let arguments = column(&tables, "ControlEvent", "Argument");
        for (event, argument) in events.iter().zip(&arguments) {
            if event == "NewDialog" || event == "SpawnDialog" {
                assert!(pages.contains(argument), "{argument}");
            }
        }
    }
}

#[test]
fn sequences_are_complete() {
    let tables = all(false);
    let execute = column(&tables, "InstallExecuteSequence", "Action");
    for action in [
        "AppSearch",
        "CostFinalize",
        "InstallInitialize",
        "RemoveExistingProducts",
        "RemoveRegistryValues",
        "RemoveShortcuts",
        "RemoveFiles",
        "InstallFiles",
        "CreateShortcuts",
        "WriteRegistryValues",
        "RegisterProduct",
        "PublishProduct",
        "InstallFinalize",
    ] {
        assert!(execute.iter().any(|a| a == action), "{action}");
    }
    let ui = column(&tables, "InstallUISequence", "Action");
    let pages = column(&tables, "Dialog", "Dialog");
    for page in [
        "WelcomeDlg",
        "ProgressDlg",
        "ExitDlg",
        "UserExitDlg",
        "FatalErrorDlg",
    ] {
        assert!(ui.iter().any(|a| a == page) && pages.iter().any(|p| p == page));
    }
    assert!(ui.iter().any(|a| a == "ExecuteAction"));
}

#[test]
fn no_restore_point_is_saved() {
    let tables = all(false);
    let at = column(&tables, "Property", "Property")
        .iter()
        .position(|p| p == "MSIFASTINSTALL")
        .unwrap();
    assert_eq!(column(&tables, "Property", "Value")[at], "1");
}

#[test]
fn only_the_variant_that_opens_runs_a_program() {
    assert!(!all(false).iter().any(|t| t.name == "CustomAction"));
    let events = column(&all(false), "ControlEvent", "Event");
    assert!(!events.iter().any(|e| e == "DoAction"));
    assert_eq!(
        column(&all(true), "CustomAction", "Action"),
        ["OpenProgram"]
    );
}

#[test]
fn entry_of_a_test_name_names_its_data_folder() {
    let values = column(&all(false), "Registry", "Value");
    let command = values.iter().find(|v| v.contains("--uninstall ")).unwrap();
    assert!(command.ends_with("--uninstall-data \"[LocalAppDataFolder]Name\""));
}

/// The width and height of a JPEG file, from the header of its first frame.
fn jpeg_size(data: &[u8]) -> (u32, u32) {
    let mut at = 2;
    loop {
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        // The frame headers, without the other markers of that range.
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let number = |i: usize| u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
            return (number(at + 7), number(at + 5));
        }
        at += 2 + length;
    }
}

#[test]
fn picture_has_the_shape_of_its_place() {
    let (width, height) = jpeg_size(include_bytes!("../../installer.jpg"));
    // 170 by 263 on the page.
    let shape = f64::from(width) / f64::from(height);
    assert!((shape - 170.0 / 263.0).abs() < 0.01, "{width} x {height}");
}

#[test]
fn package_unpacks_to_what_went_in() {
    let temp = std::env::temp_dir().join(format!("xtask-msi-{}", std::process::id()));
    std::fs::create_dir_all(temp.join("crates/xtask")).unwrap();
    let files = [
        ("app.exe", "the program"),
        ("LICENSE", "the licence"),
        ("THIRD-PARTY-LICENCES.txt", "the others"),
        ("crates/xtask/installer.jpg", "a picture"),
    ];
    for (name, text) in files {
        std::fs::write(temp.join(name), text).unwrap();
    }
    let output = temp.join("p.msi");
    build(&Setup {
        name: "Name",
        version: "1.2.3",
        root: &temp,
        app: &temp.join("app.exe"),
        output: &output,
        open: true,
    })
    .unwrap();
    let parts = unpack(&output).unwrap();
    std::fs::remove_dir_all(&temp).unwrap();
    let part = |name: &str| &parts.iter().find(|p| p.0 == name).unwrap().1;
    assert_eq!(part("file app"), b"the program");
    assert_eq!(part("file third_party"), b"the others");
    assert_eq!(part("stream Binary.picture"), b"a picture");
    let properties = String::from_utf8(part("table Property").clone()).unwrap();
    assert!(properties.contains(&codes::product("Name", "1.2.3")));
}
