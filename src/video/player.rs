//! One libmpv instance rendering into a disabled child window of the main window.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::Once;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, MoveWindow, PostMessageW, RegisterClassExW,
    SW_HIDE, SW_SHOWNA, ShowWindow, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_PAINT, WNDCLASSEXW,
    WS_CHILD, WS_DISABLED,
};
use windows::core::{PCWSTR, w};

use super::ffi::{
    MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR, MPV_EVENT_END_FILE, MPV_EVENT_NONE,
    MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_SHUTDOWN, MPV_EVENT_START_FILE, MPV_EVENT_VIDEO_RECONFIG,
    MPV_FORMAT_DOUBLE, MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MpvLib, VideoError, mpv_event,
    mpv_event_end_file, mpv_event_property, mpv_event_start_file, mpv_handle,
};
use super::view::VideoView;
use crate::app::WM_MPV_WAKEUP;

const CHILD_CLASS: PCWSTR = w!("fehrust_mpv_child");

/// `reply_userdata` values for observed properties.
const OBS_TIME_POS: u64 = 1;
const OBS_DURATION: u64 = 2;
const OBS_EOF_REACHED: u64 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum VideoEvent {
    Started { width: u32, height: u32 },
    Time { position: f64, duration: f64 },
    Ended,
    Failed(String),
}

/// Owns the mpv handle, the child window it draws into, and the library.
///
/// Field order matters only for `lib`, which must drop last; `Drop` destroys
/// mpv first and then the child window, while the library is still loaded.
pub struct VideoPlayer {
    handle: *mut mpv_handle,
    child: HWND,
    started: bool,
    files: FileTracker,
    position: Option<f64>,
    duration: f64,
    lib: MpvLib,
}

unsafe extern "C" fn wakeup(d: *mut c_void) {
    // Runs on an mpv thread: only post a message, never call into mpv.
    // SAFETY: `d` is the parent HWND value; PostMessageW is thread-safe.
    unsafe {
        let _ = PostMessageW(Some(HWND(d)), WM_MPV_WAKEUP, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn child_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // mpv draws everything; the child itself paints nothing.
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn register_child_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(child_proc),
            hInstance: hinstance.into(),
            lpszClassName: CHILD_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

/// The path as text for mpv. A name that is not valid Unicode (possible on
/// NTFS) cannot be sent as UTF-8, so its short 8.3 name is used instead
/// when the volume has one; otherwise mpv gets the lossy text and reports
/// that the file cannot be opened.
fn mpv_path(path: &Path) -> String {
    if let Some(text) = path.to_str() {
        return text.to_owned();
    }
    let long = crate::paths::wide(path);
    let short = unsafe {
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let needed = GetShortPathNameW(PCWSTR(long.as_ptr()), None);
        let mut buffer = vec![0u16; needed as usize];
        let written = GetShortPathNameW(PCWSTR(long.as_ptr()), Some(&mut buffer));
        (written > 0 && (written as usize) < buffer.len())
            .then(|| String::from_utf16(&buffer[..written as usize]).ok())
            .flatten()
    };
    short.unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Maps the mpv events that need no player state. `error_text` turns an mpv
/// error code into text (normally `MpvLib::error_text`).
fn map_event(ev: &mpv_event, error_text: &dyn Fn(c_int) -> String) -> Option<VideoEvent> {
    match ev.event_id {
        MPV_EVENT_END_FILE if !ev.data.is_null() => {
            // SAFETY: END_FILE events carry an mpv_event_end_file.
            let end = unsafe { &*(ev.data as *const mpv_event_end_file) };
            match end.reason {
                MPV_END_FILE_REASON_EOF => Some(VideoEvent::Ended),
                MPV_END_FILE_REASON_ERROR => Some(VideoEvent::Failed(error_text(end.error))),
                _ => None,
            }
        }
        // With keep-open=yes mpv pauses at the end instead of sending END_FILE.
        MPV_EVENT_PROPERTY_CHANGE if ev.reply_userdata == OBS_EOF_REACHED && !ev.data.is_null() => {
            // SAFETY: PROPERTY_CHANGE events carry an mpv_event_property.
            let prop = unsafe { &*(ev.data as *const mpv_event_property) };
            if prop.format == MPV_FORMAT_FLAG && !prop.data.is_null() {
                // SAFETY: MPV_FORMAT_FLAG data points to a C int.
                let flag = unsafe { *(prop.data as *const c_int) };
                (flag != 0).then_some(VideoEvent::Ended)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Start or end of a playlist entry, by mpv's `playlist_entry_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileEvent {
    Start(i64),
    End(i64),
}

fn file_event(ev: &mpv_event) -> Option<FileEvent> {
    if ev.data.is_null() {
        return None;
    }
    match ev.event_id {
        // SAFETY: START_FILE carries an mpv_event_start_file.
        MPV_EVENT_START_FILE => Some(FileEvent::Start(unsafe {
            (*(ev.data as *const mpv_event_start_file)).playlist_entry_id
        })),
        // SAFETY: END_FILE carries an mpv_event_end_file.
        MPV_EVENT_END_FILE => Some(FileEvent::End(unsafe {
            (*(ev.data as *const mpv_event_end_file)).playlist_entry_id
        })),
        _ => None,
    }
}

/// Tracks whether mpv may hold a file open, and which file events belong to.
/// END_FILE is sent once the stream is closed; only the END_FILE of the
/// current entry releases it, so a stale END_FILE of a previous file is
/// ignored. `expected` is the playlist entry id of the last `loadfile`; events
/// queued before that entry's START_FILE belong to an earlier file and are
/// dropped, so a late EOF or error of file A cannot act on file B.
#[derive(Debug, Default)]
struct FileTracker {
    /// `loadfile` sent, START_FILE of the expected entry not yet seen.
    pending: bool,
    /// The entry mpv has open (started, not yet ended).
    current: Option<i64>,
    /// Entry id of the last `loadfile`, if mpv reported it.
    expected: Option<i64>,
}

impl FileTracker {
    fn on_loadfile(&mut self, expected: Option<i64>) {
        self.pending = true;
        self.expected = expected;
    }

    fn is_expected(&self, id: i64) -> bool {
        self.expected.is_none_or(|e| e == id)
    }

    fn apply(&mut self, event: FileEvent) {
        match event {
            FileEvent::Start(id) => {
                if self.is_expected(id) {
                    self.pending = false;
                }
                self.current = Some(id);
            }
            FileEvent::End(id) if self.current == Some(id) => self.current = None,
            FileEvent::End(_) => {}
        }
    }

    fn holds_file(&self) -> bool {
        self.pending || self.current.is_some()
    }

    /// Whether non-file events (properties, reconfig) now belong to the
    /// file of the last `loadfile`.
    fn accepts_events(&self) -> bool {
        !self.pending && self.current.is_some_and(|id| self.is_expected(id))
    }

    /// Whether END_FILE of entry `id` belongs to the file of the last
    /// `loadfile` (checked before `apply`).
    fn accepts_end(&self, id: i64) -> bool {
        match self.expected {
            Some(e) => e == id,
            None => self.current == Some(id),
        }
    }
}

/// Properties reset before every `loadfile`: mpv keeps them across files, but
/// each newly shown video must start playing (spec: navigating onto a video
/// starts it), even if the previous one was paused.
const PLAY_RESETS: &[(&str, &str)] = &[("pause", "no")];

impl VideoPlayer {
    pub fn new(lib: MpvLib, parent: HWND) -> Result<Self, VideoError> {
        register_child_class();
        // SAFETY: plain Win32 window creation with a registered class.
        let child = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CHILD_CLASS,
                PCWSTR::null(),
                WS_CHILD | WS_DISABLED,
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        }
        .map_err(|e| VideoError::Mpv(format!("cannot create video window: {e}")))?;

        // mpv_terminate_destroy calls CoUninitialize on this thread once more
        // than mpv initialized COM here. Give it a reference of its own to
        // release, so the UI thread's COM (and every WIC object on it) stays
        // alive after the player is dropped. If mpv ever balances its calls,
        // this leaves one extra reference for the life of the thread, which
        // is harmless.
        // SAFETY: COM is already initialized as MTA on the UI thread by the
        // image loader, so this only adds a reference.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

        // SAFETY: mpv_create has no preconditions.
        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            unsafe {
                let _ = DestroyWindow(child);
            }
            return Err(VideoError::Mpv("mpv_create failed".into()));
        }
        // From here on, Drop cleans up both the handle and the window.
        let player = VideoPlayer {
            handle,
            child,
            started: false,
            files: FileTracker::default(),
            position: None,
            duration: 0.0,
            lib,
        };

        let wid = (child.0 as usize).to_string();
        for (name, value) in [
            ("keep-open", "yes"),
            ("hwdec", "auto-safe"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("osc", "no"),
            ("wid", wid.as_str()),
        ] {
            let (n, v) = (cstr(name), cstr(value));
            // SAFETY: valid handle and NUL-terminated strings.
            let rc = unsafe { (player.lib.set_option_string)(handle, n.as_ptr(), v.as_ptr()) };
            if rc < 0 {
                return Err(VideoError::Mpv(format!(
                    "mpv option {name}: {}",
                    player.lib.error_text(rc)
                )));
            }
        }
        // SAFETY: valid, not yet initialised handle.
        let rc = unsafe { (player.lib.initialize)(handle) };
        if rc < 0 {
            return Err(VideoError::Mpv(player.lib.error_text(rc)));
        }
        for (id, name, format) in [
            (OBS_TIME_POS, "time-pos", MPV_FORMAT_DOUBLE),
            (OBS_DURATION, "duration", MPV_FORMAT_DOUBLE),
            (OBS_EOF_REACHED, "eof-reached", MPV_FORMAT_FLAG),
        ] {
            let n = cstr(name);
            // SAFETY: valid handle and NUL-terminated name.
            unsafe { (player.lib.observe_property)(handle, id, n.as_ptr(), format) };
        }
        // SAFETY: the callback only posts to `parent`; mpv_terminate_destroy
        // (in Drop) guarantees no further calls afterwards.
        unsafe { (player.lib.set_wakeup_callback)(handle, Some(wakeup), parent.0) };
        Ok(player)
    }

    fn command(&self, args: &[&str]) {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: NULL-terminated array of NUL-terminated strings that outlive the call.
        unsafe { (self.lib.command)(self.handle, ptrs.as_mut_ptr()) };
    }

    fn set_property(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: valid handle and NUL-terminated strings.
        unsafe { (self.lib.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
    }

    fn get_int64(&self, name: &str) -> Option<i64> {
        let n = cstr(name);
        let mut out: i64 = 0;
        // SAFETY: MPV_FORMAT_INT64 writes an int64_t to `out`.
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_INT64,
                &mut out as *mut i64 as *mut c_void,
            )
        };
        (rc >= 0).then_some(out)
    }

    pub fn play(&mut self, path: &Path) {
        self.started = false;
        self.position = None;
        self.duration = 0.0;
        unsafe {
            let _ = ShowWindow(self.child, SW_SHOWNA);
        }
        for (name, value) in PLAY_RESETS {
            self.set_property(name, value);
        }
        self.command(&["loadfile", &mpv_path(path)]);
        // loadfile replaces the playlist synchronously, so entry 0 is the new
        // file; its id tags which later events belong to it.
        let expected = self.get_int64("playlist/0/id");
        self.files.on_loadfile(expected);
    }

    pub fn stop(&mut self) {
        self.command(&["stop"]);
        unsafe {
            let _ = ShowWindow(self.child, SW_HIDE);
        }
    }

    /// Stops playback and waits (up to `timeout`) until mpv has closed the
    /// file, so it can be deleted or moved. Events of the stopped file that
    /// arrive meanwhile are discarded. Returns whether the release was seen.
    pub fn stop_and_wait(&mut self, timeout: std::time::Duration) -> bool {
        self.stop();
        self.started = false;
        self.position = None;
        self.duration = 0.0;
        let deadline = std::time::Instant::now() + timeout;
        while self.files.holds_file() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            // SAFETY: valid handle; the event is read before the next call.
            let ev = unsafe { *(self.lib.wait_event)(self.handle, left.as_secs_f64()) };
            if let Some(file_event) = file_event(&ev) {
                self.files.apply(file_event);
            }
        }
        true
    }

    pub fn toggle_pause(&mut self) {
        self.command(&["cycle", "pause"]);
    }

    pub fn seek(&mut self, seconds: f64) {
        self.command(&["seek", &seconds.to_string(), "relative"]);
    }

    pub fn toggle_mute(&mut self) {
        self.command(&["cycle", "mute"]);
    }

    pub fn set_bounds(&self, width: i32, height: i32) {
        unsafe {
            let _ = MoveWindow(self.child, 0, 0, width.max(0), height.max(0), true);
        }
    }

    pub fn apply_view(&self, view: &VideoView) {
        for (name, value) in view.mpv_properties() {
            self.set_property(name, &value);
        }
    }

    /// Shows `ass` as `osd-overlay` id 1 (`ass-events`); empty removes it.
    /// `size` is the window's client size: with it as the overlay's
    /// resolution, ASS sizes and positions are in window pixels.
    pub fn set_overlay(&self, ass: &str, size: (u32, u32)) {
        let format = if ass.is_empty() { "none" } else { "ass-events" };
        let (w, h) = (size.0.max(1).to_string(), size.1.max(1).to_string());
        self.command(&["osd-overlay", "1", format, ass, &w, &h]);
    }

    pub fn is_paused(&self) -> bool {
        let n = cstr("pause");
        let mut flag: c_int = 0;
        // SAFETY: MPV_FORMAT_FLAG writes a C int to `flag`.
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut flag as *mut c_int as *mut c_void,
            )
        };
        rc >= 0 && flag != 0
    }

    pub fn drain_events(&mut self) -> Vec<VideoEvent> {
        let mut out = Vec::new();
        loop {
            // SAFETY: valid handle; the returned event stays valid until the
            // next mpv_wait_event call, and we copy what we need before then.
            let ev = unsafe { *(self.lib.wait_event)(self.handle, 0.0) };
            match ev.event_id {
                MPV_EVENT_NONE | MPV_EVENT_SHUTDOWN => break,
                MPV_EVENT_END_FILE => {
                    let Some(file_event) = file_event(&ev) else {
                        continue;
                    };
                    let FileEvent::End(id) = file_event else {
                        continue;
                    };
                    let accept = self.files.accepts_end(id);
                    self.files.apply(file_event);
                    let lib = &self.lib;
                    if accept && let Some(e) = map_event(&ev, &|code| lib.error_text(code)) {
                        out.push(e);
                    }
                }
                MPV_EVENT_START_FILE => {
                    if let Some(file_event) = file_event(&ev) {
                        self.files.apply(file_event);
                    }
                    if self.files.accepts_events() {
                        // Anything collected so far belonged to an earlier file.
                        out.clear();
                    }
                    self.started = false;
                    self.position = None;
                    self.duration = 0.0;
                }
                // Property changes and reconfigs of an earlier file.
                _ if !self.files.accepts_events() => {}
                MPV_EVENT_VIDEO_RECONFIG if !self.started => {
                    if let (Some(w), Some(h)) =
                        (self.get_int64("dwidth"), self.get_int64("dheight"))
                        && w > 0
                        && h > 0
                    {
                        self.started = true;
                        out.push(VideoEvent::Started {
                            width: w as u32,
                            height: h as u32,
                        });
                    }
                }
                MPV_EVENT_PROPERTY_CHANGE
                    if (ev.reply_userdata == OBS_TIME_POS || ev.reply_userdata == OBS_DURATION)
                        && !ev.data.is_null() =>
                {
                    // SAFETY: PROPERTY_CHANGE events carry an mpv_event_property.
                    let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                    let value = (prop.format == MPV_FORMAT_DOUBLE && !prop.data.is_null())
                        // SAFETY: MPV_FORMAT_DOUBLE data points to a double.
                        .then(|| unsafe { *(prop.data as *const f64) });
                    if ev.reply_userdata == OBS_TIME_POS {
                        self.position = value;
                    } else {
                        self.duration = value.unwrap_or(0.0);
                    }
                    if let Some(position) = self.position {
                        out.push(VideoEvent::Time {
                            position,
                            duration: self.duration,
                        });
                    }
                }
                _ => {
                    let lib = &self.lib;
                    if let Some(e) = map_event(&ev, &|code| lib.error_text(code)) {
                        out.push(e);
                    }
                }
            }
        }
        out
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and destroyed exactly once, before the
        // window it renders into and before `lib` (a later field) unloads.
        unsafe {
            (self.lib.terminate_destroy)(self.handle);
            let _ = DestroyWindow(self.child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WS_OVERLAPPEDWINDOW,
    };

    fn end_file_event(end: &mut mpv_event_end_file) -> mpv_event {
        mpv_event {
            event_id: MPV_EVENT_END_FILE,
            error: 0,
            reply_userdata: 0,
            data: end as *mut _ as *mut c_void,
        }
    }

    fn end_file(reason: c_int, error: c_int) -> mpv_event_end_file {
        mpv_event_end_file {
            reason,
            error,
            playlist_entry_id: 1,
            playlist_insert_id: 0,
            playlist_insert_num_entries: 0,
        }
    }

    fn err_text(code: c_int) -> String {
        format!("error {code}")
    }

    #[test]
    fn map_event_end_file_reasons() {
        let mut eof = end_file(MPV_END_FILE_REASON_EOF, 0);
        assert_eq!(
            map_event(&end_file_event(&mut eof), &err_text),
            Some(VideoEvent::Ended)
        );
        let mut err = end_file(MPV_END_FILE_REASON_ERROR, -17);
        assert_eq!(
            map_event(&end_file_event(&mut err), &err_text),
            Some(VideoEvent::Failed("error -17".into()))
        );
        let mut stop = end_file(super::super::ffi::MPV_END_FILE_REASON_STOP, 0);
        assert_eq!(map_event(&end_file_event(&mut stop), &err_text), None);
    }

    /// Feeds events to a tracker the way `stop_and_wait` does and returns
    /// how many were consumed before the file counted as released.
    fn consumed_until_released(t: &mut FileTracker, events: &[FileEvent]) -> Option<usize> {
        if !t.holds_file() {
            return Some(0);
        }
        for (i, e) in events.iter().enumerate() {
            t.apply(*e);
            if !t.holds_file() {
                return Some(i + 1);
            }
        }
        None
    }

    #[test]
    fn stale_end_file_of_previous_file_keeps_new_file_loaded() {
        let mut t = FileTracker::default();
        t.on_loadfile(None);
        t.apply(FileEvent::Start(1));
        t.on_loadfile(None); // switch A -> B
        t.apply(FileEvent::Start(2));
        t.apply(FileEvent::End(1));
        assert!(t.holds_file());
    }

    #[test]
    fn end_of_previous_file_before_start_keeps_pending() {
        let mut t = FileTracker::default();
        t.on_loadfile(None);
        t.apply(FileEvent::Start(1));
        t.on_loadfile(None);
        t.apply(FileEvent::End(1));
        assert!(t.holds_file());
    }

    #[test]
    fn wait_ignores_stale_end_file_and_returns_on_current() {
        let mut t = FileTracker::default();
        t.on_loadfile(None);
        t.apply(FileEvent::Start(1));
        t.on_loadfile(None);
        let queued = [
            FileEvent::End(1),
            FileEvent::Start(2),
            FileEvent::End(1),
            FileEvent::End(2),
        ];
        assert_eq!(consumed_until_released(&mut t, &queued), Some(4));
    }

    #[test]
    fn wait_returns_at_once_when_nothing_is_loaded() {
        let mut t = FileTracker::default();
        assert_eq!(consumed_until_released(&mut t, &[]), Some(0));
        t.on_loadfile(None);
        t.apply(FileEvent::Start(1));
        t.apply(FileEvent::End(1)); // ended (EOF/error) earlier
        assert_eq!(consumed_until_released(&mut t, &[]), Some(0));
    }

    #[test]
    fn events_before_start_of_new_file_are_dropped() {
        let mut t = FileTracker::default();
        t.on_loadfile(Some(1));
        t.apply(FileEvent::Start(1));
        assert!(t.accepts_events());
        t.on_loadfile(Some(2)); // switch A -> B
        // A's queued eof-reached / time-pos: not B's.
        assert!(!t.accepts_events());
        // A's late END_FILE (EOF or error) is not B's either.
        assert!(!t.accepts_end(1));
        t.apply(FileEvent::End(1));
        assert!(!t.accepts_events());
        t.apply(FileEvent::Start(2));
        assert!(t.accepts_events());
        assert!(t.accepts_end(2));
        assert!(!t.accepts_end(1));
    }

    #[test]
    fn start_of_previous_file_after_switch_is_not_current() {
        let mut t = FileTracker::default();
        t.on_loadfile(Some(1));
        t.on_loadfile(Some(2)); // A replaced before it started
        t.apply(FileEvent::Start(1));
        assert!(!t.accepts_events());
        assert!(t.holds_file());
        t.apply(FileEvent::End(1));
        t.apply(FileEvent::Start(2));
        assert!(t.accepts_events());
    }

    #[test]
    fn unknown_entry_id_falls_back_to_current_file() {
        let mut t = FileTracker::default();
        t.on_loadfile(None);
        assert!(!t.accepts_events());
        t.apply(FileEvent::Start(5));
        assert!(t.accepts_events());
        assert!(t.accepts_end(5));
        assert!(!t.accepts_end(4));
    }

    #[test]
    fn play_resets_pause() {
        assert!(PLAY_RESETS.contains(&("pause", "no")));
    }

    #[test]
    fn map_event_eof_reached_flag() {
        let name = cstr("eof-reached");
        let mut flag: c_int = 1; // written through prop.data below
        let mut prop = mpv_event_property {
            name: name.as_ptr(),
            format: MPV_FORMAT_FLAG,
            data: &mut flag as *mut c_int as *mut c_void,
        };
        let ev = mpv_event {
            event_id: MPV_EVENT_PROPERTY_CHANGE,
            error: 0,
            reply_userdata: OBS_EOF_REACHED,
            data: &mut prop as *mut _ as *mut c_void,
        };
        assert_eq!(map_event(&ev, &err_text), Some(VideoEvent::Ended));
        // SAFETY: prop.data points to `flag`.
        unsafe { *(prop.data as *mut c_int) = 0 };
        let ev2 = mpv_event {
            data: &mut prop as *mut _ as *mut c_void,
            ..ev
        };
        assert_eq!(map_event(&ev2, &err_text), None);
    }

    fn mpv_dir() -> PathBuf {
        PathBuf::from(std::env::var("FEHRUST_MPV_DIR").expect("set FEHRUST_MPV_DIR"))
    }

    fn hidden_window() -> HWND {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                PCWSTR::null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .expect("create test window")
        }
    }

    fn run_until(
        player: &mut VideoPlayer,
        done: impl Fn(&[VideoEvent]) -> bool,
    ) -> Vec<VideoEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = Vec::new();
        while Instant::now() < deadline && !done(&events) {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            events.extend(player.drain_events());
            std::thread::sleep(Duration::from_millis(10));
        }
        events
    }

    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn plays_fixture_to_end() {
        let parent = hidden_window();
        let lib = MpvLib::load_from(&mpv_dir()).expect("load libmpv");
        let mut player = VideoPlayer::new(lib, parent).expect("create player");
        player.set_bounds(320, 240);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.mp4");
        player.play(&fixture);
        let events = run_until(&mut player, |e| e.contains(&VideoEvent::Ended));
        let started = events
            .iter()
            .position(|e| matches!(e, VideoEvent::Started { .. }))
            .unwrap_or_else(|| panic!("no Started in {events:?}"));
        let ended = events
            .iter()
            .position(|e| *e == VideoEvent::Ended)
            .unwrap_or_else(|| panic!("no Ended in {events:?}"));
        assert!(started < ended, "{events:?}");
        drop(player);
        unsafe {
            let _ = DestroyWindow(parent);
        }
    }

    /// mpv_terminate_destroy calls CoUninitialize on the calling thread once
    /// more than mpv initialized it. On the UI thread that ends the COM
    /// initialization the image loader made, and releasing WIC objects
    /// afterwards crashes fehrust on exit.
    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn dropping_player_keeps_com_initialized() {
        use windows::Win32::Foundation::S_FALSE;
        use windows::Win32::System::Com::CoUninitialize;
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .expect("init COM")
        };
        let parent = hidden_window();
        let lib = MpvLib::load_from(&mpv_dir()).expect("load libmpv");
        let mut player = VideoPlayer::new(lib, parent).expect("create player");
        player.set_bounds(320, 240);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.mp4");
        player.play(&fixture);
        run_until(&mut player, |e| {
            e.iter().any(|e| matches!(e, VideoEvent::Started { .. }))
        });
        drop(player);
        // S_FALSE: COM was still initialized on this thread.
        let probe = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        unsafe {
            CoUninitialize();
            CoUninitialize();
            let _ = DestroyWindow(parent);
        }
        assert_eq!(
            probe, S_FALSE,
            "mpv shutdown uninitialized COM on this thread"
        );
    }

    fn copy_fixture(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.mp4"),
            &path,
        )
        .unwrap();
        path
    }

    fn started(events: &[VideoEvent]) -> bool {
        events
            .iter()
            .any(|e| matches!(e, VideoEvent::Started { .. }))
    }

    /// Delete and move stop playback with stop_and_wait first; afterwards
    /// Windows must let the file be renamed and deleted. (This libmpv build
    /// opens files with delete sharing, so renaming works even mid-playback;
    /// the test pins the outcome, not the need for the wait.)
    fn assert_released_after_stop(wait_for_end: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = copy_fixture(dir.path(), "clip.mp4");
        let parent = hidden_window();
        let lib = MpvLib::load_from(&mpv_dir()).expect("load libmpv");
        let mut player = VideoPlayer::new(lib, parent).expect("create player");
        player.set_bounds(320, 240);
        player.play(&path);
        if wait_for_end {
            // keep-open holds the file while paused on the last frame.
            let events = run_until(&mut player, |e| e.contains(&VideoEvent::Ended));
            assert!(events.contains(&VideoEvent::Ended), "{events:?}");
        } else {
            let events = run_until(&mut player, started);
            assert!(started(&events), "{events:?}");
        }
        assert!(
            player.stop_and_wait(Duration::from_secs(5)),
            "mpv kept the file"
        );
        let moved = dir.path().join("moved.mp4");
        std::fs::rename(&path, &moved).expect("rename after stop_and_wait");
        std::fs::remove_file(&moved).expect("delete after stop_and_wait");
        drop(player);
        unsafe {
            let _ = DestroyWindow(parent);
        }
    }

    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn stop_and_wait_releases_playing_file() {
        assert_released_after_stop(false);
    }

    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn stop_and_wait_releases_file_held_at_end() {
        assert_released_after_stop(true);
    }

    /// Going from one video to the next plays the second and lets go of the
    /// first, so it can be deleted while the second plays.
    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn switching_videos_plays_next_and_releases_previous() {
        let dir = tempfile::tempdir().unwrap();
        let first = copy_fixture(dir.path(), "a.mp4");
        let second = copy_fixture(dir.path(), "b.mp4");
        let parent = hidden_window();
        let lib = MpvLib::load_from(&mpv_dir()).expect("load libmpv");
        let mut player = VideoPlayer::new(lib, parent).expect("create player");
        player.set_bounds(320, 240);
        player.play(&first);
        let events = run_until(&mut player, started);
        assert!(started(&events), "{events:?}");
        player.play(&second);
        let events = run_until(&mut player, |e| e.contains(&VideoEvent::Ended));
        assert!(started(&events), "second video never started: {events:?}");
        assert!(events.contains(&VideoEvent::Ended), "{events:?}");
        assert!(
            !events.iter().any(|e| matches!(e, VideoEvent::Failed(_))),
            "{events:?}"
        );
        std::fs::remove_file(&first).expect("first video still held after switching");
        assert!(player.stop_and_wait(Duration::from_secs(5)));
        drop(player);
        unsafe {
            let _ = DestroyWindow(parent);
        }
    }

    #[test]
    #[ignore = "needs libmpv-2.dll"]
    fn corrupt_file_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt.mp4");
        let bytes: Vec<u8> = (0..4096u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        std::fs::write(&path, bytes).unwrap();
        let parent = hidden_window();
        let lib = MpvLib::load_from(&mpv_dir()).expect("load libmpv");
        let mut player = VideoPlayer::new(lib, parent).expect("create player");
        player.play(&path);
        let events = run_until(&mut player, |e| {
            e.iter().any(|e| matches!(e, VideoEvent::Failed(_)))
        });
        assert!(
            events.iter().any(|e| matches!(e, VideoEvent::Failed(_))),
            "{events:?}"
        );
        drop(player);
        unsafe {
            let _ = DestroyWindow(parent);
        }
    }
}
