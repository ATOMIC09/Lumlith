//! Whether there is a newer release. The window asks once at each start, on a thread of its
//! own, and nothing waits for the answer. Whatever goes wrong is as if nothing had been asked.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eframe::egui;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// A release's number: major, minor, patch.
pub type Version = [u64; 3];

/// This program's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// How long the question may take, all of it.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// The most bytes of an answer that are read.
const MOST_BYTES: u64 = 1 << 20;
/// The most redirects followed: GitHub sends one for a renamed or moved repository.
const MOST_REDIRECTS: u32 = 3;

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

/// The newest release, as far as it is known.
#[derive(Default)]
pub struct Newer {
    reply: Option<Receiver<Option<Version>>>,
    latest: Option<Version>,
}

/// Whether to ask: only at the program's start, not for a window that follows a lost one,
/// never in a script run, and not when the user has turned it off.
pub fn asks(first_window: bool, scripted: bool, on: bool) -> bool {
    first_window && !scripted && on
}

/// Where the newest release of the source at `address` is asked for.
fn question(address: &str) -> Option<String> {
    let repository = address.strip_prefix("https://github.com/")?;
    Some(format!(
        "https://api.github.com/repos/{repository}/releases/latest"
    ))
}

/// `major.minor.patch`, in digits only.
fn number(text: &str) -> Option<Version> {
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

/// The number in the answer's `tag_name`.
fn answered(answer: &[u8]) -> Option<Version> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    tagged(answer.get("tag_name")?.as_str()?)
}

/// Asks `url` once, following a few redirects, all within `limit`. Sends nothing of the user or
/// the computer. Of the answer only a number is taken; nothing in it is opened.
fn ask(url: &str, limit: Duration) -> Option<Version> {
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
    answered(&body.read_to_vec().ok()?)
}

impl Newer {
    /// Asks for the newest release of the source at `address`, and draws again once it knows.
    pub fn ask(address: &str, ctx: egui::Context) -> Newer {
        let Some(url) = question(address) else {
            return Newer::default();
        };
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
        self.latest = tagged(tag);
    }

    /// Drops what is known and what is still to come.
    pub fn forget(&mut self) {
        *self = Newer::default();
    }

    /// What is known now.
    pub fn state(&mut self) -> State {
        if let Some(latest) = self.reply.as_ref().and_then(|r| r.try_recv().ok()) {
            self.latest = latest;
            self.reply = None;
        }
        match self.latest {
            None => State::Unknown,
            Some(latest) if Some(latest) > number(CURRENT) => State::Newer(latest),
            Some(_) => State::UpToDate,
        }
    }
}

#[cfg(test)]
mod tests;
