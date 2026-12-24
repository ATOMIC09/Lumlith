//! The codes and names Windows Installer knows the package by.

use uuid::{Builder, Uuid};

/// Where the hash of a code starts: a number of Lumlith's own, so that its codes are its own.
const START: u128 = 0x3b9e_7c14_5a02_4f6d_8d31_c6a4_19e2_7f58;
/// The multiplier of the 128-bit FNV-1a hash.
const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;

/// A code that stays the same for the same name and purpose, as Windows writes codes.
pub fn fixed(name: &str, purpose: &str) -> String {
    let hash = format!("{name}/{purpose}")
        .bytes()
        .fold(START, |hash, byte| {
            (hash ^ u128::from(byte)).wrapping_mul(PRIME)
        });
    // Version 8: a code whose bits the maker chose.
    braced(Builder::from_custom_bytes(hash.to_be_bytes()).into_uuid())
}

/// The product code: each version is a product of its own, so that it can replace older ones.
pub fn product(name: &str, version: &str) -> String {
    fixed(name, &format!("product/{version}"))
}

/// The upgrade code, the same for all versions of a name.
pub fn upgrade(name: &str) -> String {
    fixed(name, "upgrade")
}

/// Braces and capitals.
fn braced(code: Uuid) -> String {
    format!("{{{code}}}").to_uppercase()
}

/// `short|long` for a folder or shortcut name that may not fit the old 8.3 form.
pub fn short_long(name: &str) -> String {
    if name.len() <= 8 {
        name.to_string()
    } else {
        format!("{}~1|{name}", name[..6].to_uppercase())
    }
}

/// The version as three numbers; what follows a `-` or `+` is no number.
pub fn version_numbers(version: &str) -> Result<String, String> {
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = numbers.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|n| n.parse::<u16>().is_err()) {
        return Err(format!("the version {version} is not three numbers"));
    }
    Ok(numbers.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_name_and_version() {
        assert_eq!(product("A", "1.0.0"), product("A", "1.0.0"));
        assert_ne!(product("A", "1.0.0"), product("A", "1.0.1"));
        assert_ne!(product("A", "1.0.0"), product("B", "1.0.0"));
        assert_eq!(upgrade("A"), upgrade("A"));
        assert_ne!(upgrade("A"), upgrade("B"));
        let code = upgrade("A");
        assert!(code.starts_with('{') && code.len() == 38 && code == code.to_uppercase());
    }

    #[test]
    fn names_fit_the_old_form() {
        assert_eq!(short_long("Lumlith"), "Lumlith");
        assert_eq!(short_long("LumlithTest"), "LUMLIT~1|LumlithTest");
    }

    #[test]
    fn versions_are_three_numbers() {
        assert_eq!(version_numbers("1.2.3-rc.1").unwrap(), "1.2.3");
        assert!(version_numbers("1.2").is_err());
        assert!(version_numbers("1.2.x").is_err());
    }
}
