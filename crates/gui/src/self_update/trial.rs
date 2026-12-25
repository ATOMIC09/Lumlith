//! The build for trying the self-update, feature `try-update`: all it reads from the
//! environment. A release has nothing of this file.

use std::path::PathBuf;

use update::{Key, keys as keys_of};

/// A variable that is set and not empty.
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// `LUMLITH_TRY_ADDRESS`, a server on this computer in place of both of GitHub's addresses.
pub fn address() -> Option<String> {
    local(&var("LUMLITH_TRY_ADDRESS")?)
}

/// The address if it is `http://127.0.0.1:<port>`; no other may be asked without https.
fn local(address: &str) -> Option<String> {
    let address = address.strip_suffix('/').unwrap_or(address);
    let port = address.strip_prefix("http://127.0.0.1:")?;
    port.parse::<u16>().ok()?;
    Some(address.to_string())
}

/// `LUMLITH_TRY_NAME`, in place of `Lumlith`.
pub fn name() -> Option<String> {
    var("LUMLITH_TRY_NAME").filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// `LUMLITH_TRY_DATA`, in place of the program's own data folder for `update`.
pub fn data() -> Option<PathBuf> {
    var("LUMLITH_TRY_DATA").map(PathBuf::from)
}

/// The keys of `LUMLITH_TRY_KEY`, a PEM file, in place of the built-in ones; none if the file
/// cannot be read.
pub fn keys() -> Option<Vec<Key>> {
    let file = var("LUMLITH_TRY_KEY")?;
    Some(keys_of(&std::fs::read_to_string(file).unwrap_or_default()))
}

/// `LUMLITH_TRY_AFTER`, the script the restarted program gets.
pub fn script_after() -> Option<String> {
    var("LUMLITH_TRY_AFTER")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_is_asked_without_https() {
        let good = Some("http://127.0.0.1:8000".to_string());
        assert_eq!(local("http://127.0.0.1:8000"), good);
        assert_eq!(local("http://127.0.0.1:8000/"), good);
        for address in [
            "http://127.0.0.1",
            "http://127.0.0.1:8000@example.com",
            "http://127.0.0.1.example.com:80",
            "http://example.com:8000",
            "https://127.0.0.1:8000",
        ] {
            assert_eq!(local(address), None, "{address}");
        }
    }
}
