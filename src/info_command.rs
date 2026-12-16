//! Runs the user's `--info` command and captures what it prints.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A command still running after this long is killed and shows nothing.
pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// At most this many lines of output are shown.
const MAX_LINES: usize = 10;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs `command_line` through `cmd` and returns the first lines it printed
/// to stdout, or `None` when it could not start, timed out or printed nothing.
pub fn run_info_command(command_line: &str, timeout: Duration) -> Option<String> {
    // Hand the line to cmd as written: Rust's usual quoting escapes `"` in a
    // way cmd does not understand, which would break quoted paths (%F).
    let mut child = Command::new("cmd")
        .raw_arg(format!("/D /S /C \"{command_line}\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                // A grandchild may still hold the pipe open; don't wait for it.
                return None;
            }
        }
    }

    let bytes = reader.join().ok()?;
    first_lines(&String::from_utf8_lossy(&bytes))
}

fn first_lines(output: &str) -> Option<String> {
    let text = output
        .lines()
        .take(MAX_LINES)
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.trim_end();
    (!text.trim().is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(command: &str) -> Option<String> {
        run_info_command(command, INFO_TIMEOUT)
    }

    #[test]
    fn prints_command_output() {
        assert_eq!(run("echo hello").as_deref(), Some("hello"));
    }

    #[test]
    fn runs_shell_command_lists() {
        assert_eq!(run("echo a&echo b").as_deref(), Some("a\nb"));
    }

    #[test]
    fn keeps_at_most_ten_lines() {
        let command = (1..=12)
            .map(|n| format!("echo {n}"))
            .collect::<Vec<_>>()
            .join("&");
        let output = run(&command).unwrap();
        assert_eq!(output.lines().count(), 10);
        assert!(output.ends_with("10"));
    }

    #[test]
    fn failing_command_shows_nothing() {
        assert_eq!(run("exit 1"), None);
        assert_eq!(run("nosuchcommand_fehrust_xyz"), None);
    }

    #[test]
    fn slow_command_is_stopped_at_timeout() {
        let started = Instant::now();
        let output = run_info_command("ping -n 30 127.0.0.1", Duration::from_secs(1));
        assert_eq!(output, None);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn quoted_path_with_spaces_and_ampersand_is_one_argument() {
        let output = run(r#"echo "C:\a b&c\d.jpg""#).unwrap();
        assert_eq!(output, r#""C:\a b&c\d.jpg""#);
    }
}
