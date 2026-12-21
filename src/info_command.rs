//! Runs the user's `--info` command and captures what it prints.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A command still running after this long is killed and shows nothing.
pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// At most this many lines of output are shown.
const MAX_LINES: usize = 10;

/// Read at most this much of the command's output.
const MAX_OUTPUT_BYTES: u64 = 64 * 1024;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

/// Runs `command_line` through `cmd` and returns the first lines it printed
/// to stdout, or `None` when it could not start, timed out, was cancelled or
/// printed nothing. `cancelled` is polled while the command runs.
pub fn run_info_command(
    command_line: &str,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    // Hand the line to cmd as written: Rust's usual quoting escapes `"` in a
    // way cmd does not understand, which would break quoted paths (%F).
    let mut child = Command::new(cmd_path())
        .raw_arg(format!("/D /S /C \"{command_line}\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    // Anything the command starts (e.g. `ping` under cmd) must stop with it.
    let job = ProcessJob::for_child(&child);

    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        // Ten lines never need more; don't buffer a huge output.
        let mut bytes = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT_BYTES).read_to_end(&mut bytes);
        bytes
    });

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            // Output closed or capped: nothing more to show, stop it below.
            Ok(None) if reader.is_finished() => break,
            Ok(None) if started.elapsed() < timeout && !cancelled() => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                drop(job);
                let _ = child.kill();
                let _ = child.wait();
                // A grandchild may still hold the pipe open; don't wait for it.
                return None;
            }
        }
    }

    // Stop anything the command left running: it may hold stdout open, and
    // the reader would then never see the end of the output.
    drop(job);
    let bytes = reader.join().ok()?;
    first_lines(&decode_output(&bytes))
}

/// The system's cmd.exe, so a cmd.exe next to fehrust.exe is never used.
fn cmd_path() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    std::path::Path::new(&root).join("System32").join("cmd.exe")
}

/// cmd's built-ins write in the console (OEM) code page, not UTF-8; programs
/// that print UTF-8 are kept as they are.
fn decode_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => return text.to_string(),
        // Valid UTF-8 cut mid-character by the output cap: keep the whole part.
        Err(error) if error.error_len().is_none() => {
            return String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned();
        }
        Err(_) => {}
    }
    unsafe {
        let len = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if len <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; len as usize];
        MultiByteToWideChar(
            CP_OEMCP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        );
        String::from_utf16_lossy(&wide)
    }
}

/// A job object that kills every process in it when dropped.
struct ProcessJob(Option<HANDLE>);

impl ProcessJob {
    fn for_child(child: &std::process::Child) -> Self {
        unsafe {
            let Ok(job) = CreateJobObjectW(None, None) else {
                return Self(None);
            };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&limits) as u32,
            )
            .is_ok();
            let process = HANDLE(child.as_raw_handle());
            if configured && AssignProcessToJobObject(job, process).is_ok() {
                Self(Some(job))
            } else {
                let _ = CloseHandle(job);
                Self(None)
            }
        }
    }
}

impl Drop for ProcessJob {
    fn drop(&mut self) {
        if let Some(job) = self.0.take() {
            unsafe {
                let _ = TerminateJobObject(job, 1);
                let _ = CloseHandle(job);
            }
        }
    }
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
        run_info_command(command, INFO_TIMEOUT, &|| false)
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

    /// Runs for about a minute unless something stops it.
    const SLOW: &str = "ping -n 60 127.0.0.1 >nul";
    /// The bound the timing tests check against. Far above what a correct
    /// run takes on a busy CI machine, and far below a run nothing stopped,
    /// so load can neither fail nor fake a pass.
    const STOPPED_EARLY: Duration = Duration::from_secs(20);

    #[test]
    fn slow_command_is_stopped_at_timeout() {
        let started = Instant::now();
        let output = run_info_command(SLOW, Duration::from_secs(1), &|| false);
        assert_eq!(output, None);
        assert!(started.elapsed() < STOPPED_EARLY);
    }

    #[test]
    fn timeout_also_stops_processes_the_command_started() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker.txt");
        // A background cmd writes the marker after ~2 s unless it is killed.
        let command = format!(
            r#"start /b cmd /c "ping -n 3 127.0.0.1 >nul & echo late > "{}"" & ping -n 30 127.0.0.1 >nul"#,
            marker.display()
        );
        assert_eq!(
            run_info_command(&command, Duration::from_millis(500), &|| false),
            None
        );
        std::thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "background process outlived the timeout");
    }

    #[test]
    fn background_process_holding_output_does_not_block() {
        let started = Instant::now();
        // The silent ping still inherits the output pipe and keeps it open.
        let output = run_info_command(
            &format!("start /b {SLOW} & echo done"),
            Duration::from_secs(60),
            &|| false,
        );
        assert_eq!(output.as_deref(), Some("done"));
        assert!(started.elapsed() < STOPPED_EARLY);
    }

    #[test]
    fn cancelled_command_stops_early() {
        let started = Instant::now();
        // The timeout is far away, so only the cancel check can end it early.
        let output = run_info_command(SLOW, Duration::from_secs(60), &|| true);
        assert_eq!(output, None);
        assert!(started.elapsed() < STOPPED_EARLY);
    }

    #[test]
    fn non_ascii_file_names_survive() {
        let output = run("echo café").unwrap();
        assert_eq!(output, "café");
    }

    #[test]
    fn output_is_shown_even_if_the_command_then_fails() {
        assert_eq!(run("echo x & exit 1").as_deref(), Some("x"));
    }

    #[test]
    fn huge_output_is_not_buffered() {
        // Prints far more than the cap; only the first lines are kept, and
        // the command is stopped once the reader stops.
        let started = Instant::now();
        let output = run_info_command(
            "for /l %i in (1,1,10000000) do @echo line %i",
            Duration::from_secs(60),
            &|| false,
        )
        .unwrap();
        assert_eq!(output.lines().count(), 10);
        assert!(started.elapsed() < STOPPED_EARLY);
    }

    #[test]
    fn utf8_cut_by_the_cap_keeps_its_characters() {
        // "café é" with the last character's second byte cut off.
        let bytes = "café é".as_bytes();
        assert_eq!(decode_output(&bytes[..bytes.len() - 1]), "café ");
    }

    #[test]
    fn quoted_path_with_spaces_and_ampersand_is_one_argument() {
        let output = run(r#"echo "C:\a b&c\d.jpg""#).unwrap();
        assert_eq!(output, r#""C:\a b&c\d.jpg""#);
    }

    fn hostile_file() -> crate::filelist::FehFile {
        crate::filelist::FehFile::new(std::path::PathBuf::from(
            r"C:\x\a&echo INJECTED&b %PATH% (1).jpg",
        ))
    }

    fn expand(template: &str) -> String {
        crate::format::expand_command(
            template,
            Some(&hostile_file()),
            0,
            1,
            1.0,
            None,
            None,
            false,
        )
    }

    #[test]
    fn file_name_cannot_inject_commands_or_expand_variables() {
        for template in [
            "echo %f",
            "echo %n",
            "echo %F",
            "echo \"%f\"",
            "echo \"%n\"",
        ] {
            let output = run(&expand(template)).unwrap();
            assert_eq!(output.lines().count(), 1, "{template}: {output}");
            assert!(output.contains("&echo INJECTED&"), "{template}: {output}");
            assert!(output.contains("PATH"), "{template}: {output}");
            assert!(!output.contains("System32"), "{template}: {output}");
        }
    }
}
