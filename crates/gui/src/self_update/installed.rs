//! Whether this program is the installed one or a portable one.

use std::path::{Path, PathBuf};

/// True only when the running program lies in the folder the installer has noted. In doubt,
/// and on other systems, false.
#[expect(dead_code, reason = "the button of U4b")]
pub fn installed() -> bool {
    let program = std::env::current_exe().ok();
    let folder = program.as_deref().and_then(Path::parent);
    folder
        .zip(install_dir(&super::name()))
        .is_some_and(|(folder, noted)| same_folder(folder, &noted))
}

/// True when both name one folder, however they are written.
fn same_folder(one: &Path, other: &Path) -> bool {
    if !one.is_absolute() || !other.is_absolute() {
        return false;
    }
    // The system's own form: its letter case, long names and no links.
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

/// `InstallDir` under `HKCU\Software\<name>`.
#[cfg(windows)]
fn install_dir(name: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt as _;
    use std::ptr::null_mut;

    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(&format!("Software\\{name}"));
    let value = wide("InstallDir");
    let mut buffer = vec![0u16; 4096];
    let mut bytes = size_of_val(buffer.as_slice()) as u32;
    // SAFETY: the texts end in zero, and the buffer is writable with its size in bytes given.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let text = &buffer[..bytes as usize / 2];
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    Some(PathBuf::from(OsString::from_wide(&text[..end])))
}

#[cfg(not(windows))]
fn install_dir(_name: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn one_folder_however_it_is_written() {
        let name = format!("lumlith-installed-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("A folder with a long name");
        let other = root.join("other");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&other).unwrap();
        assert!(same_folder(&folder, &folder));
        assert!(!same_folder(&folder, &other));
        assert!(!same_folder(&folder, &root));
        assert!(!same_folder(&folder, &root.join("missing")));
        assert!(!same_folder(&folder, Path::new("")));
        assert!(!same_folder(Path::new("."), Path::new(".")));
        let with_slash =
            PathBuf::from(format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR));
        assert!(same_folder(&folder, &with_slash));
        #[cfg(windows)]
        {
            let upper = PathBuf::from(folder.to_string_lossy().to_uppercase());
            assert!(same_folder(&folder, &upper));
            let link = root.join("link");
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, &folder])
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(made.success() && same_folder(&folder, &link));
            // Short names may be off on a drive; the system's own folder has one where not.
            let long = Path::new(r"C:\Program Files");
            let short = Path::new(r"C:\PROGRA~1");
            if short.is_dir() {
                assert!(same_folder(long, short));
            }
            fs::remove_dir(&link).unwrap();
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_name_without_a_key_has_no_folder() {
        assert_eq!(install_dir("LumlithNoSuchKey"), None);
    }
}
