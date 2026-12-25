//! The download of an installer, on a thread of its own: it is kept in memory, checked, and
//! only then stored.

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use update::Signed;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::speed::Speed;
use super::{Failure, Stage, store};
use crate::newer::{CURRENT, MOST_REDIRECTS};

/// What one download needs.
pub struct Job {
    /// Where the installer is.
    pub url: String,
    /// The one address that may be asked without https; `None` in a release.
    pub plain: Option<String>,
    /// The signature the installer must fit.
    pub signed: Signed,
    /// Where it is stored.
    pub folder: Option<PathBuf>,
    /// The program that is copied beside it.
    pub program: PathBuf,
    /// The most bytes taken.
    pub limit: u64,
}

/// Where a download stands.
enum End {
    Going,
    /// All bytes are here; they are checked and stored.
    Finishing,
    Ready,
    Failed(Failure),
}

struct State {
    bytes: u64,
    total: Option<u64>,
    speed: Speed,
    /// When the last byte came.
    last: Instant,
    end: End,
}

struct Shared {
    cancelled: AtomicBool,
    state: Mutex<State>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Held by the download's thread: if that is gone without an end, the download has failed.
/// The stall alone would miss it while the bytes are checked and stored.
struct Unended(Arc<Shared>);

impl Drop for Unended {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if matches!(state.end, End::Going | End::Finishing) && !self.0.cancelled() {
            state.end = End::Failed(Failure::NotFinished);
        }
    }
}

/// A download under way, or how it ended. Dropping it cancels it.
pub struct Download {
    shared: Arc<Shared>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::SeqCst);
    }
}

impl Download {
    fn new(end: End) -> Download {
        let now = Instant::now();
        let state = State {
            bytes: 0,
            total: None,
            speed: Speed::new(now),
            last: now,
            end,
        };
        Download {
            shared: Arc::new(Shared {
                cancelled: AtomicBool::new(false),
                state: Mutex::new(state),
            }),
        }
    }

    /// One that failed before it could start.
    pub fn failed(failure: Failure) -> Download {
        Download::new(End::Failed(failure))
    }

    /// Starts the thread, which calls `wake` whenever there is news.
    pub fn start(job: Job, wake: impl Fn() + Send + 'static) -> Download {
        let download = Download::new(End::Going);
        let shared = Arc::clone(&download.shared);
        // Left to itself: a silent server must not hold up anything.
        std::thread::spawn(move || {
            let _unended = Unended(Arc::clone(&shared));
            let end = run(&job, &shared, &wake);
            let mut state = shared.state();
            // A stall that was already said stands.
            if !shared.cancelled() {
                state.end = match end {
                    Ok(()) => End::Ready,
                    Err(failure) => End::Failed(failure),
                };
            }
            drop(state);
            wake();
        });
        download
    }

    /// Where it stands at `now`; without a byte for `stall` it has failed.
    pub fn stage(&self, now: Instant, stall: Duration) -> Stage {
        let mut state = self.shared.state();
        if matches!(state.end, End::Going) && now.saturating_duration_since(state.last) >= stall {
            state.end = End::Failed(Failure::NotFinished);
            self.shared.cancelled.store(true, Ordering::SeqCst);
        }
        match &state.end {
            End::Going | End::Finishing => Stage::Downloading {
                bytes: state.bytes,
                total: state.total,
                per_second: state.speed.per_second(now),
            },
            End::Ready => Stage::Ready,
            End::Failed(failure) => Stage::Failed(failure.clone()),
        }
    }

    /// Ends it with this failure.
    pub fn fail(&self, failure: Failure) {
        self.shared.state().end = End::Failed(failure);
    }
}

/// Fetches, checks and stores.
fn run(job: &Job, shared: &Shared, wake: &impl Fn()) -> Result<(), Failure> {
    let installer = fetch(job, shared, wake).ok_or(Failure::NotFinished)?;
    shared.state().end = End::Finishing;
    if !job.signed.fits(&installer) {
        return Err(Failure::NotVerified);
    }
    let folder = job.folder.as_deref().ok_or(Failure::NotFinished)?;
    store::write(folder, &installer, &job.program, || shared.cancelled())
}

/// True for an address that may be asked: https, or one below `plain`.
fn allowed(url: &str, plain: Option<&str>) -> bool {
    url.starts_with("https://")
        || plain.is_some_and(|p| url.strip_prefix(p).is_some_and(|r| r.starts_with('/')))
}

/// Where a redirect from `url` to `location` leads.
fn target(url: &str, location: &str) -> Option<String> {
    if location.contains("://") {
        return Some(location.to_string());
    }
    // A path on the same server; `//host` would be another one.
    if !location.starts_with('/') || location.starts_with("//") {
        return None;
    }
    let host = url.find("://")? + 3;
    let path = url[host..].find('/').map_or(url.len(), |at| host + at);
    Some(format!("{}{location}", &url[..path]))
}

/// The bytes at the job's address; `None` for anything but all of them.
fn fetch(job: &Job, shared: &Shared, wake: &impl Fn()) -> Option<Vec<u8>> {
    // The system's own TLS and certificates.
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    // Redirects are followed here, so that each address is looked at first.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .user_agent(format!("Lumlith/{CURRENT}"))
        .build()
        .into();
    let mut url = job.url.clone();
    for _ in 0..=MOST_REDIRECTS {
        if shared.cancelled() || !allowed(&url, job.plain.as_deref()) {
            return None;
        }
        let mut answer = agent.get(&url).call().ok()?;
        match answer.status().as_u16() {
            200 => {}
            301 | 302 | 303 | 307 | 308 => {
                let location = answer.headers().get("location")?.to_str().ok()?;
                url = target(&url, location)?;
                continue;
            }
            _ => return None,
        }
        let total = answer.body().content_length();
        if total.is_some_and(|t| t > job.limit) {
            return None;
        }
        {
            let mut state = shared.state();
            state.total = total;
            state.last = Instant::now();
        }
        wake();
        let mut reader = answer.body_mut().as_reader();
        let mut all = Vec::new();
        let mut part = vec![0; 64 << 10];
        loop {
            let n = reader.read(&mut part).ok()?;
            if shared.cancelled() {
                return None;
            }
            if n == 0 {
                return total.is_none_or(|t| t == all.len() as u64).then_some(all);
            }
            all.extend_from_slice(&part[..n]);
            if all.len() as u64 > job.limit {
                return None;
            }
            {
                let mut state = shared.state();
                let now = Instant::now();
                state.bytes = all.len() as u64;
                state.last = now;
                state.speed.add(now, n as u64);
            }
            wake();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_gone_while_finishing_did_not_finish() {
        let download = Download::new(End::Finishing);
        let shared = Arc::clone(&download.shared);
        let thread = std::thread::spawn(move || {
            let _unended = Unended(shared);
            panic!("the thread breaks off, as the test wants");
        });
        assert!(thread.join().is_err());
        let stage = download.stage(Instant::now(), Duration::from_secs(3600));
        assert_eq!(stage, Stage::Failed(Failure::NotFinished));
    }

    #[test]
    fn a_thread_that_ended_keeps_its_end() {
        let download = Download::new(End::Ready);
        drop(Unended(Arc::clone(&download.shared)));
        let stage = download.stage(Instant::now(), Duration::from_secs(3600));
        assert_eq!(stage, Stage::Ready);
    }
}
