use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

/// Custom message posted when directory contents change.
pub const WM_FILE_CHANGED: u32 = WM_USER + 1;

pub struct WatcherHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WatcherHandle {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Start a background thread that watches `dir` for file changes.
pub fn start_watcher(dir: PathBuf, hwnd: HWND) -> WatcherHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let hwnd_raw = hwnd.0 as isize;
    let thread = thread::spawn(move || {
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            watcher_loop(dir, hwnd, thread_stop);
        }
    });
    WatcherHandle {
        stop,
        thread: Some(thread),
    }
}

unsafe fn watcher_loop(dir: PathBuf, hwnd: HWND, stop: Arc<AtomicBool>) {
    let dir_wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let handle = unsafe {
        FindFirstChangeNotificationW(
            PCWSTR(dir_wide.as_ptr()),
            false,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE,
        )
    };

    let handle = match handle {
        Ok(h) => h,
        Err(e) => {
            eprintln!("fehrust: failed to watch directory {:?}: {}", dir, e);
            return;
        }
    };

    let mut last_notification = Instant::now() - Duration::from_secs(1);
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let result = unsafe { WaitForSingleObject(handle, 250) };
        if result == WAIT_OBJECT_0 {
            let now = Instant::now();
            if now.duration_since(last_notification) >= Duration::from_millis(200) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_FILE_CHANGED, WPARAM(0), LPARAM(0));
                }
                last_notification = now;
            }

            if unsafe { FindNextChangeNotification(handle) }.is_err() {
                break;
            }
        } else if result != WAIT_TIMEOUT {
            break;
        }
    }

    unsafe {
        let _ = FindCloseChangeNotification(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message-only window owned by this test's thread, so the watcher's
    /// messages land in this thread's queue.
    struct Receiver(HWND);

    impl Receiver {
        fn new() -> Self {
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    windows::core::w!("STATIC"),
                    None,
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            Self(hwnd)
        }

        /// How many change messages arrive within `wait`.
        fn changes_within(&self, wait: Duration) -> usize {
            let deadline = Instant::now() + wait;
            let mut count = 0;
            while Instant::now() < deadline {
                let mut msg = MSG::default();
                while unsafe {
                    PeekMessageW(
                        &mut msg,
                        Some(self.0),
                        WM_FILE_CHANGED,
                        WM_FILE_CHANGED,
                        PM_REMOVE,
                    )
                }
                .as_bool()
                {
                    count += 1;
                }
                thread::sleep(Duration::from_millis(20));
            }
            count
        }
    }

    impl Drop for Receiver {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn reports_new_and_changed_files() {
        let dir = tempfile::tempdir().unwrap();
        let receiver = Receiver::new();
        let watcher = start_watcher(dir.path().to_path_buf(), receiver.0);
        // Let the watcher register before the first change.
        thread::sleep(Duration::from_millis(300));
        assert_eq!(receiver.changes_within(Duration::from_millis(300)), 0);

        let file = dir.path().join("new.jpg");
        std::fs::write(&file, b"x").unwrap();
        assert!(
            receiver.changes_within(Duration::from_secs(3)) >= 1,
            "no message for a new file"
        );

        std::fs::remove_file(&file).unwrap();
        assert!(
            receiver.changes_within(Duration::from_secs(3)) >= 1,
            "no message for a removal"
        );
        watcher.stop();
    }

    #[test]
    fn a_burst_of_changes_is_reported_a_few_times_not_per_change() {
        let dir = tempfile::tempdir().unwrap();
        let receiver = Receiver::new();
        let watcher = start_watcher(dir.path().to_path_buf(), receiver.0);
        thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        for i in 0..200 {
            std::fs::write(dir.path().join(format!("{i}.jpg")), b"x").unwrap();
        }
        let count = receiver.changes_within(Duration::from_secs(1));
        let elapsed = started.elapsed();
        assert!(count >= 1);
        // At most one message per 200 ms of the whole time watched.
        let allowed = (elapsed.as_millis() / 200) as usize + 1;
        assert!(
            count <= allowed,
            "{count} messages for 200 writes in {elapsed:?}"
        );
        watcher.stop();
    }

    #[test]
    fn a_missing_folder_ends_the_watcher_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let watcher = start_watcher(dir.path().join("missing"), HWND::default());
        watcher.stop();
    }

    #[test]
    fn watcher_can_be_stopped_without_leaking() {
        let dir = tempfile::tempdir().unwrap();
        let watcher = start_watcher(dir.path().to_path_buf(), HWND::default());
        watcher.stop();
    }
}
