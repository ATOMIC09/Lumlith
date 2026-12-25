//! The changes of releases: fetched when "What's new" asks for them, on a thread of its own, and
//! kept until the program ends.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;

use super::notes::{Block, read};
use crate::newer::{Version, release_text};

/// What "What's new" has to show.
#[derive(Debug, PartialEq)]
pub(super) enum Changes<'a> {
    /// Still on the way.
    Loading,
    /// There is nothing to be had.
    Failed,
    /// The text.
    Read(&'a [Block]),
}

/// What a script gives in place of a fetch.
pub enum Given {
    /// The text of a release, already read.
    Text(Vec<Block>),
    /// The fetch has failed.
    Failed,
    /// The fetch has no end.
    Loading,
}

impl Given {
    /// The text of a release.
    pub fn text(body: &str) -> Given {
        Given::Text(read(body))
    }
}

/// How far the fetch of one release is.
enum Fetch {
    Coming(Receiver<Option<Vec<Block>>>),
    Read(Vec<Block>),
    Failed,
}

/// The changes by release.
#[derive(Default)]
pub struct Notes {
    fetched: HashMap<Version, Fetch>,
    given: Option<Given>,
}

impl Notes {
    /// Fetches the text of `version` from `url`, unless it is there or on its way; without an
    /// address it fails.
    pub(super) fn want(&mut self, version: Version, url: Option<String>, ctx: &egui::Context) {
        if matches!(
            self.fetched.get(&version),
            Some(Fetch::Coming(_) | Fetch::Read(_))
        ) {
            return;
        }
        let Some(url) = url else {
            self.fetched.insert(version, Fetch::Failed);
            return;
        };
        let (send, reply) = channel();
        let ctx = ctx.clone();
        // Left to itself: the program's end does not wait for it.
        std::thread::spawn(move || {
            // Nobody listens once the program ends.
            let _ = send.send(release_text(&url).map(|body| read(&body)));
            ctx.request_repaint();
        });
        self.fetched.insert(version, Fetch::Coming(reply));
    }

    /// Takes what a script gives, in place of what is fetched.
    pub fn give(&mut self, given: Given) {
        self.given = Some(given);
    }

    /// Whether a fetch is on its way.
    pub(super) fn coming(&self) -> bool {
        self.fetched.values().any(|f| matches!(f, Fetch::Coming(_)))
    }

    /// What there is of `version` now.
    pub(super) fn of(&mut self, version: Version) -> Changes<'_> {
        if let Some(Fetch::Coming(reply)) = self.fetched.get(&version) {
            match reply.try_recv() {
                Ok(Some(blocks)) => {
                    self.fetched.insert(version, Fetch::Read(blocks));
                }
                // Also a thread that broke off, which will never answer.
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.fetched.insert(version, Fetch::Failed);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        match &self.given {
            Some(Given::Text(blocks)) => return Changes::Read(blocks),
            Some(Given::Failed) => return Changes::Failed,
            Some(Given::Loading) => return Changes::Loading,
            None => {}
        }
        match self.fetched.get(&version) {
            Some(Fetch::Read(blocks)) => Changes::Read(blocks),
            Some(Fetch::Failed) => Changes::Failed,
            // A script run asks nobody, and waits.
            Some(Fetch::Coming(_)) | None => Changes::Loading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::newer::tests::{reply, server_of};

    fn settled(notes: &mut Notes, version: Version) -> bool {
        while notes.of(version) == Changes::Loading {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        notes.of(version) != Changes::Failed
    }

    #[test]
    fn a_fetch_that_breaks_off_has_failed() {
        let (send, reply) = channel();
        let mut notes = Notes::default();
        let version = [1, 0, 2];
        notes.fetched.insert(version, Fetch::Coming(reply));
        assert_eq!(notes.of(version), Changes::Loading);
        drop(send);
        assert_eq!(notes.of(version), Changes::Failed);
        assert!(!notes.coming());
    }

    #[test]
    fn a_text_is_asked_for_once_and_a_failure_again() {
        let ctx = egui::Context::default();
        let (url, asked) = server_of(vec![
            reply("404 Not Found", "{}"),
            reply("200 OK", r#"{"body": "A change.\r\n## Download\r\nNo."}"#),
        ]);
        let mut notes = Notes::default();
        let version = [1, 0, 2];
        notes.want(version, Some(url.clone()), &ctx);
        assert!(!settled(&mut notes, version));
        notes.want(version, Some(url.clone()), &ctx);
        assert!(settled(&mut notes, version));
        // Kept: the server would not answer a third time.
        notes.want(version, Some(url), &ctx);
        assert!(!notes.coming());
        assert_eq!(notes.of(version), Changes::Read(&read("A change.")));
        assert_eq!(asked.join().unwrap().len(), 2);
    }
}
