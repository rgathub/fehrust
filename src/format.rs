use crate::filelist::FehFile;

/// Expand format specifiers in a title/format string.
///
/// Supported specifiers (matching feh):
///   %f — full file path
///   %F — full file path in double quotes
///   %n — file basename
///   %N — file basename in double quotes
///   %u — current file index (1-based)
///   %l — total file count
///   %z — zoom level (e.g. "1.00")
///   %w — image width
///   %h — image height
///   %v — program version
///   %a — "playing" or "paused"
///   %% — literal %
#[allow(clippy::too_many_arguments)]
pub fn expand_format(
    fmt: &str,
    file: Option<&FehFile>,
    index: usize,
    total: usize,
    zoom: f64,
    img_width: Option<u32>,
    img_height: Option<u32>,
    paused: bool,
) -> String {
    expand(
        fmt, file, index, total, zoom, img_width, img_height, paused, true,
    )
}

/// Like [`expand_format`] but leaves backslashes alone, for command lines
/// where they are Windows path separators (`C:\notes` must not become a
/// newline).
#[allow(clippy::too_many_arguments)]
pub fn expand_command(
    fmt: &str,
    file: Option<&FehFile>,
    index: usize,
    total: usize,
    zoom: f64,
    img_width: Option<u32>,
    img_height: Option<u32>,
    paused: bool,
) -> String {
    expand(
        fmt, file, index, total, zoom, img_width, img_height, paused, false,
    )
}

/// Appends a file path or name to a cmd command line so that cmd reads it
/// as one literal argument. Outside the template's own quotes the value is
/// wrapped in quotes; inside them it is not, so `"%f"` keeps working. Quotes
/// stop `&`, `|`, `<`, `>`, `^` and `(`; file names cannot contain `"`. Each
/// `%` is written as `"^%"`, outside the quotes, where `^` stops cmd from
/// expanding `%NAME%`; the program still receives one argument.
fn push_cmd_value(result: &mut String, value: &str, in_quotes: bool) {
    if !in_quotes {
        result.push('"');
    }
    for ch in value.chars() {
        match ch {
            '%' => result.push_str("\"^%\""),
            '"' => {}
            c => result.push(c),
        }
    }
    if !in_quotes {
        result.push('"');
    }
}

#[allow(clippy::too_many_arguments)]
fn expand(
    fmt: &str,
    file: Option<&FehFile>,
    index: usize,
    total: usize,
    zoom: f64,
    img_width: Option<u32>,
    img_height: Option<u32>,
    paused: bool,
    backslash_escapes: bool,
) -> String {
    let mut result = String::with_capacity(fmt.len() * 2);
    let mut chars = fmt.chars().peekable();
    // Whether the template has an open `"` at this point (command lines only).
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.next() {
                Some(spec @ ('f' | 'n' | 'F' | 'N')) => {
                    if let Some(f) = file {
                        let value = if spec.eq_ignore_ascii_case(&'f') {
                            f.path.to_string_lossy()
                        } else {
                            std::borrow::Cow::Borrowed(f.name.as_str())
                        };
                        if !backslash_escapes {
                            // A command line for cmd: a file name must never
                            // be read as cmd syntax (`&`, `|`, `%VAR%`).
                            push_cmd_value(&mut result, &value, in_quotes);
                        } else if spec.is_ascii_uppercase() {
                            result.push('"');
                            result.push_str(&value);
                            result.push('"');
                        } else {
                            result.push_str(&value);
                        }
                    }
                }
                Some('u') => {
                    result.push_str(&(index + 1).to_string());
                }
                Some('l') => {
                    result.push_str(&total.to_string());
                }
                Some('z') => {
                    result.push_str(&format!("{:.2}", zoom));
                }
                Some('w') => {
                    if let Some(w) = img_width {
                        result.push_str(&w.to_string());
                    }
                }
                Some('h') => {
                    if let Some(h) = img_height {
                        result.push_str(&h.to_string());
                    }
                }
                Some('v') => {
                    result.push_str(env!("CARGO_PKG_VERSION"));
                }
                Some('a') => {
                    result.push_str(if paused { "paused" } else { "playing" });
                }
                Some('s') => {
                    if let Some(f) = file
                        && let Some(size) = f.size
                    {
                        result.push_str(&size.to_string());
                    }
                }
                Some('%') => {
                    result.push('%');
                }
                Some(other) => {
                    result.push('%');
                    result.push(other);
                }
                None => {
                    result.push('%');
                }
            }
        } else if c == '\\' && backslash_escapes {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some(other) => {
                    result.push('\\');
                    result.push(other);
                }
                None => result.push('\\'),
            }
        } else {
            if c == '"' {
                in_quotes = !in_quotes;
            }
            result.push(c);
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_file() -> FehFile {
        FehFile {
            path: PathBuf::from("C:\\images\\photo.jpg"),
            name: "photo.jpg".to_string(),
            size: Some(4096),
            mtime: None,
            width: Some(1920),
            height: Some(1080),
        }
    }

    #[test]
    fn expand_f() {
        let f = test_file();
        let result = expand_format("%f", Some(&f), 0, 1, 1.0, None, None, false);
        assert_eq!(result, "C:\\images\\photo.jpg");
    }

    #[test]
    fn expand_n() {
        let f = test_file();
        let result = expand_format("%n", Some(&f), 0, 1, 1.0, None, None, false);
        assert_eq!(result, "photo.jpg");
    }

    #[test]
    fn expand_quoted_path_and_name() {
        let f = FehFile {
            path: PathBuf::from("C:\\a b\\c.jpg"),
            name: "c.jpg".to_string(),
            size: None,
            mtime: None,
            width: None,
            height: None,
        };
        let result = expand_format("%F %N", Some(&f), 0, 1, 1.0, None, None, false);
        assert_eq!(result, "\"C:\\a b\\c.jpg\" \"c.jpg\"");
    }

    #[test]
    fn command_expansion_quotes_file_values_for_cmd() {
        let f = FehFile::new(std::path::PathBuf::from(r"C:\a b&c\50%PATH%.jpg"));
        let run = |t: &str| expand_command(t, Some(&f), 0, 1, 1.0, None, None, false);
        let quoted = r#""C:\a b&c\50"^%"PATH"^%".jpg""#;
        // Bare and pre-quoted placeholders give the same safe text.
        assert_eq!(run("x %f"), format!("x {quoted}"));
        assert_eq!(run("x %F"), format!("x {quoted}"));
        assert_eq!(run("x \"%f\""), format!("x {quoted}"));
        assert_eq!(run("x %n"), r#"x "50"^%"PATH"^%".jpg""#);
        assert_eq!(run("x \"pre-%n\""), r#"x "pre-50"^%"PATH"^%".jpg""#);
    }

    #[test]
    fn command_expansion_keeps_backslashes() {
        let result = expand_command(r"type C:\notes\x.txt", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, r"type C:\notes\x.txt");
    }

    #[test]
    fn expand_u() {
        let result = expand_format("%u", None, 4, 10, 1.0, None, None, false);
        assert_eq!(result, "5"); // 1-based
    }

    #[test]
    fn expand_l() {
        let result = expand_format("%l", None, 0, 42, 1.0, None, None, false);
        assert_eq!(result, "42");
    }

    #[test]
    fn expand_z() {
        let result = expand_format("%z", None, 0, 1, 1.5, None, None, false);
        assert_eq!(result, "1.50");
    }

    #[test]
    fn expand_w() {
        let result = expand_format("%w", None, 0, 1, 1.0, Some(800), None, false);
        assert_eq!(result, "800");
    }

    #[test]
    fn expand_h() {
        let result = expand_format("%h", None, 0, 1, 1.0, None, Some(600), false);
        assert_eq!(result, "600");
    }

    #[test]
    fn expand_v() {
        let result = expand_format("%v", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn expand_a_playing() {
        let result = expand_format("%a", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "playing");
    }

    #[test]
    fn expand_a_paused() {
        let result = expand_format("%a", None, 0, 1, 1.0, None, None, true);
        assert_eq!(result, "paused");
    }

    #[test]
    fn expand_s() {
        let f = test_file();
        let result = expand_format("%s", Some(&f), 0, 1, 1.0, None, None, false);
        assert_eq!(result, "4096");
    }

    #[test]
    fn expand_literal_percent() {
        let result = expand_format("100%%", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "100%");
    }

    #[test]
    fn expand_backslash_n() {
        let result = expand_format("line1\\nline2", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "line1\nline2");
    }

    #[test]
    fn expand_unknown() {
        let result = expand_format("%Q", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "%Q");
    }

    #[test]
    fn expand_multiple() {
        let f = test_file();
        let result = expand_format("%n [%u of %l]", Some(&f), 2, 10, 1.0, None, None, false);
        assert_eq!(result, "photo.jpg [3 of 10]");
    }

    #[test]
    fn expand_none_file() {
        let result = expand_format("%f %n %s", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "  ");
    }

    #[test]
    fn expand_trailing_percent() {
        let result = expand_format("hello%", None, 0, 1, 1.0, None, None, false);
        assert_eq!(result, "hello%");
    }
}
