//! Path conversions for Win32 calls that `std::fs` would otherwise handle.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// NUL-terminated UTF-16 for a `PCWSTR` argument.
pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// A `\\?\` path, which file APIs accept beyond 260 characters. Only the
/// parent has to exist, and a symlink in the last component isn't followed.
pub fn verbatim(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => Ok(std::fs::canonicalize(parent)?.join(name)),
        _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
    }
}

/// An absolute path without the `\\?\` prefix, which shell APIs reject.
pub fn for_shell(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let Some(text) = absolute.to_str() else {
        return Ok(absolute);
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{share}")));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => Ok(PathBuf::from(rest)),
        _ => Ok(absolute),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn for_shell_strips_verbatim_prefixes() {
        for (input, expected) in [
            (r"\\?\C:\pics\a.jpg", r"C:\pics\a.jpg"),
            (r"\\?\UNC\host\share\a.jpg", r"\\host\share\a.jpg"),
            (r"C:\pics\a.jpg", r"C:\pics\a.jpg"),
        ] {
            assert_eq!(for_shell(Path::new(input)).unwrap(), Path::new(expected));
        }
    }

    #[test]
    fn verbatim_allows_a_missing_file_but_not_a_missing_parent() {
        let dir = tempfile::tempdir().unwrap();
        let path = verbatim(&dir.path().join("new.jpg")).unwrap();
        assert!(path.to_str().unwrap().starts_with(r"\\?\"));
        assert!(path.ends_with("new.jpg"));
        assert!(verbatim(&dir.path().join("missing").join("new.jpg")).is_err());
    }
}
