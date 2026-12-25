//! `--apply-update`, run by the copy of the program: waits until Lumlith is closed, has
//! Windows install the new version and starts the program again. No window of Lumlith's own.

use std::ffi::OsString;
use std::path::Path;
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

/// Installs `installer` and starts `program` again with `passed`. Changes nothing when the
/// user gives up waiting for Lumlith to close.
pub fn run(installer: &Path, program: &Path, passed: &[OsString]) -> ExitCode {
    message::sharp_at_every_scale();
    wait(QUIET, LOOK, uninstall::is_open);
    if !uninstall::closed() {
        return ExitCode::SUCCESS;
    }
    let status =
        message::system_folder().and_then(|system| installation(&system, installer).status().ok());
    let after = if worked(status.and_then(|s| s.code())) {
        After::Updated
    } else {
        After::Failed
    };
    // Also after a failure: the old version is still there.
    match Command::new(program).args(again(after, passed)).spawn() {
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
