use std::ffi::OsString;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use project::{UPDATE_INSTALLER, UPDATE_PROGRAM};

use super::download::{Download, Job};
use super::*;

/// A long limit for what has to happen.
const PATIENCE: Duration = Duration::from_secs(10);
/// A public key made for these tests, and the line it gives for `INSTALLER` as 9.9.9.
const KEY: &str = include_str!("testdata/key.pem");
const LINE: &str = include_str!("testdata/line.txt");
const INSTALLER: &[u8] = b"an installer for the tests of the download";

fn signed() -> Signed {
    update::signed(LINE.trim_end(), "9.9.9", &update::keys(KEY)).unwrap()
}

/// A server that gives one answer to each request in turn and then holds the connection until
/// the sender returned is dropped.
fn server(answers: Vec<(Vec<u8>, bool)>) -> (String, Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (hold, held) = channel::<()>();
    std::thread::spawn(move || {
        for (answer, silent) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            let mut part = [0; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut part).unwrap();
                asked.extend_from_slice(&part[..n]);
            }
            let _ = stream.write_all(&answer);
            if silent {
                let _ = held.recv();
            }
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    (address, hold)
}

fn reply(status: &str, length: usize, body: &[u8]) -> Vec<u8> {
    let head =
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    [head.as_bytes(), body].concat()
}

fn good() -> Vec<u8> {
    reply("200 OK", INSTALLER.len(), INSTALLER)
}

fn moved(to: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

/// A temporary folder with a program to copy, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let name = format!("lumlith-update-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("program.exe"), b"the program").unwrap();
        Temp(dir)
    }

    fn folder(&self) -> PathBuf {
        self.0.join("update")
    }

    fn job(&self, address: &str) -> Job {
        Job {
            url: format!("{address}/file"),
            plain: Some(address.to_string()),
            signed: signed(),
            folder: Some(self.folder()),
            program: self.0.join("program.exe"),
            limit: 1 << 20,
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Waits for the end of a download.
fn end_of(download: &Download, stall: Duration) -> Stage {
    let start = Instant::now();
    loop {
        match download.stage(Instant::now(), stall) {
            Stage::Downloading { .. } => assert!(start.elapsed() < PATIENCE),
            stage => return stage,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn fetched(tag: &str, answers: Vec<Vec<u8>>, change: impl Fn(&mut Job)) -> (Stage, Temp) {
    let tmp = Temp::new(tag);
    let (address, _hold) = server(answers.into_iter().map(|a| (a, false)).collect());
    let mut job = tmp.job(&address);
    change(&mut job);
    let stage = end_of(&Download::start(job, || {}), PATIENCE);
    (stage, tmp)
}

const NOT_FINISHED: Stage = Stage::Failed(Failure::NotFinished);

#[test]
fn a_good_file_is_stored_with_a_copy_of_the_program() {
    let (stage, tmp) = fetched("good", vec![good()], |_| {});
    assert_eq!(stage, Stage::Ready);
    let stored = |name| fs::read(tmp.folder().join(name)).unwrap();
    assert_eq!(stored(UPDATE_INSTALLER), INSTALLER);
    assert_eq!(stored(UPDATE_PROGRAM), b"the program");
}

#[test]
fn a_connection_cut_in_the_middle_is_a_failure() {
    let cut = reply("200 OK", INSTALLER.len(), &INSTALLER[..10]);
    let (stage, tmp) = fetched("cut", vec![cut], |_| {});
    assert_eq!(stage, NOT_FINISHED);
    assert!(!tmp.folder().exists());
}

#[test]
fn no_more_bytes_is_a_failure_and_the_numbers_show_it() {
    let tmp = Temp::new("silent");
    let part = reply("200 OK", INSTALLER.len(), &INSTALLER[..10]);
    let (address, _hold) = server(vec![(part, true)]);
    let download = Download::start(tmp.job(&address), || {});
    let start = Instant::now();
    loop {
        let now = Instant::now();
        let stage = download.stage(now, PATIENCE);
        if let Stage::Downloading {
            bytes: 10,
            total,
            per_second,
        } = stage
        {
            assert_eq!(total, Some(INSTALLER.len() as u64));
            assert!(per_second > 0);
            break;
        }
        assert!(start.elapsed() < PATIENCE, "{stage:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Later, without a byte.
    let later = Instant::now() + Duration::from_secs(4);
    let Stage::Downloading { per_second, .. } = download.stage(later, PATIENCE) else {
        panic!("over too soon");
    };
    assert_eq!(per_second, 0);
    assert_eq!(end_of(&download, Duration::from_millis(50)), NOT_FINISHED);
    assert!(!tmp.folder().exists());
}

#[test]
fn a_status_but_200_is_a_failure() {
    for status in [
        "404 Not Found",
        "204 No Content",
        "500 Internal Server Error",
    ] {
        let (stage, _tmp) = fetched("status", vec![reply(status, 0, b"")], |_| {});
        assert_eq!(stage, NOT_FINISHED, "{status}");
    }
}

#[test]
fn more_than_the_limit_is_a_failure() {
    let limit = |job: &mut Job| job.limit = INSTALLER.len() as u64 - 1;
    let (stage, _tmp) = fetched("limit", vec![good()], limit);
    assert_eq!(stage, NOT_FINISHED);
    // Also without a length said beforehand.
    let endless = [b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", INSTALLER].concat();
    let (stage, _tmp) = fetched("limit-unsaid", vec![endless], limit);
    assert_eq!(stage, NOT_FINISHED);
}

#[test]
fn a_redirect_is_followed() {
    let (stage, _tmp) = fetched("redirect", vec![moved("/to"), good()], |_| {});
    assert_eq!(stage, Stage::Ready);
    // As many as are followed, then one more.
    let mut three = vec![moved("/to"); 3];
    three.push(good());
    assert_eq!(fetched("three", three, |_| {}).0, Stage::Ready);
    let four = vec![moved("/to"); 4];
    assert_eq!(fetched("four", four, |_| {}).0, NOT_FINISHED);
}

#[test]
fn a_redirect_to_http_is_refused_when_https_is_asked_for() {
    // The second server would answer, and is not the one address excepted.
    let (other, _hold) = server(vec![(good(), false)]);
    let (stage, tmp) = fetched("plain", vec![moved(&format!("{other}/file"))], |_| {});
    assert_eq!(stage, NOT_FINISHED);
    assert!(!tmp.folder().exists());
    // Without an exception not even the first address is asked.
    let (stage, _tmp) = fetched("no-plain", vec![good()], |job| job.plain = None);
    assert_eq!(stage, NOT_FINISHED);
}

#[test]
fn a_wrong_file_is_not_written_to_the_disk() {
    let mut wrong = INSTALLER.to_vec();
    wrong[0] ^= 1;
    let answer = reply("200 OK", wrong.len(), &wrong);
    let (stage, tmp) = fetched("wrong", vec![answer], |_| {});
    assert_eq!(stage, Stage::Failed(Failure::NotVerified));
    assert!(!tmp.folder().exists());
}

#[test]
fn a_cancelled_download_leaves_nothing() {
    let tmp = Temp::new("cancel");
    let (first, rest) = INSTALLER.split_at(10);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (go, gone) = channel::<()>();
    let part = reply("200 OK", INSTALLER.len(), first);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut asked = [0; 1024];
        assert!(stream.read(&mut asked).unwrap() > 0);
        stream.write_all(&part).unwrap();
        gone.recv().unwrap();
        // The asker may be gone.
        let _ = stream.write_all(rest);
    });
    // Each wake of the thread; the channel ends with the thread.
    let (news, heard) = channel();
    let download = Download::start(tmp.job(&address), move || {
        let _ = news.send(());
    });
    heard.recv_timeout(PATIENCE).unwrap();
    drop(download);
    go.send(()).unwrap();
    while heard.recv_timeout(PATIENCE).is_ok() {}
    server.join().unwrap();
    assert!(!tmp.folder().exists());
}

#[test]
fn the_copy_gets_the_installer_the_program_and_the_arguments() {
    let folder = Path::new("a folder").join("update");
    let program = Path::new("the program folder").join("lumlith-app.exe");
    let started: Vec<OsString> = ["--worlds-dir", "my \"own\" worlds", "--script", "s", "a b"]
        .into_iter()
        .map(OsString::from)
        .collect();
    let command = copy_command(&folder, &program, &started);
    assert_eq!(command.get_program(), folder.join(UPDATE_PROGRAM));
    let args: Vec<OsString> = command.get_args().map(OsString::from).collect();
    #[cfg(windows)]
    {
        let Ok(options::Command::Apply {
            installer,
            program: read,
            args,
        }) = options::parse(&args)
        else {
            panic!("not read");
        };
        assert_eq!(installer, folder.join(UPDATE_INSTALLER));
        assert_eq!(read, program);
        assert_eq!(args, ["--worlds-dir", "my \"own\" worlds", "a b"]);
    }
    assert_eq!(args[0], APPLY);
}

#[test]
fn the_installer_of_a_version() {
    let Some((url, plain)) = installer_url([1, 2, 3]) else {
        // A build that knows no source.
        assert_eq!(about::source(), None);
        return;
    };
    assert!(url.ends_with("/releases/download/v1.2.3/lumlith-setup-1.2.3-windows-x64.msi"));
    assert!(url.starts_with("https://"));
    assert_eq!(plain, None);
}

#[cfg(not(feature = "try-update"))]
#[test]
fn a_script_run_of_a_normal_build_starts_nothing() {
    let mut update = SelfUpdate::new(None, true);
    update.pretend_installed();
    let ctx = eframe::egui::Context::default();
    update.download([9, 9, 9], Some(signed()), ctx);
    assert!(update.download.is_none());
    assert!(matches!(
        update.stage(),
        Some(Stage::Downloading { bytes: 0, .. })
    ));
    // Not from a stage that is only shown either.
    update.show([9, 9, 9], Stage::Ready);
    assert!(!update.restart() && !update.restarting());
    update.cancel();
    assert_eq!(update.stage(), None);
}

#[test]
fn how_the_update_went_is_said_for_eight_seconds() {
    let mut update = SelfUpdate::default();
    let start = Instant::now();
    assert_eq!(update.notice(start), None);
    update.show_after(After::Failed);
    let eight = Duration::from_secs(8);
    assert_eq!(update.notice(start), Some((After::Failed, eight)));
    let later = start + Duration::from_secs(7);
    assert_eq!(
        update.notice(later),
        Some((After::Failed, Duration::from_secs(1)))
    );
    assert_eq!(update.notice(start + eight), None);
    assert_eq!(update.notice(start), None);
}
