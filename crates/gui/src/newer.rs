//! Whether there is a newer release. The window asks once at each start, on a thread of its
//! own, and nothing waits for the answer. Whatever goes wrong is as if nothing had been asked.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui;
use update::Signed;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::self_update;

pub use update::Version;

/// This program's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// How long the question may take, all of it.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// The most bytes of an answer that are read.
const MOST_BYTES: u64 = 1 << 20;
/// The most redirects followed: GitHub sends one for a renamed or moved repository.
pub const MOST_REDIRECTS: u32 = 3;

/// What is known of the newest release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not asked, not answered yet, or no usable answer.
    Unknown,
    /// There is none newer than this program.
    UpToDate,
    /// This newer one is there.
    Newer(Version),
}

/// What is taken of an answer.
struct Release {
    version: Version,
    /// The signature of its installer, kept only of a newer one.
    signed: Option<Signed>,
}

/// The newest release, as far as it is known.
#[derive(Default)]
pub struct Newer {
    reply: Option<Receiver<Option<Release>>>,
    latest: Option<Release>,
}

/// Whether to ask: only at the program's start, not for a window that follows a lost one,
/// never in a script run, and not when the user has turned it off.
pub fn asks(first_window: bool, scripted: bool, on: bool) -> bool {
    first_window && !scripted && on
}

/// Where the newest release of the source at `address` is asked for.
pub fn question(address: &str) -> Option<String> {
    let repository = address.strip_prefix("https://github.com/")?;
    Some(format!(
        "https://api.github.com/repos/{repository}/releases/latest"
    ))
}

/// Where the release of `version` of the source at `address` is asked for.
pub fn release_question(address: &str, [major, minor, patch]: Version) -> Option<String> {
    let repository = address.strip_prefix("https://github.com/")?;
    Some(format!(
        "https://api.github.com/repos/{repository}/releases/tags/v{major}.{minor}.{patch}"
    ))
}

/// `major.minor.patch`, in digits only.
pub fn number(text: &str) -> Option<Version> {
    let mut parts = text.split('.').map(|part| {
        let digits = part.bytes().all(|b| b.is_ascii_digit());
        part.parse().ok().filter(|_| digits)
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// The number of a release's tag, `v<major>.<minor>.<patch>`.
fn tagged(tag: &str) -> Option<Version> {
    number(tag.strip_prefix('v')?)
}

/// True for a number above this program's.
fn is_newer(version: Version) -> bool {
    Some(version) > number(CURRENT)
}

/// The number in the answer's `tag_name`, and of a newer one the signature in its `body`.
fn answered(answer: &[u8]) -> Option<Release> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let version = tagged(answer.get("tag_name")?.as_str()?)?;
    let body = answer.get("body").and_then(|b| b.as_str());
    let signed = body
        .filter(|_| is_newer(version))
        .and_then(|body| self_update::offered(body, version));
    Some(Release { version, signed })
}

/// Asks `url` once, following a few redirects, all within `limit`, and returns the body of a
/// good answer. Sends nothing of the user or the computer.
fn get(url: &str, limit: Duration) -> Option<Vec<u8>> {
    // The system's own TLS and certificates.
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(limit))
        .max_redirects(MOST_REDIRECTS)
        .user_agent(format!("Lumlith/{CURRENT}"))
        .build()
        .into();
    let mut answer = agent.get(url).call().ok()?;
    if answer.status().as_u16() != 200 {
        return None;
    }
    let body = answer.body_mut().with_config().limit(MOST_BYTES);
    body.read_to_vec().ok()
}

/// Of the answer only a number and a signature are taken; nothing in it is opened.
fn ask(url: &str, limit: Duration) -> Option<Release> {
    answered(&get(url, limit)?)
}

/// The text of the release at `url`; empty for a release without one.
pub fn release_text(url: &str) -> Option<String> {
    let answer: serde_json::Value = serde_json::from_slice(&get(url, TIME_LIMIT)?).ok()?;
    match answer.get("body")? {
        serde_json::Value::Null => Some(String::new()),
        body => body.as_str().map(str::to_string),
    }
}

impl Newer {
    /// Asks `url` for the newest release, and draws again once it knows.
    pub fn ask(url: String, ctx: egui::Context) -> Newer {
        let (send, reply) = channel();
        // Left to itself: the program's end does not wait for it.
        std::thread::spawn(move || {
            // Nobody listens once the switch is off or the program ends.
            let _ = send.send(ask(&url, TIME_LIMIT));
            ctx.request_repaint();
        });
        Newer {
            reply: Some(reply),
            latest: None,
        }
    }

    /// Takes `tag` as the answer, for a script.
    pub fn answer(&mut self, tag: &str) {
        self.reply = None;
        self.latest = tagged(tag).map(|version| Release {
            version,
            signed: None,
        });
    }

    /// Drops what is known and what is still to come.
    pub fn forget(&mut self) {
        *self = Newer::default();
    }

    /// What is known now.
    pub fn state(&mut self) -> State {
        match self.reply.as_ref().map(Receiver::try_recv) {
            Some(Ok(latest)) => {
                self.latest = latest;
                self.reply = None;
            }
            // The thread broke off and will never answer.
            Some(Err(TryRecvError::Disconnected)) => self.reply = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match self.latest.as_ref().map(|r| r.version) {
            None => State::Unknown,
            Some(latest) if is_newer(latest) => State::Newer(latest),
            Some(_) => State::UpToDate,
        }
    }

    /// The signature of the newer release's installer, if it has a valid line.
    pub fn signed(&self) -> Option<&Signed> {
        self.latest.as_ref()?.signed.as_ref()
    }
}

#[cfg(test)]
pub(crate) mod tests;
