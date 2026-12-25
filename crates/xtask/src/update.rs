//! Says what the program would make of an installer and a release's text.

use std::path::Path;

/// Checks the installer against the line in the release's text, as the version `version`, with
/// the built-in keys or those of `key_file`.
pub fn check(
    installer: &Path,
    notes: &Path,
    version: &str,
    key_file: Option<&Path>,
) -> Result<(), String> {
    let read = |path: &Path| {
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let text = |path: &Path| {
        String::from_utf8(read(path)?).map_err(|_| format!("{} is no text", path.display()))
    };
    let keys = match key_file {
        Some(path) => update::keys(&text(path)?),
        None => update::known_keys(),
    };
    let signed = update::signed(&text(notes)?, version, &keys).map_err(|r| r.to_string())?;
    if !signed.fits(&read(installer)?) {
        return Err("the file does not fit the signature".to_string());
    }
    if version.contains("-try") {
        println!("The signature fits. A trial: Lumlith does not take it as an update.");
    } else {
        println!("Lumlith would install this as version {version}");
    }
    Ok(())
}
