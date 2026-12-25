//! `--apply-update`, run by the copy of the program: waits until Lumlith is closed, has
//! Windows install the new version and starts the program again. No window of Lumlith's own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use super::After;
use crate::{message, uninstall};

/// How long the window that is closing gets before the user is asked to close Lumlith.
const QUIET: Duration = Duration::from_secs(15);
/// The wait between two looks.
const LOOK: Duration = Duration::from_millis(200);

/// Waits up to `quiet` for `open` to become false.
fn wait(quiet: Duration, look: Duration, open: impl Fn() -> bool) {
    let start = Instant::now();
    while open() && start.elapsed() < quiet {
        std::thread::sleep(look);
    }
}

/// Windows' installation of the package, with its small progress window, which cannot be
/// cancelled. `system` is the system folder.
fn installation(system: &Path, installer: &Path) -> Command {
    let mut command = Command::new(system.join("msiexec.exe"));
    command
        .arg("/i")
        .arg(installer)
        .arg("/qb-!")
        .current_dir(system);
    command
}

/// True for the exit codes of a done installation, also one that wants a restart of Windows.
fn worked(code: Option<i32>) -> bool {
    matches!(code, Some(0 | 1641 | 3010))
}

/// What the program is started again with.
fn again(after: After, passed: &[OsString]) -> Vec<OsString> {
    let said = match after {
        After::Updated => "--updated",
        After::Failed => "--update-failed",
    };
    let mut args = vec![OsString::from(said)];
    args.extend_from_slice(passed);
    #[cfg(feature = "try-update")]
    if let Some(script) = super::trial::script_after() {
        args.push("--script".into());
        args.push(script.into());
    }
    args
}

/// The working folder of the program's new start: the one the copy was started in, so that
/// relative paths among the arguments still fit, or the program's own if that one is gone.
fn start_folder(started_in: Option<PathBuf>, program: &Path) -> Option<PathBuf> {
    let started_in = started_in.filter(|folder| folder.is_dir());
    started_in.or_else(|| program.parent().map(Path::to_path_buf))
}

/// The program's new start.
fn restart(program: &Path, args: Vec<OsString>, started_in: Option<PathBuf>) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(folder) = start_folder(started_in, program) {
        command.current_dir(folder);
    }
    command
}

/// Installs `installer` and starts `program` again with `passed`. Changes nothing when the
/// user gives up waiting for Lumlith to close.
pub fn run(installer: &Path, program: &Path, passed: &[OsString]) -> ExitCode {
    // First of all: a start of Lumlith must not clean away what is being installed.
    message::hold_mutex(&super::copy_mutex());
    let system = message::system_folder();
    // Out of the folder the window worked in, which may be the one Windows is to replace.
    let started_in = std::env::current_dir().ok();
    if let Some(system) = &system {
        let _ = std::env::set_current_dir(system);
    }
    message::sharp_at_every_scale();
    wait(QUIET, LOOK, uninstall::is_open);
    if !uninstall::closed() {
        return ExitCode::SUCCESS;
    }
    let status = system.and_then(|system| installation(&system, installer).status().ok());
    let after = if worked(status.and_then(|s| s.code())) {
        After::Updated
    } else {
        After::Failed
    };
    // Also after a failure: the old version is still there.
    match restart(program, again(after, passed), started_in).spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_of_msiexec() {
        let system = Path::new(r"C:\Windows\System32");
        let installer = Path::new(r"C:\a folder\update\lumlith-setup.msi");
        let command = installation(system, installer);
        assert_eq!(command.get_program(), system.join("msiexec.exe"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            ["/i".as_ref(), installer.as_os_str(), "/qb-!".as_ref()]
        );
        assert_eq!(command.get_current_dir(), Some(system));
    }

    #[test]
    fn only_three_exit_codes_mean_it_worked() {
        for code in [0, 1641, 3010] {
            assert!(worked(Some(code)), "{code}");
        }
        for code in [Some(1), Some(1602), Some(1603), Some(1618), None] {
            assert!(!worked(code), "{code:?}");
        }
    }

    #[test]
    fn the_program_is_told_how_it_went() {
        let passed = [OsString::from("a world")];
        let args = again(After::Updated, &passed);
        assert_eq!(args[..2], ["--updated", "a world"]);
        assert_eq!(again(After::Failed, &[])[0], "--update-failed");
    }

    #[test]
    fn the_program_starts_in_the_folder_it_was_started_in() {
        let there = std::env::temp_dir();
        let program = Path::new(r"C:\a folder\lumlith-app.exe");
        let command = restart(program, vec!["a b".into()], Some(there.clone()));
        assert_eq!(command.get_current_dir(), Some(there.as_path()));
        assert_eq!(command.get_program(), program);
        assert!(command.get_args().eq(["a b"]));
        // Gone, or not known: the program's own folder.
        for started_in in [Some(there.join("lumlith-no-such-folder")), None] {
            let command = restart(program, Vec::new(), started_in);
            assert_eq!(command.get_current_dir(), program.parent());
        }
    }

    #[test]
    fn the_wait_ends_when_lumlith_is_closed_or_the_time_is_up() {
        let looks = std::cell::Cell::new(0);
        let open = || {
            looks.set(looks.get() + 1);
            looks.get() < 3
        };
        wait(Duration::from_secs(5), Duration::from_millis(1), open);
        assert_eq!(looks.get(), 3);
        wait(Duration::from_millis(5), Duration::from_millis(1), || true);
    }
}
