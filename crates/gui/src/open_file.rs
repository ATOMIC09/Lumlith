//! Opening a file or a web address with the system's own program, and showing a file in its
//! folder.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Starts the program the system has for `file`, without waiting for it.
pub fn open_file(file: &Path) -> io::Result<()> {
    // Windows' own program takes only its own separators, which this gives.
    start(std::path::absolute(file)?.as_os_str())
}

/// Opens a web address in the system's browser.
pub fn open_address(address: &str) -> io::Result<()> {
    // File Explorer reads "=" and "," in a bare argument as its own; quotes keep a query whole.
    #[cfg(windows)]
    return run(explorer(&quoted("", address.as_ref())));
    #[cfg(not(windows))]
    start(address.as_ref())
}

/// What showing a file in its folder comes to.
pub enum Shown {
    /// The folder, with the file selected.
    Select(PathBuf),
    /// The folder alone: the file is gone.
    Folder(PathBuf),
    /// The folder is gone too.
    Gone(io::Error),
}

/// What there is to show of `file` now.
pub fn what_to_show(file: &Path) -> Shown {
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    if file.is_file() {
        return Shown::Select(file);
    }
    let folder = file.parent().unwrap_or(&file);
    match std::fs::metadata(folder) {
        Ok(_) => Shown::Folder(folder.to_path_buf()),
        Err(e) => Shown::Gone(e),
    }
}

/// Opens the system's file manager on what there is to show; only Windows and macOS can select
/// the file, elsewhere its folder is opened.
pub fn show(shown: &Shown) -> io::Result<()> {
    match shown {
        Shown::Select(file) => {
            #[cfg(windows)]
            return select(file.clone());
            #[cfg(target_os = "macos")]
            {
                let mut command = Command::new("open");
                command.arg("-R").arg(file);
                return run(command);
            }
            #[cfg(not(any(windows, target_os = "macos")))]
            return start(file.parent().unwrap_or(file).as_os_str());
        }
        Shown::Folder(folder) => {
            // File Explorer cuts a path at a comma unless it stands in quotes.
            #[cfg(windows)]
            return run(explorer(&quoted("", folder.as_os_str())));
            #[cfg(not(windows))]
            return start(folder.as_os_str());
        }
        Shown::Gone(e) => Err(io::Error::new(e.kind(), e.to_string())),
    }
}

/// Asks the shell for the folder of `file` with it selected, and File Explorer's command line
/// if the shell refuses. On a thread of its own: the shell may take a while, and no frame waits.
#[cfg(windows)]
fn select(file: PathBuf) -> io::Result<()> {
    let ask = move || {
        if !shell_selects(&file) {
            // Nobody waits for this thread; there is no other way left to try.
            let _ = run(explorer(&quoted("/select,", file.as_os_str())));
        }
    };
    std::thread::Builder::new().spawn(ask).map(drop)
}

/// The shell's own way to show `file`, an absolute path; true when it took it. Starts and ends
/// COM, so it is for a thread that does nothing else.
#[cfg(windows)]
fn shell_selects(file: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the reserved pointer is null, as it has to be; the call below ends what this
    // starts.
    if unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } < 0 {
        return false;
    }
    // SAFETY: the path ends in a nul and outlives the call.
    let item = unsafe { ILCreateFromPathW(path.as_ptr()) };
    let mut taken = false;
    if !item.is_null() {
        // SAFETY: the list is the one just made. With no items named beside it, it is itself
        // the item to select in its folder.
        taken = unsafe { SHOpenFolderAndSelectItems(item, 0, null(), 0) } >= 0;
        // SAFETY: from ILCreateFromPathW, freed once and not used again.
        unsafe { ILFree(item) };
    }
    // SAFETY: COM was started on this thread above.
    unsafe { CoUninitialize() };
    taken
}

/// `before"path"`, as File Explorer reads its command line. A path of Windows holds no quote.
#[cfg(windows)]
fn quoted(before: &str, path: &OsStr) -> std::ffi::OsString {
    let mut argument = std::ffi::OsString::from(before);
    argument.push("\"");
    argument.push(path);
    argument.push("\"");
    argument
}

/// File Explorer with `argument` as it is, without the quoting of the standard library.
#[cfg(windows)]
fn explorer(argument: &OsStr) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("explorer");
    command.raw_arg(argument);
    command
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
    command.arg(what);
    run(command)
}

/// Starts `command` without waiting for it.
fn run(mut command: Command) -> io::Result<()> {
    command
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_of_a_file_is_shown() {
        let name = format!("lumlith-gui-show {}, x", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a, b.png");
        std::fs::write(&file, "x").unwrap();
        assert!(matches!(what_to_show(&file), Shown::Select(f) if f == file));
        std::fs::remove_file(&file).unwrap();
        assert!(matches!(what_to_show(&file), Shown::Folder(f) if f == dir));
        std::fs::remove_dir(&dir).unwrap();
        assert!(matches!(what_to_show(&file), Shown::Gone(_)));
    }

    #[cfg(windows)]
    #[test]
    fn file_explorer_gets_the_path_in_quotes() {
        let argument = quoted("/select,", OsStr::new(r"C:\a b, c\d.png"));
        let command = explorer(&argument);
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments, [r#"/select,"C:\a b, c\d.png""#]);
    }
}
