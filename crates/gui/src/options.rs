//! The command line options of the window.

use std::ffi::OsString;
use std::path::PathBuf;

use project::Folders;

/// The text of `--help`.
pub const USAGE: &str = "\
usage: lumlith-app [<world>] [--worlds-dir <dir>] [--snapshot-dir <dir>] [--packs-dir <dir>] [--cache-dir <dir>] [--scenes-dir <dir>] [--settings <file>] [--adapter <text>] [--script <file>]

  <world>               a world to open at once: a world folder or its name
  --worlds-dir <dir>    the worlds folder (default: the game's own folders)
  --snapshot-dir <dir>  where snapshot copies are made (default: a cache folder)
  --packs-dir <dir>     the game's resource packs folder (default: the game's own folder)
  --cache-dir <dir>     where map caches are kept (default: a cache folder)
  --scenes-dir <dir>    where files are saved, for this run (default: the folder last chosen,
                        else Lumlith in the documents folder)
  --settings <file>     where the choices are remembered (default: a file in the app data
                        folder, which a script run neither reads nor writes)
  --adapter <text>      the GPU whose name contains the text (default: the best real GPU)
  --script <file>       drives the window, one step per line, and ends:
                        size <w> <h>, wait, move <x> <y>, click <x> <y>, scroll <points>,
                        drag <x0> <y0> <x1> <y1> <frames> [left|right|middle], notch <n>,
                        key <name>, type <text>, shot <file.png>, hover <path>, unhover,
                        drop <path>, focus, expect <text>, mark <label>, visible,
                        hold <key>|Shift <frames>, samples <n> (of the preview);
                        pick <path>|cancel|later (answers the next question for a folder or file, or
                        the one held by later);
                        newest <tag> (the newest release, which a script never asks for);
                        several paths are split by |; # starts a comment

Windows' settings start --uninstall {product code} [--uninstall-data <folder>] to remove Lumlith.";

/// What the command line asks for.
#[derive(Debug)]
pub enum Command {
    /// Print the usage text.
    Help,
    /// Open the window.
    Run(Box<Options>),
    /// Ask, then have Windows remove the program.
    #[cfg(windows)]
    Uninstall {
        /// The product code, not yet checked.
        code: String,
        /// Stands for the program's folder in the local app data.
        data: Option<PathBuf>,
    },
}

/// The settings of a run.
#[derive(Debug, Default)]
pub struct Options {
    /// Where to look for worlds and packs.
    pub folders: Folders,
    /// Where scenes are saved; `None` for the default folder.
    pub scenes_dir: Option<PathBuf>,
    /// The settings file to use instead of the user's own.
    pub settings: Option<PathBuf>,
    /// Part of the name of the GPU to use.
    pub adapter: Option<String>,
    /// The script to run.
    pub script: Option<PathBuf>,
    /// A world to open at once.
    pub world: Option<String>,
}

/// Reads the arguments after the program's name.
pub fn parse(args: &[OsString]) -> Result<Command, String> {
    // It stands first and takes nothing of the window's options.
    #[cfg(windows)]
    if args.first().is_some_and(|a| a == "--uninstall") {
        return uninstall(&args[1..]);
    }
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.to_string_lossy();
        if name == "--help" || name == "-h" {
            return Ok(Command::Help);
        }
        let mut value = || iter.next().ok_or_else(|| format!("{name} needs a value"));
        match name.as_ref() {
            "--worlds-dir" => options.folders.worlds_dir = Some(value()?.into()),
            "--snapshot-dir" => options.folders.snapshot_dir = Some(value()?.into()),
            "--packs-dir" => options.folders.packs_dir = Some(value()?.into()),
            "--cache-dir" => options.folders.cache_dir = Some(value()?.into()),
            "--scenes-dir" => options.scenes_dir = Some(value()?.into()),
            "--settings" => options.settings = Some(value()?.into()),
            "--adapter" => options.adapter = Some(value()?.to_string_lossy().into_owned()),
            "--script" => options.script = Some(value()?.into()),
            _ if name.starts_with('-') => return Err(format!("unknown option '{name}'")),
            _ if options.world.is_some() => return Err("only one world can be given".to_string()),
            _ => options.world = Some(name.into_owned()),
        }
    }
    Ok(Command::Run(Box::new(options)))
}

/// Reads what follows `--uninstall`.
#[cfg(windows)]
fn uninstall(args: &[OsString]) -> Result<Command, String> {
    let (code, data) = match args {
        [code] => (code, None),
        [code, name, folder] if name == "--uninstall-data" => (code, Some(folder.into())),
        _ => return Err("--uninstall takes a code and --uninstall-data <folder>".to_string()),
    };
    let code = code.to_string_lossy().into_owned();
    Ok(Command::Uninstall { code, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Command, String> {
        parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn all_options() {
        let Ok(Command::Run(o)) = read(&[
            "--worlds-dir",
            "w",
            "--snapshot-dir",
            "s",
            "--packs-dir",
            "p",
            "--cache-dir",
            "c",
            "--scenes-dir",
            "n",
            "--settings",
            "t",
            "--adapter",
            "intel",
            "--script",
            "f.txt",
        ]) else {
            panic!("not read");
        };
        assert_eq!(o.folders.worlds_dir, Some(PathBuf::from("w")));
        assert_eq!(o.folders.snapshot_dir, Some(PathBuf::from("s")));
        assert_eq!(o.folders.packs_dir, Some(PathBuf::from("p")));
        assert_eq!(o.folders.cache_dir, Some(PathBuf::from("c")));
        assert_eq!(o.scenes_dir, Some(PathBuf::from("n")));
        assert_eq!(o.settings, Some(PathBuf::from("t")));
        assert_eq!(o.adapter.as_deref(), Some("intel"));
        assert_eq!(o.script, Some(PathBuf::from("f.txt")));
    }

    #[test]
    fn help_and_mistakes() {
        assert!(matches!(read(&["--help"]), Ok(Command::Help)));
        assert!(matches!(read(&[]), Ok(Command::Run(_))));
        assert!(read(&["--worlds-dir"]).is_err());
        assert!(read(&["--nothing"]).is_err());
        assert!(matches!(read(&["w"]), Ok(Command::Run(o)) if o.world.as_deref() == Some("w")));
        assert!(read(&["a", "b"]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn uninstall_stands_alone() {
        assert!(matches!(
            read(&["--uninstall", "c"]),
            Ok(Command::Uninstall { code, data: None }) if code == "c"
        ));
        assert!(matches!(
            read(&["--uninstall", "c", "--uninstall-data", "d"]),
            Ok(Command::Uninstall { data: Some(d), .. }) if d.as_os_str() == "d"
        ));
        for args in [
            &["--uninstall"][..],
            &["--uninstall", "c", "w"],
            &["--uninstall", "c", "--uninstall-data"],
            &["w", "--uninstall", "c"],
            &["--uninstall-data", "d"],
        ] {
            assert!(read(args).is_err(), "{args:?}");
        }
        assert!(USAGE.contains("--uninstall {product code}"));
    }
}
