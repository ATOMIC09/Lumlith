use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread::JoinHandle;

use super::*;

/// A server on this computer that answers one request with `answer`; returns its address and
/// what it was asked.
fn server(answer: Vec<u8>) -> (String, JoinHandle<String>) {
    let (url, asked) = server_of(vec![answer]);
    let first = std::thread::spawn(move || asked.join().unwrap().remove(0));
    (url, first)
}

/// Such a server for one request after another, each on a connection of its own.
pub(crate) fn server_of(answers: Vec<Vec<u8>>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/latest", listener.local_addr().unwrap());
    let asked = std::thread::spawn(move || {
        let answer_one = |answer: Vec<u8>| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            let mut part = [0; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0);
                asked.extend_from_slice(&part[..n]);
            }
            // The asker may stop reading early.
            let _ = stream.write_all(&answer);
            String::from_utf8(asked).unwrap()
        };
        answers.into_iter().map(answer_one).collect()
    });
    (url, asked)
}

/// A redirect to `/to` on the same server.
fn moved(status: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nLocation: /to\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .into_bytes()
}

pub(crate) fn reply(status: &str, body: &str) -> Vec<u8> {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
        .into_bytes()
}

/// The number of an asked release.
fn version_at(url: &str, limit: Duration) -> Option<Version> {
    ask(url, limit).map(|r| r.version)
}

fn asked_of(answer: Vec<u8>) -> Option<Version> {
    let (url, asked) = server(answer);
    let found = version_at(&url, TIME_LIMIT);
    asked.join().unwrap();
    found
}

const RELEASE: &str = r#"{"tag_name": "v1.2.10", "html_url": "https://example.com"}"#;

#[test]
fn the_question_names_the_program_and_nothing_else() {
    let (url, asked) = server(reply("200 OK", RELEASE));
    assert_eq!(version_at(&url, TIME_LIMIT), Some([1, 2, 10]));
    let asked = asked.join().unwrap().to_ascii_lowercase();
    let mut lines: Vec<&str> = asked.trim().lines().collect();
    assert_eq!(lines.remove(0), "get /latest http/1.1");
    let mut names: Vec<&str> = lines.iter().filter_map(|l| l.split(':').next()).collect();
    names.sort_unstable();
    assert_eq!(names, ["accept", "host", "user-agent"]);
    let agent = format!("user-agent: lumlith/{CURRENT}");
    assert!(lines.contains(&agent.as_str()), "{asked}");
    assert!(lines.contains(&"accept: */*"), "{asked}");
}

#[test]
fn what_is_no_release_is_no_answer() {
    assert_eq!(asked_of(reply("404 Not Found", RELEASE)), None);
    assert_eq!(asked_of(reply("500 Internal Server Error", "")), None);
    assert_eq!(asked_of(reply("200 OK", "not JSON")), None);
}

#[test]
fn a_redirect_is_followed() {
    for status in ["301 Moved Permanently", "307 Temporary Redirect"] {
        let (url, asked) = server_of(vec![moved(status), reply("200 OK", RELEASE)]);
        assert_eq!(version_at(&url, TIME_LIMIT), Some([1, 2, 10]), "{status}");
        let asked = asked.join().unwrap();
        assert!(asked[1].starts_with("GET /to "), "{status}");
    }
    // To nowhere.
    let (url, asked) = server_of(vec![moved("301 Moved"), reply("404 Not Found", "")]);
    assert_eq!(version_at(&url, TIME_LIMIT), None);
    asked.join().unwrap();
}

#[test]
fn too_many_redirects_are_no_answer() {
    // As many as are followed lead to the release; one more is given up.
    let chain = |redirects: u32| {
        let mut answers = vec![moved("301 Moved"); redirects as usize];
        answers.push(reply("200 OK", RELEASE));
        answers
    };
    let (url, asked) = server_of(chain(MOST_REDIRECTS));
    assert_eq!(version_at(&url, TIME_LIMIT), Some([1, 2, 10]));
    asked.join().unwrap();
    // The server is left waiting for a request that does not come.
    let mut answers = chain(MOST_REDIRECTS + 1);
    answers.pop();
    let (url, asked) = server_of(answers);
    assert_eq!(version_at(&url, TIME_LIMIT), None);
    asked.join().unwrap();
}

#[test]
fn a_long_answer_is_not_read() {
    let filler = " ".repeat(MOST_BYTES as usize);
    let body = format!("{RELEASE}{filler}");
    assert_eq!(asked_of(reply("200 OK", &body)), None);
}

#[test]
fn a_silent_or_missing_server_is_given_up() {
    // Accepts nothing: the request waits until the limit.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    assert_eq!(version_at(&url, Duration::from_millis(200)), None);
    drop(listener);
    assert_eq!(version_at(&url, Duration::from_millis(500)), None);
}

#[test]
fn only_three_numbers_after_a_v() {
    assert_eq!(tagged("v1.1.0"), Some([1, 1, 0]));
    assert_eq!(tagged("v10.0.12"), Some([10, 0, 12]));
    for tag in [
        "",
        "v",
        "1.1.0",
        "V1.1.0",
        "v1.1",
        "v1.1.0.1",
        "v1.1.0-rc1",
        "v1.+1.0",
        "v1..0",
        "v1.1.0 ",
        "latest",
    ] {
        assert_eq!(tagged(tag), None, "{tag}");
    }
    assert!(answered(br#"{"tag_name": 3}"#).is_none());
    assert!(answered(br#"{"name": "v1.1.0"}"#).is_none());
}

#[test]
fn of_a_release_without_a_valid_line_only_the_number_is_kept() {
    for body in ["", "text", "<!-- lumlith-update 99.0.0 00000000 00 -->"] {
        let answer = serde_json::json!({ "tag_name": "v99.0.0", "body": body }).to_string();
        let release = answered(answer.as_bytes()).unwrap();
        assert_eq!(release.version, [99, 0, 0]);
        assert!(release.signed.is_none(), "{body}");
    }
}

#[test]
fn versions_are_compared_as_numbers() {
    let mine = number(CURRENT).unwrap();
    let [major, minor, patch] = mine;
    let mut newer = Newer::default();
    assert_eq!(newer.state(), State::Unknown);
    for (tag, state) in [
        (format!("v{major}.{minor}.{patch}"), State::UpToDate),
        ("v0.9.99".to_string(), State::UpToDate),
        (
            format!("v{major}.{}.0", minor + 10),
            State::Newer([major, minor + 10, 0]),
        ),
        ("nothing".to_string(), State::Unknown),
    ] {
        newer.answer(&tag);
        assert_eq!(newer.state(), state, "{tag}");
    }
    newer.answer("v99.0.0");
    newer.forget();
    assert_eq!(newer.state(), State::Unknown);
}

#[test]
fn the_address_of_the_question() {
    assert_eq!(
        question("https://github.com/owner/name").as_deref(),
        Some("https://api.github.com/repos/owner/name/releases/latest")
    );
    assert_eq!(question(""), None);
}

#[test]
fn it_asks_only_at_a_start_by_a_person_who_has_not_said_no() {
    for first in [false, true] {
        for scripted in [false, true] {
            for on in [false, true] {
                assert_eq!(asks(first, scripted, on), first && !scripted && on);
            }
        }
    }
}

#[test]
fn a_question_that_breaks_off_is_no_longer_waited_for() {
    let (send, reply) = channel();
    let mut newer = Newer {
        reply: Some(reply),
        latest: None,
    };
    assert_eq!(newer.state(), State::Unknown);
    assert!(newer.reply.is_some());
    drop(send);
    assert_eq!(newer.state(), State::Unknown);
    assert!(newer.reply.is_none());
}
