use crate::filelist::FehFile;

/// Execute a custom action command, expanding format specifiers.
///
/// Specifiers: %f=filepath, %n=filename, %u=index (1-based), %l=total
pub fn execute_action(action_str: &str, file: &FehFile, index: usize, total: usize) {
    let Some((program, args)) = build_argv(action_str, file, index, total) else {
        return;
    };

    // Run asynchronously so we don't block the UI
    std::thread::spawn(
        move || match std::process::Command::new(&program).args(&args).spawn() {
            Ok(mut child) => {
                let _ = child.wait();
            }
            Err(e) => {
                eprintln!("fehrust: failed to execute action '{}': {}", program, e);
            }
        },
    );
}

/// Splits the template into arguments first and only then expands the
/// specifiers in each one, so a file name with spaces stays one argument and
/// cannot add arguments of its own. Double quotes group words into one
/// argument and are removed.
fn build_argv(
    action_str: &str,
    file: &FehFile,
    index: usize,
    total: usize,
) -> Option<(String, Vec<String>)> {
    let mut parts = tokenize(action_str)
        .into_iter()
        .map(|token| expand_action(&token, file, index, total));
    let program = parts.next()?;
    Some((program, parts.collect()))
}

fn tokenize(template: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quoted = false;
    for c in template.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                in_token = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            c => {
                current.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

fn expand_action(action_str: &str, file: &FehFile, index: usize, total: usize) -> String {
    let mut result = String::with_capacity(action_str.len() * 2);
    let mut chars = action_str.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.next() {
                Some('f') => result.push_str(&file.path.to_string_lossy()),
                Some('n') => result.push_str(&file.name),
                Some('u') => result.push_str(&(index + 1).to_string()),
                Some('l') => result.push_str(&total.to_string()),
                Some('%') => result.push('%'),
                Some(other) => {
                    result.push('%');
                    result.push(other);
                }
                None => result.push('%'),
            }
        } else {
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
        FehFile::new(PathBuf::from("C:\\images\\photo.jpg"))
    }

    #[test]
    fn expand_action_f() {
        let f = test_file();
        let result = expand_action("echo %f", &f, 0, 1);
        assert!(result.contains("C:\\images\\photo.jpg"));
    }

    #[test]
    fn expand_action_n() {
        let f = test_file();
        let result = expand_action("%n", &f, 0, 1);
        assert_eq!(result, "photo.jpg");
    }

    #[test]
    fn expand_action_u() {
        let f = test_file();
        let result = expand_action("%u", &f, 3, 10);
        assert_eq!(result, "4");
    }

    #[test]
    fn expand_action_l() {
        let f = test_file();
        let result = expand_action("%l", &f, 0, 10);
        assert_eq!(result, "10");
    }

    #[test]
    fn expand_action_percent() {
        let f = test_file();
        let result = expand_action("%%", &f, 0, 1);
        assert_eq!(result, "%");
    }

    #[test]
    fn expand_action_mixed() {
        let f = test_file();
        let result = expand_action("cp %f /dest/%n", &f, 0, 1);
        assert_eq!(result, "cp C:\\images\\photo.jpg /dest/photo.jpg");
    }

    fn spaced_file() -> FehFile {
        FehFile::new(PathBuf::from("C:\\Jo Doe\\x --output=evil y.jpg"))
    }

    #[test]
    fn argv_keeps_path_with_spaces_as_one_argument() {
        let f = spaced_file();
        let (program, args) = build_argv("notepad %f", &f, 0, 1).unwrap();
        assert_eq!(program, "notepad");
        assert_eq!(args, vec!["C:\\Jo Doe\\x --output=evil y.jpg"]);
    }

    #[test]
    fn argv_name_inside_token_stays_one_argument() {
        let f = spaced_file();
        let (_, args) = build_argv("tool /select,%f -n %n", &f, 0, 1).unwrap();
        assert_eq!(
            args,
            vec![
                "/select,C:\\Jo Doe\\x --output=evil y.jpg",
                "-n",
                "x --output=evil y.jpg"
            ]
        );
    }

    #[test]
    fn argv_quotes_group_and_are_removed() {
        let f = test_file();
        let (program, args) =
            build_argv("\"C:\\Program Files\\app.exe\" \"%f\"", &f, 0, 1).unwrap();
        assert_eq!(program, "C:\\Program Files\\app.exe");
        assert_eq!(args, vec!["C:\\images\\photo.jpg"]);
    }

    #[test]
    fn argv_empty_template() {
        assert!(build_argv("   ", &test_file(), 0, 1).is_none());
    }
}
