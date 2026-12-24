//! The two programs of a release and the setup, with no path of this computer in them.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{TARGET, Workspace, licences, pe, search, setup, sysroot};

/// The build folder of its own, under the workspace.
const TARGET_DIR: &str = "target/dist";
/// The programs as built, and the names they are released under.
const PROGRAMS: [(&str, &str); 2] = [
    ("lumlith-app.exe", "lumlith-app"),
    ("lumlith.exe", "lumlith-cli"),
];

/// The file name a program is released under, with the system of the target triple in it.
fn release_name(program: &str, version: &str, target: &str) -> Result<String, String> {
    let unknown = || format!("no name for the system of the target {target}");
    let mut parts = target.split('-');
    let arch = match parts.next() {
        Some("x86_64") => "x64",
        Some("aarch64") => "arm64",
        _ => return Err(unknown()),
    };
    // The vendor lies between the processor and the system.
    let (system, ending) = match parts.nth(1) {
        Some("windows") => ("windows", ".exe"),
        Some("linux") => ("linux", ""),
        Some("darwin") => ("macos", ""),
        _ => return Err(unknown()),
    };
    Ok(format!("{program}-{version}-{system}-{arch}{ending}"))
}

/// The version of the window, which is that of the release.
fn version(workspace: &Workspace) -> Result<&str, String> {
    workspace.metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == "gui")
        .and_then(|p| p["version"].as_str())
        .ok_or_else(|| "cargo metadata has no version".to_string())
}

/// Builds the setup that installs under `name`, and returns where it lies.
fn make_setup(
    iscc: &Path,
    workspace: &Workspace,
    name: &str,
    folder: &str,
) -> Result<PathBuf, String> {
    let version = version(workspace)?;
    let root = &workspace.root;
    let program = format!("{}-setup", name.to_lowercase());
    let file = release_name(&program, version, TARGET)?;
    let output = root.join(folder).join(&file);
    let app = root
        .join(TARGET_DIR)
        .join(TARGET)
        .join("release")
        .join(PROGRAMS[0].0);
    if !app.is_file() {
        return Err("there is no release program yet: run the release command first".to_string());
    }
    setup::build(
        iscc,
        &setup::Setup {
            name,
            version,
            root,
            app: &app,
            pictures: &root.join(TARGET_DIR).join("setup-pictures"),
            output: &output,
        },
    )?;
    let size = std::fs::metadata(&output)
        .map_err(|e| format!("cannot find {file}: {e}"))?
        .len();
    println!("{folder}/{file}: {size} bytes");
    Ok(output)
}

/// Builds a setup under the name `LumlithTest`, which touches nothing of an installed Lumlith.
pub fn test_setup(workspace: &Workspace) -> Result<(), String> {
    let iscc = setup::find()?;
    make_setup(&iscc, workspace, "LumlithTest", TARGET_DIR).map(drop)
}

/// Builds both programs, checks them and copies them to the release folder of their version,
/// with the setup.
pub fn run(workspace: &Workspace) -> Result<(), String> {
    // Looked for first: without it the release fails before the long build.
    let iscc = setup::find()?;
    licences::write(workspace)?;
    let version = version(workspace)?;
    let root = &workspace.root;
    build(root)?;
    let built = root.join(TARGET_DIR).join(TARGET).join("release");
    let programs = PROGRAMS.map(|(program, _)| built.join(program));
    search_files(&programs)?;
    check_imports(&programs)?;

    let folder = format!("out/release/{version}");
    std::fs::create_dir_all(root.join(&folder))
        .map_err(|e| format!("cannot make {folder}: {e}"))?;
    for (from, (_, program)) in programs.iter().zip(PROGRAMS) {
        let name = format!("{folder}/{}", release_name(program, version, TARGET)?);
        let size = std::fs::copy(from, root.join(&name))
            .map_err(|e| format!("cannot write {name}: {e}"))?;
        println!("{name}: {size} bytes");
    }
    let setup = make_setup(&iscc, workspace, "Lumlith", &folder)?;
    search_files(&[setup])
}

/// Builds the programs in release mode with the paths of this computer replaced.
fn build(root: &Path) -> Result<(), String> {
    let home = home()?;
    let cargo_home =
        std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from);
    // Of two prefixes that fit a path the later one wins, so the home folder comes first.
    let remaps = [
        (home, "home"),
        (cargo_home, "cargo"),
        (sysroot()?, "rust"),
        (root.to_path_buf(), "lumlith"),
    ];
    let mut flags: Vec<String> = remaps
        .iter()
        .map(|(from, to)| format!("--remap-path-prefix={}={to}", from.display()))
        .collect();
    // The C runtime goes into the programs: a clean Windows may not have its DLLs.
    flags.push("-Ctarget-feature=+crt-static".to_string());
    // The program names its debug file without the folder.
    flags.push("-Clink-arg=/PDBALTPATH:%_PDB%".to_string());

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--release", "-p", "gui", "-p", "cli"])
        .args(["--target", TARGET, "--target-dir", TARGET_DIR])
        // Flags with spaces in them stay whole this way.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("the release build failed".to_string());
    }
    Ok(())
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| "no home folder is set".to_string())
}

/// Fails if a program needs a DLL of the C runtime.
fn check_imports(programs: &[PathBuf]) -> Result<(), String> {
    let mut found = false;
    for program in programs {
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(program).map_err(|e| format!("cannot read {name}: {e}"))?;
        let dlls =
            pe::imports(&bytes).ok_or_else(|| format!("cannot read the imports of {name}"))?;
        println!("{name} imports: {}", dlls.join(", "));
        for dll in dlls.iter().filter(|d| pe::of_the_c_runtime(d)) {
            eprintln!("{name} still needs {dll}");
            found = true;
        }
    }
    if found {
        return Err("the programs need the C runtime's DLLs".to_string());
    }
    Ok(())
}

/// Fails if a file holds a path with the user's folder name in it, or the home path.
pub fn search_files(files: &[PathBuf]) -> Result<(), String> {
    let home = home()?;
    let user = home
        .file_name()
        .ok_or("the home folder has no name")?
        .to_string_lossy()
        .into_owned();
    let home = home.to_string_lossy().into_owned();
    // What is searched is not printed: the output may be passed on.
    let needles = [
        // The name alone may be a common word, so it counts only as a part of a path.
        ("the folder name between backslashes", format!("\\{user}\\")),
        ("the folder name between slashes", format!("/{user}/")),
        ("the home path", home.replace('/', "\\")),
        (
            "the home path with forward slashes",
            home.replace('\\', "/"),
        ),
    ];
    let mut all = 0;
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(file).map_err(|e| format!("cannot read {name}: {e}"))?;
        for (what, needle) in &needles {
            let found = search::count(&bytes, needle);
            println!("{name}: {what}: {found}");
            all += found;
        }
    }
    if all > 0 {
        return Err("the programs hold paths or names of this computer".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_the_system() {
        for (target, name) in [
            ("x86_64-pc-windows-msvc", "a-1.2.3-windows-x64.exe"),
            ("aarch64-pc-windows-msvc", "a-1.2.3-windows-arm64.exe"),
            ("x86_64-unknown-linux-gnu", "a-1.2.3-linux-x64"),
            ("aarch64-apple-darwin", "a-1.2.3-macos-arm64"),
        ] {
            assert_eq!(release_name("a", "1.2.3", target).unwrap(), name);
        }
        assert!(release_name("a", "1.2.3", "riscv64gc-unknown-none-elf").is_err());
    }
}
