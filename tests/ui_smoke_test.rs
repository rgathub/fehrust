#![cfg(windows)]
#![allow(unexpected_cfgs)]

use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, IsWindowVisible,
    SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetWindowPos, WM_CLOSE,
};
use windows::core::BOOL;

const WINDOW_CLASS: &str = "FehRustWindow";

/// The fehrust window of process `pid`. Other fehrust windows (one the
/// developer has open, another test's) are ignored.
fn find_main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner != search.pid {
            return BOOL(1);
        }
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
        if String::from_utf16_lossy(&class[..len]) == WINDOW_CLASS {
            search.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut search = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

/// Whether this process can show windows. Only the window station named
/// `WinSta0` is interactive; services and SSH sessions get another one.
/// (Whether Explorer runs doesn't matter: windows show without it.)
fn has_interactive_desktop() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
    };
    let Ok(station) = (unsafe { GetProcessWindowStation() }) else {
        return false;
    };
    let mut name = [0u16; 64];
    let mut needed = 0;
    let read = unsafe {
        GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(station.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            std::mem::size_of_val(&name) as u32,
            Some(&mut needed),
        )
    };
    if read.is_err() {
        return false;
    }
    let len = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case("WinSta0")
}

fn stop_process(child: &mut Child, hwnd: Option<HWND>) {
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if child.try_wait().unwrap().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
#[cfg_attr(coverage, ignore)]
fn opens_window_resizes_and_exits_cleanly() {
    if !has_interactive_desktop() {
        // CI sets this so that a runner without a desktop fails loudly
        // instead of skipping the only test that opens a window.
        assert!(
            std::env::var_os("FEHRUST_REQUIRE_UI_TEST").is_none(),
            "FEHRUST_REQUIRE_UI_TEST is set but there is no interactive desktop"
        );
        eprintln!("skipped: no interactive desktop (service or SSH session)");
        return;
    }
    let fixture = std::fs::canonicalize("tests/fixtures/test_1x1.png").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fehrust"))
        .arg("--geometry")
        .arg("320x240")
        .arg(fixture)
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let hwnd = loop {
        if let Some(hwnd) = find_main_window(child.id()) {
            break hwnd;
        }
        if child.try_wait().unwrap().is_some() {
            panic!("fehrust exited before creating its window");
        }
        if Instant::now() >= deadline {
            stop_process(&mut child, None);
            panic!("timed out waiting for the fehrust window");
        }
        thread::sleep(Duration::from_millis(50));
    };

    assert!(unsafe { IsWindowVisible(hwnd).as_bool() });

    let mut before = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut before).unwrap();
        SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            420,
            300,
            SWP_NOMOVE | SWP_NOZORDER,
        )
        .unwrap();
    }

    let mut after = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut after).unwrap();
    }
    assert!(after.right - after.left >= 400);
    assert!(after.bottom - after.top >= 280);
    assert!(before.right > before.left);
    assert!(before.bottom > before.top);

    stop_process(&mut child, Some(hwnd));
    assert_eq!(child.try_wait().unwrap().unwrap().code(), Some(0));
}
