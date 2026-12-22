//! Where scene files are saved, and what they are called.

use std::path::PathBuf;

/// The most characters of a world's name kept in a file name.
const NAME_CHARS: usize = 80;

/// The folder scene files are saved in, `ChunkRay` in the user's documents; it is not created.
pub fn scenes_dir() -> Option<PathBuf> {
    documents_dir().map(|dir| dir.join("ChunkRay"))
}

/// The documents folder as Windows knows it: the user may have moved it.
#[cfg(windows)]
fn documents_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;

    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };

    let mut text: *mut u16 = null_mut();
    // SAFETY: the folder id and `text` are valid for the call, and a null token means the current
    // user. On success `text` is a UTF-16 text ending in 0, read only up to that 0 and copied
    // before it is freed. It is freed once, also after a failure, as the call asks for; freeing
    // a null pointer does nothing.
    unsafe {
        let result = SHGetKnownFolderPath(
            &FOLDERID_Documents,
            KF_FLAG_DEFAULT as u32,
            null_mut(),
            &mut text,
        );
        let path = (result >= 0 && !text.is_null()).then(|| {
            let length = (0..).take_while(|&i| *text.add(i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
                text, length,
            )))
        });
        CoTaskMemFree(text.cast());
        path
    }
}

/// The documents folder in the home folder.
#[cfg(not(windows))]
fn documents_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join("Documents"))
}

/// The file name of a scene of the world `world_name` saved at `time`, valid on every system.
pub fn scene_file_name(world_name: &str, time: &str) -> String {
    let edge = |c: char| c == ' ' || c == '.';
    let clean = allowed(world_name);
    let kept: String = clean.trim_matches(edge).chars().take(NAME_CHARS).collect();
    // The cut may have left a space or a dot at the end.
    let mut name = kept.trim_end_matches(edge).to_string();
    if name.is_empty() {
        name = "world".to_string();
    }
    // Windows reserves these names with any extension too, so the `_` goes before the first dot.
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    if is_reserved(stem) {
        name.insert(stem.len(), '_');
    }
    format!("{name} {}.json", allowed(time))
}

/// `text` with the characters no Windows file name may have replaced by `_`.
fn allowed(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// True for the names of devices: CON, PRN, AUX, NUL, COM1 to COM9 and LPT1 to LPT9.
fn is_reserved(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL"].contains(&name.as_str()) {
        return true;
    }
    name.strip_prefix("COM")
        .or_else(|| name.strip_prefix("LPT"))
        // The superscript digits count as digits here.
        .is_some_and(|n| {
            let mut chars = n.chars();
            matches!(chars.next(), Some('1'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        for (world, name) in [
            ("My World", "My World"),
            ("a<b>c:d\"e/f\\g|h?i*j", "a_b_c_d_e_f_g_h_i_j"),
            ("tab\there\u{7f}", "tab_here_"),
            (" ..My World. . ", "My World"),
            ("", "world"),
            (" . . ", "world"),
            ("CON", "CON_"),
            ("nul", "nul_"),
            ("Com1", "Com1_"),
            ("LPT9", "LPT9_"),
            ("aux.old", "aux_.old"),
            ("COM10", "COM10"),
            ("Console", "Console"),
        ] {
            assert_eq!(scene_file_name(world, "t"), format!("{name} t.json"));
        }
        assert_eq!(
            scene_file_name("w", "2026-01-02 03:04"),
            "w 2026-01-02 03_04.json"
        );
    }

    #[test]
    fn a_long_name_is_cut_at_80_characters() {
        let name = scene_file_name(&"é".repeat(100), "t");
        assert_eq!(name, format!("{} t.json", "é".repeat(80)));
        let name = scene_file_name(&format!("{} tail", "a".repeat(79)), "t");
        assert_eq!(name, format!("{} t.json", "a".repeat(79)));
    }

    #[test]
    fn scenes_are_saved_in_a_folder_of_their_own() {
        // No path is printed: it holds the user's name.
        let dir = scenes_dir();
        if cfg!(windows) {
            assert!(dir.is_some_and(|d| d.is_absolute() && d.ends_with("ChunkRay")));
        } else {
            assert!(dir.is_none_or(|d| d.ends_with("Documents/ChunkRay")));
        }
    }
}
