use super::*;

// The signatures were made by `openssl pkeyutl -sign -rawin` with a key made for this test only;
// its private half was not kept.
const INSTALLER: &[u8] = b"a made-up installer, only for the tests";
const KEY: &str = "-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAcRPmW8yNKw8ZFo6DwhPvBD5IithfibivxDGzH4ZC5IA=
-----END PUBLIC KEY-----
";
const OTHER_KEY: &str = "-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEA/D6zLajcED/7otj6eJdu/5Pn7qQGPwnlQcsEk5tTkPI=
-----END PUBLIC KEY-----
";
const NAME: &str = "7113e65b";
const RELEASE: &str = "e200f384bf6c51506d558d277824b2b623d6fde44f19ec1962113d2f22b7cac2\
                       9bfa5078c17e607848fd4975b146972731bb2020c279a50b6951b5d9b186520a";
const TRIAL: &str = "d5362ca3decd55a8727325820f51ab4163240795deeec659394f9a8b92dd220b\
                     be05a8740077d82fdeb5fbbafd21674116bb339de9d43929254a1a9f936ee409";

fn line(version: &str, name: &str, signature: &str) -> String {
    format!("<!-- lumlith-update {version} {name} {signature} -->")
}

/// A release's text as GitHub hands it out, with the line last.
fn notes(line: &str) -> String {
    format!("## New\r\n\r\n- Something\r\n\r\n{line}\r\n")
}

fn good() -> String {
    notes(&line("1.0.2", NAME, RELEASE))
}

#[test]
fn right_file() {
    let signed = signed(&good(), "1.0.2", &keys(KEY)).unwrap();
    assert!(signed.fits(INSTALLER));
}

#[test]
fn another_file() {
    let signed = signed(&good(), "1.0.2", &keys(KEY)).unwrap();
    let mut changed = INSTALLER.to_vec();
    changed[3] ^= 1;
    assert!(!signed.fits(&changed));
    assert!(!signed.fits(&INSTALLER[..INSTALLER.len() - 1]));
    assert!(!signed.fits(&[INSTALLER, b"x"].concat()));
}

#[test]
fn another_version() {
    let known = keys(KEY);
    assert_eq!(
        signed(&good(), "1.0.3", &known).unwrap_err(),
        Refusal::OtherVersion("1.0.2".into())
    );
    // The line's version rewritten: the signature no longer fits.
    let renamed = notes(&line("1.0.3", NAME, RELEASE));
    assert!(signed(&renamed, "1.0.2", &known).is_err());
    assert!(!signed(&renamed, "1.0.3", &known).unwrap().fits(INSTALLER));
}

#[test]
fn trial() {
    let known = keys(KEY);
    let text = notes(&line("1.0.2-try1", NAME, TRIAL));
    assert!(signed(&text, "1.0.2-try1", &known).unwrap().fits(INSTALLER));
    assert!(signed(&text, "1.0.2", &known).is_err());
    // A trial's signature under the release's number.
    let renamed = notes(&line("1.0.2", NAME, TRIAL));
    assert!(!signed(&renamed, "1.0.2", &known).unwrap().fits(INSTALLER));
}

#[test]
fn keys_of_a_file() {
    assert_eq!(keys(KEY).len(), 1);
    assert_eq!(keys(KEY)[0].name(), NAME);
    let both = format!("{OTHER_KEY}{}", KEY.replace('\n', "\r\n"));
    assert_eq!(keys(&both).len(), 2);
    let signed = signed(&good(), "1.0.2", &keys(&both)).unwrap();
    assert!(signed.fits(INSTALLER));
    assert!(keys("No key yet.\n").is_empty());
    // Each block of the built-in file has to be read.
    let blocks = KEY_FILE.matches("-----BEGIN").count();
    assert_eq!(known_keys().len(), blocks);
}

#[test]
fn another_or_no_key() {
    let unknown = Refusal::UnknownKey(NAME.into());
    for known in [keys(OTHER_KEY), Vec::new()] {
        assert_eq!(signed(&good(), "1.0.2", &known).unwrap_err(), unknown);
    }
    // Another key under the right name.
    let mut forged = keys(OTHER_KEY);
    forged[0].0[..4].copy_from_slice(&keys(KEY)[0].0[..4]);
    let signed_by_it = signed(&good(), "1.0.2", &forged).unwrap();
    assert!(!signed_by_it.fits(INSTALLER));
    let text = notes(&line("1.0.2", "00000000", RELEASE));
    assert_eq!(
        signed(&text, "1.0.2", &keys(KEY)).unwrap_err(),
        Refusal::UnknownKey("00000000".into())
    );
}

#[test]
fn missing_doubled_and_broken_lines() {
    let refusal = |text: &str| signed(text, "1.0.2", &keys(KEY)).unwrap_err();
    let good = line("1.0.2", NAME, RELEASE);
    assert_eq!(refusal(""), Refusal::NoLine);
    assert_eq!(refusal("## New\n"), Refusal::NoLine);
    assert_eq!(refusal(&format!("{good}\n{good}")), Refusal::SeveralLines);
    let second = format!("{good}\n<!-- lumlith-update");
    assert_eq!(refusal(&second), Refusal::SeveralLines);
    for broken in [
        line("1.0.2", NAME, &RELEASE[..126]),
        line("1.0.2", NAME, &format!("{RELEASE}00")),
        line("1.0.2", NAME, &RELEASE.to_uppercase()),
        line("1.0.2", NAME, &RELEASE.replacen('e', "g", 1)),
        line("1.0.2", NAME, &RELEASE.replacen("e2", "+2", 1)),
        line("1.0.2", &NAME[..7], RELEASE),
        line("1.0.2", &NAME.to_uppercase(), RELEASE),
        good.replace(" -->", ""),
        good.replace(" -->", " x -->"),
        format!("{good} x"),
    ] {
        assert_eq!(refusal(&broken), Refusal::Broken, "{broken}");
    }
}

#[test]
fn the_program_takes_no_trial() {
    // Whatever the built-in keys are, a trial's line is of no release's number.
    let text = notes(&line("1.0.2-try1", NAME, TRIAL));
    assert!(offered(&text, [1, 0, 2]).is_none());
}
