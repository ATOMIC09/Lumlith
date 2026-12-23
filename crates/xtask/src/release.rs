//! The zip of a release, with no path of this computer in the programs.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{TARGET, Workspace, licences, pe, search, sysroot, zip};

/// The build folder of its own, under the workspace.
const TARGET_DIR: &str = "target/dist";
const PROGRAMS: [&str; 2] = ["chunkray-app.exe", "chunkray.exe"];
/// Where the source is published; set once the project has a public page.
const SOURCE_ADDRESS: &str = "<source address>";

const README: &str = "\
ChunkRay renders Minecraft worlds.

chunkray-app.exe  the window: open it with a double click.
chunkray.exe      the command line: run it in a terminal; `chunkray --help` lists what it does.

The game's files (textures and models) are read from an installed Minecraft for Windows. They are
not part of ChunkRay. Another packs folder can be given with --packs-dir.

Worlds are found in the game's own folders:
  %APPDATA%\\Minecraft Bedrock\\Users\\<user>\\games\\com.mojang\\minecraftWorlds
  %LOCALAPPDATA%\\Packages\\Microsoft.MinecraftUWP_8wekyb3d8bbwe\\LocalState\\games\\com.mojang\\minecraftWorlds
Another folder can be given with --worlds-dir. Worlds are only read.

Licence: GNU Affero General Public License, version 3 (LICENSE.txt). The licences of the libraries
inside the programs are in THIRD-PARTY-LICENCES.txt. The source is on the project's page:
";

/// Builds both programs, checks them and writes the zip.
pub fn run(workspace: &Workspace) -> Result<(), String> {
    licences::write(workspace)?;
    let root = &workspace.root;
    build(root)?;
    let built = root.join(TARGET_DIR).join(TARGET).join("release");
    let programs = PROGRAMS.map(|p| built.join(p));
    search_files(&programs)?;
    check_imports(&programs)?;

    let version = workspace.metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == "gui")
        .and_then(|p| p["version"].as_str())
        .ok_or("cargo metadata has no version")?;
    let read = |path: PathBuf| {
        std::fs::read(&path).map_err(|e| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("cannot read {name}: {e}")
        })
    };
    let mut files = Vec::new();
    for program in PROGRAMS {
        files.push((program.to_string(), read(built.join(program))?));
    }
    files.push(("LICENSE.txt".to_string(), read(root.join("LICENSE"))?));
    files.push((
        "THIRD-PARTY-LICENCES.txt".to_string(),
        read(root.join(licences::FILE))?,
    ));
    let readme = format!("{README}{SOURCE_ADDRESS}\n").replace('\n', "\r\n");
    files.push(("README.txt".to_string(), readme.into_bytes()));
    for (name, _) in &mut files {
        *name = format!("ChunkRay/{name}");
    }

    let name = format!("out/release/ChunkRay-{version}-windows-x64.zip");
    let bytes = zip::write(&files, std::time::SystemTime::now())
        .map_err(|e| format!("cannot pack the files: {e}"))?;
    std::fs::write(root.join(&name), &bytes).map_err(|e| format!("cannot write {name}: {e}"))?;
    println!("{name}: {} bytes", bytes.len());
    for (file, data) in &files {
        println!("  {file}: {} bytes", data.len());
    }
    Ok(())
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
        (root.to_path_buf(), "chunkray"),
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
