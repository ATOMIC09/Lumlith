use std::fmt;

/// Errors from reading a world.
#[derive(Debug)]
pub enum WorldError {
    /// A file could not be read.
    Io(std::io::Error),
    /// The data is damaged or does not follow the format.
    Corrupt(String),
    /// The data is valid but uses something not supported yet.
    Unsupported(String),
    /// The world changed while it was copied.
    Changed,
    /// An old copy of the world could not be replaced, as another program holds it.
    InUse(String),
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorldError::Io(e) => write!(f, "I/O error: {e}"),
            WorldError::Corrupt(m) => write!(f, "corrupt world data: {m}"),
            WorldError::Unsupported(m) => write!(f, "unsupported: {m}"),
            WorldError::InUse(m) => write!(f, "I/O error: could not replace the old snapshot: {m}"),
            WorldError::Changed => f.write_str(
                "I/O error: the world changed while it was copied; close the game and try again",
            ),
        }
    }
}

impl std::error::Error for WorldError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WorldError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for WorldError {
    fn from(e: std::io::Error) -> Self {
        WorldError::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_error_converts_and_displays() {
        let e: WorldError = std::io::Error::other("boom").into();
        assert!(matches!(e, WorldError::Io(_)));
        assert!(e.to_string().contains("boom"));
        assert!(std::error::Error::source(&e).is_some());
    }
}
