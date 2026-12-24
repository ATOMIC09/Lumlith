//! The setup program for Windows, made with Inno Setup from `setup.iss`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

// The window's icon, drawn by the same code, and its bitmaps.
#[path = "../../gui/src/icon.rs"]
mod icon;
#[allow(dead_code)] // Only the bitmaps are used here, not the `.res` file.
#[path = "../../gui/src/res.rs"]
mod res;

/// The environment variable that names the folder of Inno Setup.
const INNO_VARIABLE: &str = "LUMLITH_INNO";
/// Inno Setup's compiler; it is a Windows program.
const ISCC: &str = "ISCC.exe";
/// The sizes of the icon, those of the window's program.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
/// The sides of the picture in the wizard's corner, one for each display scale.
const SMALL: [u32; 7] = [58, 77, 97, 116, 124, 143, 159];
/// The sizes of the picture beside the last page, one for each display scale.
const LARGE: [(u32, u32); 7] = [
    (202, 386),
    (269, 515),
    (336, 643),
    (403, 772),
    (430, 824),
    (498, 953),
    (534, 1022),
];

/// What one setup is made of.
pub struct Setup<'a> {
    /// The program's name: of the folders, the shortcuts and the entry in Windows' settings.
    pub name: &'a str,
    /// The version as text.
    pub version: &'a str,
    /// The workspace, with the script and the licence files in it.
    pub root: &'a Path,
    /// The window's program.
    pub app: &'a Path,
    /// The folder the icon and the wizard's pictures are made in.
    pub pictures: &'a Path,
    /// The setup to write.
    pub output: &'a Path,
}

/// Finds Inno Setup's compiler as the environment says.
pub fn find() -> Result<PathBuf, String> {
    find_in(
        std::env::var_os(INNO_VARIABLE).as_deref(),
        std::env::var_os("PATH").as_deref(),
    )
}

/// The compiler in the folder given, or without one in the folders of the search path.
fn find_in(folder: Option<&OsStr>, path: Option<&OsStr>) -> Result<PathBuf, String> {
    let advice =
        format!("install Inno Setup 7, then set {INNO_VARIABLE} to the folder with {ISCC}");
    if let Some(folder) = folder.filter(|f| !f.is_empty()) {
        let program = Path::new(folder).join(ISCC);
        return if program.is_file() {
            Ok(program)
        } else {
            Err(format!(
                "there is no {ISCC} in the folder that {INNO_VARIABLE} names: {advice}"
            ))
        };
    }
    path.into_iter()
        .flat_map(std::env::split_paths)
        .map(|folder| folder.join(ISCC))
        .find(|program| program.is_file())
        .ok_or_else(|| format!("the setup needs {ISCC}, which was not found: {advice}"))
}

/// An `.ico` file: a header, a list of the images and the images, all as 32-bit bitmaps.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&size| (size, res::bitmap(size, &icon::rgba(size))))
        .collect();
    let mut out = Vec::new();
    // Reserved, the kind (icon) and the number of images.
    for v in [0, 1, images.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut at = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        // 256 is written as 0.
        let side = *size as u8;
        out.extend([side, side, 0, 0]);
        // Planes and bits per pixel.
        for v in [1u16, 32] {
            out.extend(v.to_le_bytes());
        }
        for v in [data.len() as u32, at] {
            out.extend(v.to_le_bytes());
        }
        at += data.len() as u32;
    }
    for (_, data) in images {
        out.extend(data);
    }
    out
}

/// A 32-bit `.bmp` file with the icon in the middle of a clear picture.
fn picture(width: u32, height: u32, icon_side: u32) -> Vec<u8> {
    let icon = icon::rgba(icon_side);
    let (left, top) = ((width - icon_side) / 2, (height - icon_side) / 2);
    let pixels = width * height * 4;
    let mut out = b"BM".to_vec();
    // The file's header (size, nothing, start of the pixels) and the bitmap's.
    for v in [54 + pixels, 0, 54, 40, width, height] {
        out.extend(v.to_le_bytes());
    }
    for v in [1u16, 32] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0u8; 24]);
    // Rows from the bottom, as blue, green, red, alpha.
    for y in (0..height).rev() {
        for x in 0..width {
            let (ix, iy) = (x.wrapping_sub(left), y.wrapping_sub(top));
            if ix < icon_side && iy < icon_side {
                let at = ((iy * icon_side + ix) * 4) as usize;
                out.extend([icon[at + 2], icon[at + 1], icon[at], icon[at + 3]]);
            } else {
                out.extend([0u8; 4]);
            }
        }
    }
    out
}

/// Makes the icon file and the wizard's pictures in an empty folder.
fn draw(folder: &Path) -> std::io::Result<()> {
    if folder.exists() {
        std::fs::remove_dir_all(folder)?;
    }
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join("setup.ico"), ico(&SIZES))?;
    for side in SMALL {
        let name = format!("small-{side:03}.bmp");
        std::fs::write(folder.join(name), picture(side, side, side * 4 / 5))?;
    }
    for (width, height) in LARGE {
        let name = format!("large-{width:03}.bmp");
        let side = width * 3 / 5;
        std::fs::write(folder.join(name), picture(width, height, side))?;
    }
    Ok(())
}

/// The four numbers Windows wants of a version, from its text.
fn file_version(version: &str) -> Result<String, String> {
    // What follows a `-` or `+` is no number.
    let numbers: Vec<&str> = version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .collect();
    if numbers.len() != 3 || numbers.iter().any(|n| n.parse::<u16>().is_err()) {
        return Err(format!("the version {version} is not three numbers"));
    }
    Ok(format!("{}.0", numbers.join(".")))
}

/// The defines `setup.iss` asks for, as arguments of the compiler.
fn defines(setup: &Setup) -> Result<Vec<OsString>, String> {
    let file_version = file_version(setup.version)?;
    let no_name = || "the setup has no file name".to_string();
    let folder = setup.output.parent().ok_or_else(no_name)?;
    // The compiler adds `.exe` itself.
    let name = setup.output.file_stem().ok_or_else(no_name)?;
    let all: [(&str, &OsStr); 8] = [
        ("NAME", setup.name.as_ref()),
        ("VERSION", setup.version.as_ref()),
        ("VERSION_NUMBERS", file_version.as_ref()),
        ("ROOT", setup.root.as_ref()),
        ("APP", setup.app.as_ref()),
        ("PICTURES", setup.pictures.as_ref()),
        ("OUTPUT_DIR", folder.as_ref()),
        ("OUTPUT_NAME", name),
    ];
    Ok(all
        .iter()
        .map(|(key, value)| {
            let mut argument = OsString::from(format!("/D{key}="));
            argument.push(value);
            argument
        })
        .collect())
}

/// True if the compiler warned: it has no option that makes this an error.
fn warned(printed: &str) -> bool {
    printed
        .lines()
        .any(|l| l.trim_start().starts_with("Warning:"))
}

/// Draws the pictures and builds the setup.
pub fn build(iscc: &Path, setup: &Setup) -> Result<(), String> {
    draw(setup.pictures).map_err(|e| format!("cannot write the setup's pictures: {e}"))?;
    let done = Command::new(iscc)
        // Errors and warnings only; no signing tools set up in the editor.
        .args(["--quiet", "--no-ide-signtools"])
        .args(defines(setup)?)
        .arg(setup.root.join("crates/xtask/setup.iss"))
        .output()
        .map_err(|e| format!("cannot run {ISCC}: {e}"))?;
    let mut printed = String::from_utf8_lossy(&done.stdout).into_owned();
    printed.push_str(&String::from_utf8_lossy(&done.stderr));
    eprint!("{printed}");
    if !done.status.success() || warned(&printed) {
        return Err("the setup could not be built without errors and warnings".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes")) as usize
    }

    #[test]
    fn icon_file_structure() {
        let sizes = [16, 256];
        let file = ico(&sizes);
        assert_eq!(file[..6], [0, 0, 1, 0, 2, 0]);
        let mut at = 6 + 16 * sizes.len();
        for (i, size) in sizes.into_iter().enumerate() {
            let entry = &file[6 + 16 * i..][..16];
            assert_eq!(entry[..2], [size as u8; 2]);
            assert_eq!(entry[4..8], [1, 0, 32, 0]);
            assert_eq!(number(entry, 12), at);
            // Header, pixels and mask.
            let pixels = (size * size * 4) as usize;
            let length = 40 + pixels + (size.div_ceil(32) * 4 * size) as usize;
            assert_eq!(number(entry, 8), length);
            assert_eq!(number(&file, at), 40);
            at += length;
        }
        assert_eq!(file.len(), at);
    }

    #[test]
    fn compiler_is_found_in_the_folder_first() {
        let temp = std::env::temp_dir().join(format!("xtask-inno-{}", std::process::id()));
        let (named, on_path) = (temp.join("named"), temp.join("path"));
        for folder in [&named, &on_path] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let path = std::env::join_paths([&temp, &on_path]).unwrap();
        let without = find_in(None, Some(&path));
        std::fs::write(on_path.join(ISCC), "").unwrap();
        let from_path = find_in(None, Some(&path));
        let empty_folder = find_in(Some(named.as_os_str()), Some(&path));
        std::fs::write(named.join(ISCC), "").unwrap();
        let from_folder = find_in(Some(named.as_os_str()), Some(&path));
        std::fs::remove_dir_all(&temp).unwrap();

        assert!(without.unwrap_err().contains(INNO_VARIABLE));
        assert_eq!(from_path.unwrap(), on_path.join(ISCC));
        assert!(empty_folder.unwrap_err().contains(INNO_VARIABLE));
        assert_eq!(from_folder.unwrap(), named.join(ISCC));
    }

    #[test]
    fn picture_structure() {
        let file = picture(7, 9, 5);
        assert_eq!(&file[..2], b"BM");
        assert_eq!(number(&file, 2), file.len());
        assert_eq!(number(&file, 10), 54);
        assert_eq!((number(&file, 18), number(&file, 22)), (7, 9));
        assert_eq!(file.len(), 54 + 7 * 9 * 4);
        // The corner is clear, the middle is not.
        assert_eq!(file[54..58], [0; 4]);
        assert_ne!(file[54 + (4 * 7 + 3) * 4 + 3], 0);
    }

    #[test]
    fn warnings_are_seen() {
        assert!(warned("Compiling\nWarning: Line 3: old\n"));
        assert!(!warned("Compiling [Files]\n"));
    }

    #[test]
    fn all_defines() {
        let output = Path::new("o").join("s-1.exe");
        let setup = Setup {
            name: "A Name",
            version: "1.2.3-rc.1",
            root: Path::new("r"),
            app: Path::new("a.exe"),
            pictures: Path::new("p"),
            output: &output,
        };
        let found = defines(&setup).unwrap();
        assert_eq!(found[0], "/DNAME=A Name");
        assert_eq!(found[2], "/DVERSION_NUMBERS=1.2.3.0");
        assert_eq!(found[6], "/DOUTPUT_DIR=o");
        assert_eq!(found[7], "/DOUTPUT_NAME=s-1");
        // Every define the script names is given.
        let script = include_str!("../setup.iss");
        let named = script
            .lines()
            .find_map(|l| l.strip_prefix("; Defines from xtask: "))
            .unwrap();
        for key in named.trim_end_matches('.').split(", ") {
            let start = format!("/D{key}=");
            assert!(
                found
                    .iter()
                    .any(|a| a.to_string_lossy().starts_with(&start))
            );
        }
        assert!(file_version("1.2").is_err());
    }
}
