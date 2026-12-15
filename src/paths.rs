//! Path conversions for Win32 calls that `std::fs` would otherwise handle.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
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
///
/// Fails if the path would name a different file without the prefix: Windows
/// normalizes ordinary paths, for example dropping trailing dots and spaces.
pub fn for_shell(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    // Work in UTF-16, as file names may not be valid Unicode.
    let units: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    let strip = |prefix: &str| {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        units.strip_prefix(prefix.as_slice())
    };
    let plain = if let Some(share) = strip(r"\\?\UNC\") {
        let mut plain: Vec<u16> = r"\\".encode_utf16().collect();
        plain.extend_from_slice(share);
        plain
    } else if let Some(rest) = strip(r"\\?\")
        && rest.get(1) == Some(&u16::from(b':'))
    {
        rest.to_vec()
    } else {
        return Ok(absolute);
    };

    let ends_badly = plain
        .split(|unit| *unit == u16::from(b'\\'))
        .any(|part| matches!(part.last(), Some(&unit) if unit == u16::from(b'.') || unit == u16::from(b' ')));
    let plain = PathBuf::from(OsString::from_wide(&plain));
    if ends_badly || std::path::absolute(&plain)?.as_os_str() != plain.as_os_str() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path can only be used with its \\\\?\\ prefix",
        ));
    }
    Ok(plain)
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
    fn for_shell_rejects_paths_that_would_name_another_file() {
        for input in [
            r"\\?\C:\pics\a.jpg.",
            r"\\?\C:\pics\a.jpg ",
            r"\\?\C:\pics.\a.jpg",
            r"\\?\C:\pics \a.jpg",
            r"\\?\UNC\host\share\a.jpg.",
        ] {
            assert!(for_shell(Path::new(input)).is_err(), "{input}");
        }
    }

    #[test]
    fn for_shell_handles_names_that_are_not_valid_unicode() {
        let name = |prefix: &str| {
            let mut units: Vec<u16> = prefix.encode_utf16().collect();
            units.push(0xd800);
            PathBuf::from(OsString::from_wide(&units))
        };
        assert_eq!(for_shell(&name(r"\\?\C:\a")).unwrap(), name(r"C:\a"));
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
