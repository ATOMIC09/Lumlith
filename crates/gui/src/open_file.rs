//! Opening a file or a web address with the system's own program.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

/// Starts the program the system has for `file`, without waiting for it.
pub fn open_file(file: &Path) -> io::Result<()> {
    // Windows' own program takes only its own separators, which this gives.
    start(std::path::absolute(file)?.as_os_str())
}

/// Opens a web address in the system's browser.
pub fn open_address(address: &str) -> io::Result<()> {
    start(address.as_ref())
}

/// Hands `what` to the system's program for opening things.
fn start(what: &OsStr) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(program);
    command
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// No console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    // Takes the ended program's exit code, so that nothing of it stays behind.
    std::thread::spawn(move || child.wait());
    Ok(())
}
