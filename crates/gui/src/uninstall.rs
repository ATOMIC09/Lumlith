//! `--uninstall`: the question before Windows removes the program.
//!
//! Windows' settings start the installed program with it. All it shows are the system's own
//! message boxes: no egui and no graphics, so it works on a computer whose card cannot run the
//! window.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::about::size_text;
use crate::message::{self, Button, Message};
use crate::self_update;

const QUESTION: &str = "Remove Lumlith?";
const STAYS: &str = "Your pictures and scenes stay.";
const IS_OPEN: &str = "Lumlith is open. Close it, then try again.";
const BAD_CODE: &str = "The product code is not valid, so nothing was removed.";
const NOT_STARTED: &str =
    "Windows could not start its removal of Lumlith. Try again from Windows' settings.";

/// The text of the tick for data of this many bytes.
fn tick_text(bytes: u64) -> String {
    format!("Also delete saved maps and settings ({})", size_text(bytes))
}

/// True for a product code, `{8-4-4-4-12}` in hex. Nothing else may reach a command line.
fn is_product_code(code: &str) -> bool {
    let Some(inner) = code.strip_prefix('{').and_then(|c| c.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Windows' removal of the product, with its small progress window. `system` is the system folder.
/// `/qb-` asks nothing: this program may still be ending when Windows looks for open files, and
/// with `/qb` Windows would then ask for it to be closed.
fn removal(system: &Path, code: &str) -> Command {
    let mut command = Command::new(system.join("msiexec.exe"));
    // Not in the program's own folder, which is to be removed.
    command.args(["/x", code, "/qb-"]).current_dir(system);
    command
}

/// The mutex the window holds for as long as it runs.
fn open_name() -> String {
    format!("Local\\{}-app", self_update::name())
}

/// Marks the program as open until it ends: the handle is never closed.
pub fn mark_open() {
    message::hold_mutex(&open_name());
}

/// True while a window of Lumlith is open.
pub fn is_open() -> bool {
    message::mutex_exists(&open_name())
}

/// Waits until no window of Lumlith is open; false when the user gives up.
pub fn closed() -> bool {
    while is_open() {
        let asked = Message {
            content: IS_OPEN,
            buttons: &[Button::Retry, Button::Cancel],
            ..Message::default()
        };
        if message::show(&asked).button != Button::Retry {
            return false;
        }
    }
    true
}

/// Shows one sentence and returns the failing exit code.
fn refuse(text: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "error: {text}");
    message::show(&Message {
        content: text,
        buttons: &[Button::Close],
        ..Message::default()
    });
    ExitCode::FAILURE
}

/// Asks, deletes the program's data if wanted and starts Windows' removal of the product `code`.
/// `data` stands for the program's folder in the local app data.
pub fn run(code: &str, data: Option<PathBuf>) -> ExitCode {
    message::sharp_at_every_scale();
    if !is_product_code(code) {
        return refuse(BAD_CODE);
    }
    if !closed() {
        return ExitCode::SUCCESS;
    }
    let data = data.or_else(project::own_data_folder);
    let tick = data
        .as_deref()
        .and_then(project::own_data_size)
        .map(tick_text);
    let answer = message::show(&Message {
        heading: Some(QUESTION),
        content: STAYS,
        tick: tick.as_deref(),
        buttons: &[Button::Remove, Button::Cancel],
    });
    // Lumlith may have been opened while the question stood there.
    if answer.button != Button::Remove || !closed() {
        return ExitCode::SUCCESS;
    }
    if let Some(data) = data.filter(|_| answer.ticked) {
        project::delete_own_data(&data);
    }
    let Some(system) = message::system_folder() else {
        return refuse(NOT_STARTED);
    };
    // Not waited for: this program's own file is to be removed.
    match removal(&system, code).spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => refuse(NOT_STARTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_code_of_the_exact_form_is_taken() {
        assert!(is_product_code("{01234567-89ab-CDEF-0123-456789abcdef}"));
        for code in [
            "",
            "{}",
            "01234567-89ab-cdef-0123-456789abcdef",
            "{01234567-89ab-cdef-0123-456789abcdef",
            "{01234567-89ab-cdef-0123-456789abcde}",
            "{01234567-89ab-cdef-0123-456789abcdef0}",
            "{01234567-89ab-cdef-0123456789abcdef}",
            "{01234567-89ab-cdef-0123-456789abcdeg}",
            "{01234567-89ab-cdef-0123-456789abcdef} /quiet",
            " {01234567-89ab-cdef-0123-456789abcdef}",
            "{{01234567-89ab-cdef-0123-456789abcdef}}",
            "{01234567-89ab-cdef-0123-4567-9abcdef}",
        ] {
            assert!(!is_product_code(code), "{code}");
        }
    }

    #[test]
    fn windows_removal_is_started_from_the_system_folder() {
        let system = Path::new(r"C:\Windows\System32");
        let code = "{01234567-89ab-cdef-0123-456789abcdef}";
        let command = removal(system, code);
        assert_eq!(command.get_program(), system.join("msiexec.exe"));
        assert!(command.get_args().eq(["/x", code, "/qb-"]));
        assert_eq!(command.get_current_dir(), Some(system));
    }

    #[test]
    fn the_tick_says_the_size_as_free_up_does() {
        assert_eq!(
            tick_text(243 << 20),
            "Also delete saved maps and settings (243 MB)"
        );
        assert_eq!(tick_text(1), "Also delete saved maps and settings (1 MB)");
    }

    #[test]
    fn the_system_folder_is_the_systems_own() {
        let system = message::system_folder().expect("a system folder");
        assert!(system.is_absolute() && system.join("msiexec.exe").is_file());
    }
}
