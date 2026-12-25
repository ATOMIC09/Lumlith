//! The program's update of itself: the download of a signed installer, and the copy of the
//! program that has Windows install it. Nothing here draws.

#[cfg(windows)]
pub mod apply;
mod download;
mod installed;
mod speed;
mod store;
#[cfg(feature = "try-update")]
mod trial;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use eframe::egui;
use update::{Signed, Version};

use crate::{about, newer, options};

pub use store::clean;

/// The first argument of the copy that installs.
pub const APPLY: &str = "--apply-update";
/// How long a download may stand without a byte.
const STALL: Duration = Duration::from_secs(20);
/// The most bytes an installer may have.
const MOST_BYTES: u64 = 64 << 20;
/// Whether a script run counts as a person's: only in a build for trying.
pub const SCRIPTS_COUNT: bool = cfg!(feature = "try-update");
/// How long the window says how an update went.
const NOTICE: Duration = Duration::from_secs(8);

/// What the program was started with after an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// `--updated`: the installer did its work.
    Updated,
    /// `--update-failed`: it did not.
    Failed,
}

/// Why there is no update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The download did not finish.
    NotFinished,
    /// The drive named has not enough space.
    NoSpace(String),
    /// The installer is not the signed one.
    NotVerified,
    /// The installing could not be started.
    NotStarted,
}

/// How far an update is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The installer is on its way, or being checked and stored.
    Downloading {
        /// The bytes that have come.
        bytes: u64,
        /// All bytes, if the server said.
        total: Option<u64>,
        /// The mean of about the last 3 seconds.
        per_second: u64,
    },
    /// All is stored: the program can restart.
    Ready,
    /// Over, without an update.
    Failed(Failure),
}

/// The name in the registry, the mutex and the installer's file name.
pub fn name() -> String {
    #[cfg(feature = "try-update")]
    if let Some(name) = trial::name() {
        return name;
    }
    "Lumlith".to_string()
}

/// The mutex the copy that installs holds for as long as it runs.
#[cfg(windows)]
fn copy_mutex() -> String {
    format!("Local\\{}-update", name())
}

/// True while a copy is installing.
fn copy_at_work() -> bool {
    #[cfg(windows)]
    return crate::message::mutex_exists(&copy_mutex());
    #[cfg(not(windows))]
    false
}

/// Where the newest release is asked for, if the program knows its source.
pub fn latest_url() -> Option<String> {
    #[cfg(feature = "try-update")]
    if let Some(address) = trial::address() {
        return Some(format!("{address}/latest"));
    }
    newer::question(about::source()?)
}

/// Where the text of the release of `version` is asked for, of the source at `source`.
pub fn notes_url(source: &str, version: Version) -> Option<String> {
    #[cfg(feature = "try-update")]
    if let Some(address) = trial::address() {
        let [major, minor, patch] = version;
        return Some(format!("{address}/notes-v{major}.{minor}.{patch}"));
    }
    newer::release_question(source, version)
}

/// The installer of this version, and the one address that may be asked without https.
fn installer_url(version: Version) -> Option<(String, Option<String>)> {
    let [major, minor, patch] = version;
    let version = format!("{major}.{minor}.{patch}");
    let file = format!("{}-setup-{version}-windows-x64.msi", name().to_lowercase());
    #[cfg(feature = "try-update")]
    if let Some(address) = trial::address() {
        return Some((format!("{address}/{file}"), Some(address)));
    }
    let source = about::source()?;
    let url = format!("{source}/releases/download/v{version}/{file}");
    Some((url, None))
}

/// The signature the program takes from a release's text for this version.
pub fn offered(notes: &str, version: Version) -> Option<Signed> {
    #[cfg(feature = "try-update")]
    if let Some(keys) = trial::keys() {
        let [major, minor, patch] = version;
        return update::signed(notes, &format!("{major}.{minor}.{patch}"), &keys).ok();
    }
    update::offered(notes, version)
}

/// The folder the installer and the copy are stored in.
fn folder() -> Option<PathBuf> {
    #[cfg(feature = "try-update")]
    if let Some(data) = trial::data() {
        return Some(project::update_folder(&data));
    }
    project::own_data_folder().map(|own| project::update_folder(&own))
}

/// The copy's start: it gets the installer, the program to start again and what the program
/// was started with.
fn copy_command(folder: &Path, program: &Path, started_with: &[OsString]) -> Command {
    let mut command = Command::new(folder.join(project::UPDATE_PROGRAM));
    command
        .arg(APPLY)
        .arg(folder.join(project::UPDATE_INSTALLER))
        .arg(program)
        .args(options::passed_on(started_with));
    command
}

/// The update as the window sees it; it goes from one window to the next.
#[derive(Default)]
pub struct SelfUpdate {
    after: Option<After>,
    /// What is being said of `after`, and until when.
    said: Option<(After, Instant)>,
    download: Option<download::Download>,
    /// The version of the download or of the stage shown.
    version: Version,
    /// The version asked about while renders are not finished.
    asking: Option<Version>,
    /// The program is the installed one, as seen at its start.
    installed: bool,
    /// A script run of a normal build, which never starts a download.
    inert: bool,
    /// The copy that installs was started.
    restarting: bool,
    /// A stage that is only shown, of a script.
    shown: Option<Stage>,
    /// A script has the program count as installed and signed.
    pretends_installed: bool,
    /// A script has the window count renders as unfinished.
    pretends_unfinished: bool,
}

impl SelfUpdate {
    /// What a program started with `after` begins with; `scripted` when it runs a script.
    pub fn new(after: Option<After>, scripted: bool) -> SelfUpdate {
        SelfUpdate {
            after,
            installed: installed::installed(),
            inert: scripted && !SCRIPTS_COUNT,
            ..SelfUpdate::default()
        }
    }

    /// How the update went that started this program; said only once.
    fn take_after(&mut self) -> Option<After> {
        self.after.take()
    }

    /// What is to be said of the update that started this program, and for how much longer.
    pub fn notice(&mut self, now: Instant) -> Option<(After, Duration)> {
        if let Some(after) = self.take_after() {
            self.said = Some((after, now + NOTICE));
        }
        let (after, until) = self.said?;
        let left = until.saturating_duration_since(now);
        if left.is_zero() {
            self.said = None;
            return None;
        }
        Some((after, left))
    }

    /// Whether the program can install the newer release itself, and not only lead to it.
    pub fn can(&self, newer: &newer::Newer) -> bool {
        self.pretends_installed || (self.installed && newer.signed().is_some())
    }

    /// Asks about `version` before its download, or takes the question away.
    pub fn ask(&mut self, version: Option<Version>) {
        self.asking = version;
    }

    /// The version the window asks about.
    pub fn asking(&self) -> Option<Version> {
        self.asking
    }

    /// The version that is downloaded.
    pub fn version(&self) -> Version {
        self.version
    }

    /// Starts to download the installer of this version, in place of any download before. In a
    /// script run of a normal build, and without a signature, the download is only shown.
    pub fn download(&mut self, version: Version, signed: Option<Signed>, ctx: egui::Context) {
        // The one before is cancelled first.
        self.cancel();
        self.version = version;
        let Some(signed) = signed.filter(|_| !self.inert) else {
            self.shown = Some(Stage::Downloading {
                bytes: 0,
                total: None,
                per_second: 0,
            });
            return;
        };
        let job = installer_url(version).zip(std::env::current_exe().ok());
        self.download = Some(match job {
            Some(((url, plain), program)) => download::Download::start(
                download::Job {
                    url,
                    plain,
                    signed,
                    folder: folder(),
                    program,
                    limit: MOST_BYTES,
                },
                move || ctx.request_repaint(),
            ),
            None => download::Download::failed(Failure::NotFinished),
        });
    }

    /// How far the download is; `None` when there is none. A stall is only noticed here, so
    /// the window has to look again while it shows a download, also when nothing wakes it.
    pub fn stage(&self) -> Option<Stage> {
        let real = || Some(self.download.as_ref()?.stage(Instant::now(), STALL));
        self.shown.clone().or_else(real)
    }

    /// Drops the download; what still comes of it is thrown away.
    pub fn cancel(&mut self) {
        self.download = None;
        self.shown = None;
    }

    /// Shows a stage of `version` for a script; nothing is started.
    pub fn show(&mut self, version: Version, stage: Stage) {
        self.cancel();
        self.version = version;
        self.shown = Some(stage);
    }

    /// Says of a script that the program was started after an update.
    pub fn show_after(&mut self, after: After) {
        self.after = Some(after);
    }

    /// Has the program count as installed and signed, for a script.
    pub fn pretend_installed(&mut self) {
        self.pretends_installed = true;
    }

    /// Has the window count renders as unfinished, for a script.
    pub fn pretend_unfinished(&mut self) {
        self.pretends_unfinished = true;
    }

    /// Whether a script has asked for that.
    pub fn pretends_unfinished(&self) -> bool {
        self.pretends_unfinished
    }

    /// Whether the copy that installs was started and waits for the window to close.
    pub fn restarting(&self) -> bool {
        self.restarting
    }

    /// Starts the copy that installs, once the stage is `Ready`. When true, the window has to
    /// close; when false, the stage says why.
    pub fn restart(&mut self) -> bool {
        let Some(download) = &self.download else {
            return false;
        };
        if download.stage(Instant::now(), STALL) != Stage::Ready {
            return false;
        }
        let started = cfg!(windows)
            && folder()
                .zip(std::env::current_exe().ok())
                .is_some_and(|(folder, program)| {
                    let args: Vec<_> = std::env::args_os().skip(1).collect();
                    copy_command(&folder, &program, &args).spawn().is_ok()
                });
        if !started {
            download.fail(Failure::NotStarted);
        }
        self.restarting = started;
        started
    }
}
