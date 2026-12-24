//! Tasks for making a release; never part of one.

mod licences;
mod pe;
mod release;
mod search;
mod setup;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo run -p xtask -- <command>
  licences          writes THIRD-PARTY-LICENCES.txt in the workspace's root
  release           writes that list, builds both programs, checks them and copies them to
                    out/release/<version>, with the version and the system in their names, with
                    the installer (a Windows Installer package)
  setup-test [version]
                    writes the installer of a test name, LumlithTest, from the program a
                    release has built, into target/dist
  setup-open        writes the installer that offers to open Lumlith at its end, from the same
                    program, to out/release/<version>-open
  search <file>...  looks for this computer's user folder in the files";

/// The system the programs are released for.
const TARGET: &str = "x86_64-pc-windows-msvc";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("licences") if args.len() == 1 => workspace().and_then(|w| licences::write(&w)),
        Some("release") if args.len() == 1 => workspace().and_then(|w| release::run(&w)),
        Some("setup-test") if args.len() <= 2 => {
            workspace().and_then(|w| release::test_setup(&w, args.get(1).map(String::as_str)))
        }
        Some("setup-open") if args.len() == 1 => workspace().and_then(|w| release::open_setup(&w)),
        Some("search") if args.len() > 1 => {
            release::search_files(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>())
        }
        _ => Err(USAGE.to_string()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What cargo says of the workspace and the crates it uses.
struct Workspace {
    root: PathBuf,
    metadata: serde_json::Value,
}

fn workspace() -> Result<Workspace, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let text = output(Command::new(cargo).args([
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        TARGET,
    ]))?;
    let metadata: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("cannot read cargo metadata: {e}"))?;
    let root = metadata["workspace_root"]
        .as_str()
        .ok_or("cargo metadata names no workspace")?;
    Ok(Workspace {
        root: Path::new(root).to_path_buf(),
        metadata,
    })
}

/// Runs a command and returns what it printed.
fn output(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{name} failed"));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{name} printed no text"))
}

/// The folder of the Rust toolchain in use.
fn sysroot() -> Result<PathBuf, String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let text = output(Command::new(rustc).args(["--print", "sysroot"]))?;
    Ok(PathBuf::from(text.trim()))
}
