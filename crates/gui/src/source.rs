//! The address of the program's source, from the name of a git remote.
//!
//! The build script takes this file in too, so it uses nothing of the crate. The address is
//! never written into the repository: it names its owner.

/// The https address of a repository on GitHub, from a remote's address; `None` for anything
/// else, above all an address that carries a user, a password or a token.
pub fn source_address(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let path = match remote.strip_prefix("https://github.com/") {
        Some(path) => path.strip_suffix(".git").unwrap_or(path),
        None => remote
            .strip_prefix("git@github.com:")?
            .strip_suffix(".git")?,
    };
    let (owner, name) = path.split_once('/')?;
    let plain = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (plain(owner) && plain(name)).then(|| format!("https://github.com/{owner}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accepted_forms_become_https() {
        for remote in [
            "https://github.com/owner/name",
            "https://github.com/owner/name.git",
            "git@github.com:owner/name.git",
            "https://github.com/owner/name\n",
        ] {
            assert_eq!(
                source_address(remote).as_deref(),
                Some("https://github.com/owner/name"),
                "{remote}"
            );
        }
    }

    #[test]
    fn everything_else_is_no_address() {
        for remote in [
            "",
            "https://user:token@github.com/a/b",
            "https://token@github.com/owner/name.git",
            "http://github.com/owner/name",
            "ssh://git@github.com/owner/name.git",
            "git@github.com:owner/name",
            "user@github.com:owner/name.git",
            "https://example.com/owner/name",
            "https://github.com.example.com/owner/name",
            "https://github.com/owner",
            "https://github.com/owner/",
            "https://github.com//name",
            "https://github.com/owner/name/",
            "https://github.com/owner/name/tree",
            "https://github.com/owner/..",
            "https://github.com/owner/name?token=x",
            "https://github.com/owner/na me",
            "../name",
        ] {
            assert_eq!(source_address(remote), None, "{remote}");
        }
    }
}
