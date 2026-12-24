//! The pages, as tables. Sizes are in Windows Installer's units, three to four pixels at 100%.

use msi::Column;

use super::package::{OPEN_ACTION, Product, sequence};
use super::table::{Table, id, int, key, key_int, n, nullable, optional, s, text};

/// The size of a page.
const WIDTH: i32 = 374;
const HEIGHT: i32 = 238;
/// The picture at the left; the line under it spans the page.
const PICTURE_WIDTH: i32 = 128;
const LINE: i32 = 197;
/// The left edge of what stands beside the picture, and its width.
const LEFT: i32 = 143;
const INNER: i32 = 214;
/// The buttons below the line.
const BUTTON_Y: i32 = 209;
const BUTTON_WIDTH: i32 = 66;
const BUTTON_HEIGHT: i32 = 18;
const RIGHT_BUTTON: i32 = 291;
const LEFT_BUTTON: i32 = 218;
/// The longest path the folder fields take; without it a long one is shown as empty.
const LONGEST: &str = "{260}";
/// The name of the picture in the Binary table.
pub const PICTURE: &str = "picture";

/// Attributes of controls.
const VISIBLE: i32 = 1;
const ACTIVE: i32 = VISIBLE | 2;
/// Text over the page's own colour, with `&` as a plain character or as the access key.
const LABEL: i32 = ACTIVE | 0x1_0000 | 0x2_0000;
const KEYED_LABEL: i32 = ACTIVE | 0x1_0000;
/// Attributes of pages: visible, modal, and the one more the pages for open files have.
const MODAL: i32 = 1 | 2;
const MODELESS: i32 = 1;
const FILES_IN_USE: i32 = 1 | 2 | 16;
/// The page Windows Installer puts its own messages and errors on.
const ERROR: i32 = 1 | 2 | 0x1_0000;
/// The name of that page.
pub const ERROR_PAGE: &str = "ErrorDlg";

/// One control of a page.
struct Control {
    name: &'static str,
    kind: &'static str,
    place: [i32; 4],
    attributes: i32,
    property: &'static str,
    text: String,
}

/// What a button does; the events of one button happen in the order written.
struct Event {
    control: &'static str,
    event: String,
    argument: String,
    condition: &'static str,
}

/// One page.
struct Page {
    name: &'static str,
    size: (i32, i32),
    attributes: i32,
    controls: Vec<Control>,
    events: Vec<Event>,
    /// Controls that hear of the installer's progress or choices: control, event, attribute.
    mappings: Vec<(&'static str, &'static str, &'static str)>,
    /// The controls in the order of the Tab key; the first has the focus.
    tab: Vec<&'static str>,
    /// What Enter and what Escape (and the window's cross) press.
    enter: &'static str,
    escape: &'static str,
}

impl Page {
    fn new(name: &'static str) -> Page {
        Page {
            name,
            size: (WIDTH, HEIGHT),
            attributes: MODAL,
            controls: Vec::new(),
            events: Vec::new(),
            mappings: Vec::new(),
            tab: Vec::new(),
            enter: "",
            escape: "",
        }
    }

    fn add(
        &mut self,
        name: &'static str,
        kind: &'static str,
        place: [i32; 4],
        attributes: i32,
        property: &'static str,
        text: impl Into<String>,
    ) {
        self.controls.push(Control {
            name,
            kind,
            place,
            attributes,
            property,
            text: text.into(),
        });
    }

    fn label(&mut self, name: &'static str, place: [i32; 4], style: &str, text: &str) {
        let text = format!("{{\\{style}}}{text}");
        self.add(name, "Text", place, LABEL, "", text);
    }

    /// A button below the line, at `x`.
    fn button(&mut self, name: &'static str, x: i32, text: &str) {
        let place = [x, BUTTON_Y, BUTTON_WIDTH, BUTTON_HEIGHT];
        self.add(name, "PushButton", place, ACTIVE, "", text);
    }

    fn on(&mut self, control: &'static str, event: &str, argument: &str, condition: &'static str) {
        self.events.push(Event {
            control,
            event: event.to_string(),
            argument: argument.to_string(),
            condition,
        });
    }

    /// The line over the buttons.
    fn line(&mut self, y: i32) {
        self.add("Line", "Line", [0, y, self.size.0, 0], VISIBLE, "", "");
    }

    /// A page with the picture at the left and a heading beside it.
    fn with_picture(name: &'static str, heading: &str) -> Page {
        let mut page = Page::new(name);
        let place = [0, 0, PICTURE_WIDTH, LINE];
        page.add("Picture", "Bitmap", place, VISIBLE, "", PICTURE);
        page.line(LINE);
        page.label("Heading", [LEFT, 16, INNER, 20], "Heading", heading);
        page
    }
}

/// The first page. There are two of it, for the desktop tick on and off: a property that was
/// emptied on a page comes back with its first value when the installation starts, so the
/// button says the choice outright, and each page has a tick of its own.
fn welcome(name: &str, version: &str, page_name: &'static str, tick: &'static str) -> Page {
    let mut page = Page::with_picture(page_name, &format!("Install {name}"));
    let version = format!("Version {version}");
    page.label("Version", [LEFT, 37, INNER, 12], "Grey", &version);
    let at = [LEFT, 69, INNER, 12];
    page.add("FolderLabel", "Text", at, KEYED_LABEL, "", "&Folder");
    let field = [LEFT, 83, INNER, 18];
    page.add("Folder", "PathEdit", field, ACTIVE, "INSTALLDIR", LONGEST);
    let browse = [RIGHT_BUTTON, 108, BUTTON_WIDTH, BUTTON_HEIGHT];
    page.add("Browse", "PushButton", browse, ACTIVE, "", "&Browse...");
    let at = [LEFT, 142, 150, 13];
    page.add("Desktop", "CheckBox", at, ACTIVE, tick, "&Desktop shortcut");
    page.button("Install", LEFT_BUTTON, "&Install");
    page.button("Cancel", RIGHT_BUTTON, "Cancel");

    page.on("Browse", "[Page]", page_name, "1");
    page.on("Browse", "NewDialog", "BrowseDlg", "1");
    // Stops here, with Windows' own message, if the folder cannot be used.
    page.on("Install", "SetTargetPath", "INSTALLDIR", "1");
    let (on, off) = if tick == "DESKTOP" {
        ("DESKTOP", "NOT DESKTOP")
    } else {
        ("DESKTOPOFF", "NOT DESKTOPOFF")
    };
    page.on("Install", "[DESKTOPCHOICE]", "1", on);
    page.on("Install", "[DESKTOPCHOICE]", "0", off);
    page.on("Install", "[Shown]", "1", "1");
    page.on("Install", "EndDialog", "Return", "1");
    page.on("Cancel", "SpawnDialog", "CancelDlg", "1");
    page.tab = vec![
        "FolderLabel",
        "Folder",
        "Browse",
        "Desktop",
        "Install",
        "Cancel",
    ];
    (page.enter, page.escape) = ("Install", "Cancel");
    page
}

/// The page behind "Browse", with Windows Installer's folder list.
fn browse() -> Page {
    let mut page = Page::new("BrowseDlg");
    page.line(LINE);
    let label = |page: &mut Page, name, y, text: &str| {
        page.add(name, "Text", [18, y, 40, 12], KEYED_LABEL, "", text);
    };
    label(&mut page, "LookLabel", 14, "&Look in");
    // Removable, fixed, remote and RAM disks.
    let volumes = ACTIVE | 0x1_0000 | 0x2_0000 | 0x4_0000 | 0x10_0000;
    let at = [60, 11, 225, 80];
    page.add("Look", "DirectoryCombo", at, volumes, "INSTALLDIR", "");
    let button = |page: &mut Page, name, x, text: &str| {
        page.add(name, "PushButton", [x, 11, 30, 18], ACTIVE, "", text);
    };
    button(&mut page, "Up", 293, "&Up");
    button(&mut page, "New", 327, "&New");
    let at = [18, 37, 339, 112];
    page.add("List", "DirectoryList", at, ACTIVE, "INSTALLDIR", "");
    label(&mut page, "FolderLabel", 161, "&Folder");
    let at = [60, 158, 297, 18];
    page.add("Folder", "PathEdit", at, ACTIVE, "INSTALLDIR", LONGEST);
    page.button("OK", LEFT_BUTTON, "OK");
    page.button("Cancel", RIGHT_BUTTON, "Cancel");

    page.on("Up", "DirectoryListUp", "0", "1");
    page.on("New", "DirectoryListNew", "0", "1");
    page.on("OK", "SetTargetPath", "INSTALLDIR", "1");
    page.on("Cancel", "Reset", "0", "1");
    for button in ["OK", "Cancel"] {
        let first = "Page = \"WelcomeDlg\"";
        page.on(button, "NewDialog", "WelcomeDlg", first);
        let second = "Page = \"WelcomeOffDlg\"";
        page.on(button, "NewDialog", "WelcomeOffDlg", second);
    }
    page.mappings = vec![("Look", "IgnoreChange", "IgnoreChange")];
    page.tab = vec![
        "LookLabel",
        "Look",
        "Up",
        "New",
        "List",
        "FolderLabel",
        "Folder",
        "OK",
        "Cancel",
    ];
    (page.enter, page.escape) = ("OK", "Cancel");
    page
}

fn progress(name: &str) -> Page {
    let mut page = Page::with_picture("ProgressDlg", &format!("Installing {name}"));
    page.attributes = MODELESS;
    let bar = [LEFT, 83, INNER, 11];
    // Smooth, not in blocks.
    page.add("Bar", "ProgressBar", bar, VISIBLE | 0x1_0000, "", "");
    page.button("Cancel", RIGHT_BUTTON, "Cancel");
    page.on("Cancel", "SpawnDialog", "CancelDlg", "1");
    page.mappings = vec![("Bar", "SetProgress", "Progress")];
    page.tab = vec!["Cancel"];
    (page.enter, page.escape) = ("Cancel", "Cancel");
    page
}

fn done(name: &str, open: bool) -> Page {
    let mut page = Page::with_picture("ExitDlg", &format!("{name} is installed"));
    let found = "You can find it in the Start menu.";
    page.label("Text", [LEFT, 42, INNER, 12], "Body", found);
    page.button("Finish", RIGHT_BUTTON, "&Finish");
    page.tab = vec!["Finish"];
    (page.enter, page.escape) = ("Finish", "Finish");
    if open {
        let at = [LEFT, 69, INNER, 13];
        let tick = format!("&Open {name}");
        page.add("Open", "CheckBox", at, ACTIVE, "LAUNCH", tick);
        page.on("Finish", "DoAction", OPEN_ACTION, "LAUNCH = \"1\"");
        page.tab.insert(0, "Open");
        // Escape and the cross close without opening anything: a button that is not seen.
        let hidden = [RIGHT_BUTTON, BUTTON_Y, 0, 0];
        page.add("Close", "PushButton", hidden, 2, "", "");
        page.on("Close", "EndDialog", "Return", "1");
        page.tab.push("Close");
        page.escape = "Close";
    }
    page.on("Finish", "EndDialog", "Return", "1");
    page
}

/// The page after a cancel or an error.
fn failed(page_name: &'static str, heading: &str) -> Page {
    let mut page = Page::with_picture(page_name, heading);
    page.label(
        "Text",
        [LEFT, 42, INNER, 12],
        "Body",
        "Nothing was changed.",
    );
    page.button("Close", RIGHT_BUTTON, "&Close");
    page.on("Close", "EndDialog", "Return", "1");
    page.tab = vec!["Close"];
    (page.enter, page.escape) = ("Close", "Close");
    page
}

/// The short question before cancelling.
fn cancel() -> Page {
    let mut page = Page::new("CancelDlg");
    page.size = (220, 82);
    page.line(48);
    let question = "Cancel the installation?";
    page.label("Text", [16, 18, 190, 14], "Body", question);
    for (name, x, text) in [("Yes", 82, "&Yes"), ("No", 148, "&No")] {
        page.add(name, "PushButton", [x, 56, 60, 18], ACTIVE, "", text);
    }
    page.on("Yes", "EndDialog", "Exit", "1");
    page.on("No", "EndDialog", "Return", "1");
    page.tab = vec!["No", "Yes"];
    (page.enter, page.escape) = ("No", "No");
    page
}

/// The pages Windows asks for when files of the program are open. The first is for Windows'
/// own way of closing a program, which asks it to close and never ends it by force.
fn in_use(name: &str, page_name: &'static str, restart_manager: bool) -> Page {
    let mut page = Page::with_picture(page_name, &format!("{name} is open"));
    page.attributes = FILES_IN_USE;
    let text = if restart_manager {
        "It has to close before it can be replaced."
    } else {
        "Close it, then choose Retry."
    };
    page.label("Text", [LEFT, 42, INNER, 12], "Body", text);
    let list = [LEFT, 60, INNER, 56];
    page.add("List", "ListBox", list, ACTIVE, "FileInUseProcess", "");
    if restart_manager {
        let choice = [LEFT, 126, INNER, 36];
        page.add("Choice", "RadioButtonGroup", choice, ACTIVE, "RMOPTION", "");
        page.button("OK", LEFT_BUTTON, "OK");
        page.on("OK", "RMShutdownAndRestart", "0", "RMOPTION = \"UseRM\"");
        page.on("OK", "EndDialog", "Return", "1");
        page.tab = vec!["Choice", "OK", "Cancel"];
        page.enter = "OK";
    } else {
        page.button("Retry", LEFT_BUTTON, "&Retry");
        page.on("Retry", "EndDialog", "Retry", "1");
        page.tab = vec!["Retry", "Cancel"];
        page.enter = "Retry";
    }
    page.button("Cancel", RIGHT_BUTTON, "Cancel");
    page.on("Cancel", "EndDialog", "Exit", "1");
    page.escape = "Cancel";
    page
}

/// The page of Windows Installer's messages. It asks for these names, shows the buttons a
/// message needs and leaves out the rest.
fn error() -> Page {
    let mut page = Page::new(ERROR_PAGE);
    page.size = (270, 108);
    page.attributes = ERROR;
    page.line(74);
    page.add("ErrorText", "Text", [16, 16, 238, 48], LABEL, "", "");
    let answers = [
        ("A", "&Abort", "ErrorAbort"),
        ("C", "Cancel", "ErrorCancel"),
        ("I", "&Ignore", "ErrorIgnore"),
        ("N", "&No", "ErrorNo"),
        ("O", "OK", "ErrorOk"),
        ("R", "&Retry", "ErrorRetry"),
        ("Y", "&Yes", "ErrorYes"),
    ];
    for (name, text, answer) in answers {
        page.add(name, "PushButton", [102, 82, 66, 18], ACTIVE, "", text);
        page.on(name, "EndDialog", answer, "1");
    }
    // No order for the Tab key, and no default: the buttons a message does not need are not
    // there, and nothing may name them.
    page
}

fn pages(product: &Product) -> Vec<Page> {
    let Product {
        name,
        version,
        open,
        ..
    } = *product;
    vec![
        welcome(name, version, "WelcomeDlg", "DESKTOP"),
        welcome(name, version, "WelcomeOffDlg", "DESKTOPOFF"),
        browse(),
        progress(name),
        done(name, open),
        failed("UserExitDlg", "Installation cancelled"),
        failed("FatalErrorDlg", "Installation failed"),
        cancel(),
        error(),
        in_use(name, "MsiRMFilesInUse", true),
        in_use(name, "FilesInUse", false),
    ]
}

/// All tables of the pages.
pub fn tables(product: &Product) -> Vec<Table> {
    let title = format!("{} {}", product.name, product.version);
    let mut dialogs = Vec::new();
    let mut controls = Vec::new();
    let mut events = Vec::new();
    let mut mappings = Vec::new();
    for page in &pages(product) {
        dialogs.push(vec![
            s(page.name),
            n(50),
            n(50),
            n(page.size.0),
            n(page.size.1),
            n(page.attributes),
            s(title.clone()),
            s(page.tab.first().copied().unwrap_or("ErrorText")),
            s(page.enter),
            s(page.escape),
        ]);
        for c in &page.controls {
            // The next control of the Tab key; the last leads back to the first.
            let next = page
                .tab
                .iter()
                .position(|&t| t == c.name)
                .map_or("", |i| page.tab[(i + 1) % page.tab.len()]);
            controls.push(vec![
                s(page.name),
                s(c.name),
                s(c.kind),
                n(c.place[0]),
                n(c.place[1]),
                n(c.place[2]),
                n(c.place[3]),
                n(c.attributes),
                s(c.property),
                s(c.text.clone()),
                s(next),
                s(""),
            ]);
        }
        for (e, order) in page.events.iter().zip(1..) {
            events.push(vec![
                s(page.name),
                s(e.control),
                s(e.event.clone()),
                s(e.argument.clone()),
                s(e.condition),
                n(order),
            ]);
        }
        for &(control, event, attribute) in &page.mappings {
            mappings.push(vec![s(page.name), s(control), s(event), s(attribute)]);
        }
    }
    let part_of_key = |column: &str| Column::build(column).primary_key().text_string(72);
    vec![
        Table {
            name: "Dialog",
            columns: vec![
                key("Dialog"),
                int("HCentering"),
                int("VCentering"),
                int("Width"),
                int("Height"),
                nullable("Attributes").int32(),
                optional("Title"),
                id("Control_First"),
                nullable("Control_Default").id_string(72),
                nullable("Control_Cancel").id_string(72),
            ],
            rows: dialogs,
        },
        Table {
            name: "Control",
            columns: vec![
                key("Dialog_"),
                key("Control"),
                id("Type"),
                int("X"),
                int("Y"),
                int("Width"),
                int("Height"),
                nullable("Attributes").int32(),
                nullable("Property").id_string(72),
                optional("Text"),
                nullable("Control_Next").id_string(72),
                optional("Help"),
            ],
            rows: controls,
        },
        Table {
            name: "ControlEvent",
            columns: vec![
                key("Dialog_"),
                key("Control_"),
                part_of_key("Event"),
                part_of_key("Argument"),
                nullable("Condition").primary_key().text_string(255),
                nullable("Ordering").int16(),
            ],
            rows: events,
        },
        Table {
            name: "EventMapping",
            columns: vec![
                key("Dialog_"),
                key("Control_"),
                key("Event"),
                id("Attribute"),
            ],
            rows: mappings,
        },
        text_styles(),
        check_boxes(),
        radio_buttons(),
        list_box(),
        ui_text(),
        error_texts(),
        ui_sequence(),
    ]
}

fn text_styles() -> Table {
    // Colours are red + 256 * green + 65536 * blue.
    let styles = [
        ("Body", "Segoe UI", 9, 0),
        ("Grey", "Segoe UI", 9, 0x005C_5C5C),
        ("Heading", "Segoe UI Semibold", 14, 0),
    ];
    Table {
        name: "TextStyle",
        columns: vec![
            key("TextStyle"),
            text("FaceName"),
            int("Size"),
            nullable("Color").int32(),
            nullable("StyleBits").int16(),
        ],
        rows: styles
            .map(|(style, face, size, color)| vec![s(style), s(face), n(size), n(color), n(0)])
            .into(),
    }
}

fn check_boxes() -> Table {
    Table {
        name: "CheckBox",
        columns: vec![key("Property"), optional("Value")],
        rows: ["DESKTOP", "DESKTOPOFF", "LAUNCH"]
            .map(|property| vec![s(property), s("1")])
            .into(),
    }
}

fn radio_buttons() -> Table {
    let row = |order: i32, value: &str, text: &str| {
        vec![
            s("RMOPTION"),
            n(order),
            s(value),
            n(0),
            n((order - 1) * 18),
            n(INNER),
            n(16),
            s(text),
            s(""),
        ]
    };
    Table {
        name: "RadioButton",
        columns: vec![
            key("Property"),
            key_int("Order"),
            text("Value"),
            int("X"),
            int("Y"),
            int("Width"),
            int("Height"),
            optional("Text"),
            optional("Help"),
        ],
        rows: vec![
            row(1, "UseRM", "C&lose it (recommended)"),
            row(
                2,
                "DontUseRM",
                "Leave it &open (Windows may need a restart)",
            ),
        ],
    }
}

/// Windows Installer fills the list of open programs itself; the table has to be there.
fn list_box() -> Table {
    Table {
        name: "ListBox",
        columns: vec![
            key("Property"),
            key_int("Order"),
            text("Value"),
            optional("Text"),
        ],
        rows: Vec::new(),
    }
}

/// Texts of Windows Installer's own parts: the name a new folder gets.
fn ui_text() -> Table {
    Table {
        name: "UIText",
        columns: vec![key("Key"), optional("Text")],
        rows: vec![vec![s("NewFolder"), s("Folder~1|New folder")]],
    }
}

/// Plainer sentences for the messages a folder that cannot be used leads to; `[2]` is the
/// folder or the file.
fn error_texts() -> Table {
    let texts = [
        (1303, "You cannot write to the folder [2]."),
        (1310, "The file [2] cannot be written."),
        (1317, "The folder [2] cannot be made."),
    ];
    Table {
        name: "Error",
        columns: vec![key_int("Error"), optional("Message")],
        rows: texts.map(|(code, text)| vec![n(code), s(text)]).into(),
    }
}

fn ui_sequence() -> Table {
    // -1, -2 and -3 are the pages after success, a cancel and an error.
    let first = "NOT Installed AND NOT Shown";
    let on = format!("{first} AND DESKTOPCHOICE <> \"0\"");
    let off = format!("{first} AND DESKTOPCHOICE = \"0\"");
    sequence(
        "InstallUISequence",
        &[
            ("FatalErrorDlg", "", -3),
            ("UserExitDlg", "", -2),
            ("ExitDlg", "", -1),
            ("FindRelatedProducts", "", 25),
            ("AppSearch", "", 50),
            ("LaunchConditions", "", 100),
            ("ValidateProductID", "", 700),
            ("CostInitialize", "", 800),
            ("FileCost", "", 900),
            ("CostFinalize", "", 1000),
            ("MigrateFeatureStates", "", 1200),
            ("WelcomeOffDlg", &off, 1230),
            ("WelcomeDlg", &on, 1231),
            ("ProgressDlg", "", 1280),
            ("ExecuteAction", "", 1300),
        ],
    )
}
