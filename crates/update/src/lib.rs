//! Whether a downloaded installer is one the owner of the program signed, as the version offered.
//!
//! Signed is the text `lumlith-update <version>\n` followed by all bytes of the installer, with
//! Ed25519. The text of a release carries the signature in one line:
//! `<!-- lumlith-update <version> <key> <signature> -->`, where `<key>` is the first 8 hex digits
//! of the public key and `<signature>` 128 hex digits, both in small letters.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_compact::{PublicKey, Signature};

/// A release's number: major, minor, patch.
pub type Version = [u64; 3];

/// The public keys the program takes, as a PEM file.
const KEY_FILE: &str = include_str!("../update-key.pem");
/// How the line with a signature starts.
const MARKER: &str = "<!-- lumlith-update ";
/// What stands before the 32 bytes of an Ed25519 key in a `PUBLIC KEY` block.
const DER_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// A public key that signatures are checked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key([u8; 32]);

impl Key {
    /// The short name under which a signature's line names the key.
    fn name(&self) -> String {
        self.0[..4].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The signature in a release's text, not yet held against an installer.
#[derive(Clone, Debug)]
pub struct Signed {
    version: String,
    key: Key,
    signature: [u8; 64],
}

impl Signed {
    /// True only if the signature is one of this installer as this version.
    pub fn fits(&self, installer: &[u8]) -> bool {
        let check = || {
            let key = PublicKey::from_slice(&self.key.0)?;
            let mut state = key.verify_incremental(&Signature::from_slice(&self.signature)?)?;
            state.absorb(format!("lumlith-update {}\n", self.version));
            state.absorb(installer);
            state.verify()
        };
        check().is_ok()
    }
}

/// Why a release's text holds no signature to check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The text has no line with a signature.
    NoLine,
    /// The text has more than one such line.
    SeveralLines,
    /// The line has another form than it must have.
    Broken,
    /// The line is of this other version.
    OtherVersion(String),
    /// The line names a key that is not among those known.
    UnknownKey(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoLine => write!(f, "the text has no line with a signature"),
            Refusal::SeveralLines => write!(f, "the text has more than one line with a signature"),
            Refusal::Broken => write!(f, "the line with the signature is broken"),
            Refusal::OtherVersion(version) => {
                write!(f, "the signature is of another version, {version}")
            }
            Refusal::UnknownKey(name) => write!(f, "signed with a key that is not known, {name}"),
        }
    }
}

/// The keys of a PEM file: one for each `PUBLIC KEY` block that holds an Ed25519 key.
pub fn keys(pem: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut block: Option<String> = None;
    for line in pem.lines().map(str::trim) {
        if line == "-----BEGIN PUBLIC KEY-----" {
            block = Some(String::new());
        } else if line == "-----END PUBLIC KEY-----" {
            let der = block.take().and_then(|b| STANDARD.decode(b).ok());
            let key = der
                .as_deref()
                .and_then(|der| der.strip_prefix(&DER_PREFIX[..]))
                .and_then(|key| key.try_into().ok());
            keys.extend(key.map(Key));
        } else if let Some(block) = &mut block {
            block.push_str(line);
        }
    }
    keys
}

/// The keys built into the program.
pub fn known_keys() -> Vec<Key> {
    keys(KEY_FILE)
}

/// Bytes written as exactly `2 * N` hex digits in small letters.
fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let small = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if text.len() != 2 * N || !text.bytes().all(small) {
        return None;
    }
    let mut bytes = [0; N];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(bytes)
}

/// The signature in a release's text, if there is exactly one such line, well formed, of exactly
/// this version (a trial's is `1.0.2-try1`), with one of these keys.
pub fn signed(notes: &str, version: &str, keys: &[Key]) -> Result<Signed, Refusal> {
    // Any line that starts like one counts, so that a second, broken one is not passed over.
    let mut lines = notes.lines().filter(|l| l.starts_with(MARKER.trim_end()));
    let line = lines.next().ok_or(Refusal::NoLine)?;
    if lines.next().is_some() {
        return Err(Refusal::SeveralLines);
    }
    let parts: Vec<&str> = line
        .strip_prefix(MARKER)
        .and_then(|rest| rest.strip_suffix(" -->"))
        .ok_or(Refusal::Broken)?
        .split(' ')
        .collect();
    let [found, name, signature] = parts[..] else {
        return Err(Refusal::Broken);
    };
    let signature = hex::<64>(signature).ok_or(Refusal::Broken)?;
    hex::<4>(name).ok_or(Refusal::Broken)?;
    if found != version {
        return Err(Refusal::OtherVersion(found.to_string()));
    }
    let key = keys
        .iter()
        .find(|key| key.name() == name)
        .ok_or_else(|| Refusal::UnknownKey(name.to_string()))?;
    Ok(Signed {
        version: version.to_string(),
        key: *key,
        signature,
    })
}

/// The signature the program takes from a release's text for this version; never a trial's.
pub fn offered(notes: &str, version: Version) -> Option<Signed> {
    let [major, minor, patch] = version;
    signed(notes, &format!("{major}.{minor}.{patch}"), &known_keys()).ok()
}

#[cfg(test)]
mod tests;
