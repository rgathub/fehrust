//! Hand-written, runtime-loaded bindings to the libmpv client API (client.h).
//!
//! `libmpv-2.dll` is loaded with `LoadLibraryExW` from a given directory so
//! fehrust has no link-time dependency on mpv.
// The full client.h constant/function table is kept even where unused.
#![allow(non_camel_case_types, dead_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fmt;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR};

pub const MPV_DLL_NAME: &str = "libmpv-2.dll";
pub const MISSING_LIBRARY_MESSAGE: &str = "Video playback needs libmpv-2.dll next to fehrust.exe";

/// Opaque `mpv_handle`.
#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

// mpv_format
pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

// mpv_event_id
pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

// mpv_end_file_reason
pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct mpv_event_start_file {
    pub playlist_entry_id: i64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

pub type WakeupCallback = unsafe extern "C" fn(d: *mut c_void);

pub type MpvCreate = unsafe extern "C" fn() -> *mut mpv_handle;
pub type MpvInitialize = unsafe extern "C" fn(ctx: *mut mpv_handle) -> c_int;
pub type MpvSetOptionString =
    unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
pub type MpvCommand = unsafe extern "C" fn(ctx: *mut mpv_handle, args: *mut *const c_char) -> c_int;
pub type MpvSetPropertyString =
    unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
pub type MpvGetProperty = unsafe extern "C" fn(
    ctx: *mut mpv_handle,
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
) -> c_int;
pub type MpvObserveProperty = unsafe extern "C" fn(
    ctx: *mut mpv_handle,
    reply_userdata: u64,
    name: *const c_char,
    format: c_int,
) -> c_int;
pub type MpvWaitEvent = unsafe extern "C" fn(ctx: *mut mpv_handle, timeout: f64) -> *mut mpv_event;
pub type MpvSetWakeupCallback =
    unsafe extern "C" fn(ctx: *mut mpv_handle, cb: Option<WakeupCallback>, d: *mut c_void);
pub type MpvTerminateDestroy = unsafe extern "C" fn(ctx: *mut mpv_handle);
pub type MpvErrorString = unsafe extern "C" fn(error: c_int) -> *const c_char;
pub type MpvFree = unsafe extern "C" fn(data: *mut c_void);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoError {
    MissingLibrary,
    Mpv(String),
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VideoError::MissingLibrary => f.write_str(MISSING_LIBRARY_MESSAGE),
            VideoError::Mpv(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for VideoError {}

/// A loaded `libmpv-2.dll` and its entry points. The DLL is freed on drop,
/// so the function pointers must not outlive this value.
///
/// Deliberately `!Send`/`!Sync` (via the raw `HMODULE` pointer): it is owned
/// by the UI thread and there is no need to move it elsewhere.
pub struct MpvLib {
    module: HMODULE,
    pub create: MpvCreate,
    pub initialize: MpvInitialize,
    pub set_option_string: MpvSetOptionString,
    pub command: MpvCommand,
    pub set_property_string: MpvSetPropertyString,
    pub get_property: MpvGetProperty,
    pub observe_property: MpvObserveProperty,
    pub wait_event: MpvWaitEvent,
    pub set_wakeup_callback: MpvSetWakeupCallback,
    pub terminate_destroy: MpvTerminateDestroy,
    pub error_string: MpvErrorString,
    pub free: MpvFree,
}

impl MpvLib {
    /// Loads `libmpv-2.dll` from the directory containing the running exe.
    pub fn load() -> Result<MpvLib, VideoError> {
        let exe = std::env::current_exe().map_err(|_| VideoError::MissingLibrary)?;
        let dir = exe.parent().ok_or(VideoError::MissingLibrary)?;
        Self::load_from(dir)
    }

    /// Loads `libmpv-2.dll` from `dir`.
    pub fn load_from(dir: &Path) -> Result<MpvLib, VideoError> {
        let path = dir.join(MPV_DLL_NAME);
        if !path.is_file() {
            return Err(VideoError::MissingLibrary);
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call.
        let module =
            unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map_err(|_| VideoError::MissingLibrary)?;

        // Guard frees the module if resolving a symbol fails.
        struct Guard(HMODULE);
        impl Drop for Guard {
            fn drop(&mut self) {
                // SAFETY: the module was loaded by LoadLibraryExW above.
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
        let guard = Guard(module);

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: the name is NUL-terminated; the transmuted type
                // matches the C prototype in libmpv's client.h.
                unsafe {
                    let p = GetProcAddress(guard.0, PCSTR(concat!($name, "\0").as_ptr()))
                        .ok_or_else(|| VideoError::Mpv(format!("libmpv is missing {}", $name)))?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                }
            }};
        }

        let lib = MpvLib {
            module,
            create: sym!("mpv_create", MpvCreate),
            initialize: sym!("mpv_initialize", MpvInitialize),
            set_option_string: sym!("mpv_set_option_string", MpvSetOptionString),
            command: sym!("mpv_command", MpvCommand),
            set_property_string: sym!("mpv_set_property_string", MpvSetPropertyString),
            get_property: sym!("mpv_get_property", MpvGetProperty),
            observe_property: sym!("mpv_observe_property", MpvObserveProperty),
            wait_event: sym!("mpv_wait_event", MpvWaitEvent),
            set_wakeup_callback: sym!("mpv_set_wakeup_callback", MpvSetWakeupCallback),
            terminate_destroy: sym!("mpv_terminate_destroy", MpvTerminateDestroy),
            error_string: sym!("mpv_error_string", MpvErrorString),
            free: sym!("mpv_free", MpvFree),
        };
        std::mem::forget(guard);
        Ok(lib)
    }

    /// Text for an mpv error code, via `mpv_error_string`.
    pub fn error_text(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string returns a static NUL-terminated string.
        let p = unsafe { (self.error_string)(code) };
        if p.is_null() {
            return format!("mpv error {code}");
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

impl Drop for MpvLib {
    fn drop(&mut self) {
        // SAFETY: `module` was loaded by LoadLibraryExW and is freed once.
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn struct_layouts_match_client_h_on_64_bit() {
        assert_eq!(size_of::<mpv_event>(), 24);
        assert_eq!(offset_of!(mpv_event, reply_userdata), 8);
        assert_eq!(offset_of!(mpv_event, data), 16);
        assert_eq!(offset_of!(mpv_event_property, format), 8);
        assert_eq!(offset_of!(mpv_event_property, data), 16);
        assert_eq!(offset_of!(mpv_event_end_file, playlist_entry_id), 8);
        assert_eq!(
            offset_of!(mpv_event_end_file, playlist_insert_num_entries),
            24
        );
        assert_eq!(size_of::<mpv_event_end_file>(), 32);
    }

    #[test]
    fn mpv_error_display_is_message() {
        let e = VideoError::Mpv("libmpv is missing mpv_free".into());
        assert_eq!(e.to_string(), "libmpv is missing mpv_free");
    }
}
