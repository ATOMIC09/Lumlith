//! Where scene files are saved, and what files are called.

use std::path::{Path, PathBuf};

/// The most characters of a world's name kept in a file name.
const NAME_CHARS: usize = 80;

/// The folder scene files are saved in, `Lumlith` in the user's documents; it is not created.
pub fn scenes_dir() -> Option<PathBuf> {
    documents_dir().map(|dir| dir.join("Lumlith"))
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

/// `name` as the stem of a file name, valid on every system; [`numbered_name`] makes the name.
pub fn file_stem(name: &str) -> String {
    let edge = |c: char| c == ' ' || c == '.';
    let clean = allowed(name);
    let kept: String = clean.trim_matches(edge).chars().take(NAME_CHARS).collect();
    // The cut may have left a space or a dot at the end.
    let mut stem = kept.trim_end_matches(edge).to_string();
    if stem.is_empty() {
        stem = "world".to_string();
    }
    // Windows reserves these names with any extension too, so the `_` goes before the first dot.
    let first = stem.split('.').next().unwrap_or_default().trim_end();
    if is_reserved(first) {
        stem.insert(first.len(), '_');
    }
    stem
}

/// `<stem> <number>.<ext>`, with the number after the highest in use for this stem and ending
/// among the files of `dir` and the names in `taken`, whose files may not be there yet. A stem
/// that ends in a number of its own gets `<stem>-<number>.<ext>`.
pub fn numbered_name(dir: &Path, stem: &str, ext: &str, taken: &[String]) -> String {
    format!("{}.{ext}", numbered(dir, stem, &[ext], taken))
}

/// The stem of a new render's file in `dir`: like [`numbered_name`], numbered after the names of
/// both kinds of file a render writes, PNG and EXR.
pub fn render_stem(dir: &Path, stem: &str, taken: &[String]) -> String {
    numbered(dir, stem, &["png", "exr"], taken)
}

/// The stem with the number after the highest in use with any of the endings `exts`.
fn numbered(dir: &Path, stem: &str, exts: &[&str], taken: &[String]) -> String {
    let numbered = stem.rsplit_once(' ').is_some_and(|(_, last)| digits(last));
    let between = if numbered { '-' } else { ' ' };
    // Windows does not tell upper and lower case apart.
    let before = format!("{stem}{between}").to_lowercase();
    let number = |name: &str| {
        let name = name.to_lowercase();
        let (number, ext) = name.strip_prefix(&before)?.rsplit_once('.')?;
        exts.iter().find(|e| e.eq_ignore_ascii_case(ext))?;
        digits(number).then(|| number.parse::<u64>().ok())?
    };
    // A folder that cannot be read, or is not there yet, has no names in use.
    let there = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let there = there.filter_map(|entry| number(&entry.file_name().to_string_lossy()));
    let highest = there
        .chain(taken.iter().filter_map(|name| number(name)))
        .max();
    let next = highest.map_or(1, |n| n.saturating_add(1));
    format!("{stem}{between}{next}")
}

/// Whether `text` is a number written in digits alone.
fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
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
    fn stems() {
        for (name, stem) in [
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
            assert_eq!(file_stem(name), stem);
        }
    }

    #[test]
    fn a_long_name_is_cut_at_80_characters() {
        assert_eq!(file_stem(&"é".repeat(100)), "é".repeat(80));
        let name = format!("{} tail", "a".repeat(79));
        assert_eq!(file_stem(&name), "a".repeat(79));
    }

    /// A temporary folder with these empty files, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str, files: &[&str]) -> Temp {
            let name = format!("lumlith-names-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for file in files {
                std::fs::write(dir.join(file), "").unwrap();
            }
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_first_number_is_1_also_without_the_folder() {
        let temp = Temp::new("first", &[]);
        assert_eq!(numbered_name(&temp.0, "Town", "json", &[]), "Town 1.json");
        let gone = temp.0.join("gone");
        assert_eq!(numbered_name(&gone, "Town", "png", &[]), "Town 1.png");
        assert!(!gone.exists());
    }

    #[test]
    fn the_number_is_after_the_highest_of_this_stem_and_ending() {
        let temp = Temp::new(
            "highest",
            &[
                "TOWN 2.JSON",
                "town 7.json",
                "Town 9.png",
                "Town.json",
                "Town 30a.json",
                "Town +40.json",
                "Town 1-50.json",
                "Town  60.json",
                "Old Town 70.json",
                "Town 80.json.part",
            ],
        );
        assert_eq!(numbered_name(&temp.0, "Town", "json", &[]), "Town 8.json");
        assert_eq!(numbered_name(&temp.0, "Town", "png", &[]), "Town 10.png");
        assert_eq!(numbered_name(&temp.0, "town", "png", &[]), "town 10.png");
    }

    #[test]
    fn names_that_are_waiting_count_too() {
        let temp = Temp::new("waiting", &["Town 2.png"]);
        let taken = ["town 5.PNG".to_string(), "Other 9.png".to_string()];
        assert_eq!(numbered_name(&temp.0, "Town", "png", &taken), "Town 6.png");
        // One after the other, none of the files there yet.
        let mut taken = Vec::new();
        for want in ["New 1.png", "New 2.png", "New 3.png"] {
            let name = numbered_name(&temp.0, "New", "png", &taken);
            assert_eq!(name, want);
            taken.push(name);
        }
    }

    #[test]
    fn a_render_takes_no_name_of_either_kind() {
        let temp = Temp::new("render", &["Town 3.exr", "Town 2.png", "Town 9.json"]);
        assert_eq!(render_stem(&temp.0, "Town", &[]), "Town 4");
        let taken = ["Town 6.exr".to_string()];
        assert_eq!(render_stem(&temp.0, "Town", &taken), "Town 7");
    }

    #[test]
    fn a_stem_that_ends_in_a_number_gets_a_dash() {
        let temp = Temp::new("dash", &["Town 1.json", "Town 1 9.png"]);
        let name = |stem| numbered_name(&temp.0, stem, "png", &[]);
        assert_eq!(name("Town 1"), "Town 1-1.png");
        std::fs::write(temp.0.join("Town 1-1.png"), "").unwrap();
        assert_eq!(name("Town 1"), "Town 1-2.png");
        // The renders of "Town 1" are not those of "Town".
        assert_eq!(name("Town"), "Town 1.png");
        assert_eq!(name("2024"), "2024 1.png");
        assert_eq!(name("Town 3D"), "Town 3D 1.png");
    }

    #[test]
    fn scenes_are_saved_in_a_folder_of_their_own() {
        // No path is printed: it holds the user's name.
        let dir = scenes_dir();
        if cfg!(windows) {
            assert!(dir.is_some_and(|d| d.is_absolute() && d.ends_with("Lumlith")));
        } else {
            assert!(dir.is_none_or(|d| d.ends_with("Documents/Lumlith")));
        }
    }
}
