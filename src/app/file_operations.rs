use super::*;

impl AppState {
    pub fn remove_current_from_list(&mut self, hwnd: HWND) {
        if let Some(file) = self.filelist.current() {
            self.removed_from_list.insert(file.path.clone());
        }
        if !self.filelist.remove_current() {
            // List is empty, quit
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
        self.load_current_image();
        self.reset_slideshow_timer(hwnd);
        window::invalidate(hwnd);
    }

    pub fn delete_current_from_disk(&mut self, hwnd: HWND) {
        let Some(path) = self.filelist.current().map(|file| file.path.clone()) else {
            return;
        };

        // mpv holds the file open; release it before recycling or moving.
        self.release_video_file();
        self.current_image = None;
        self.renderer.clear_bitmap();

        self.metrics
            .trace("delete", format_args!("path={}", path.display()));
        match recycle_file(&path, hwnd) {
            Ok(()) => {
                eprintln!("Deleted: {}", path.display());
                // Windows may have shown a prompt, during which the slideshow
                // can move on, so the deleted file may no longer be current.
                if !self.filelist.remove_path(&path) {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return;
                }
                self.load_current_image();
                self.reset_slideshow_timer(hwnd);
                window::invalidate(hwnd);
            }
            Err(e) => {
                let message = format!("Failed to delete {}: {e}", path.display());
                eprintln!("{message}");
                self.load_current_image();
                self.status_message = Some(message);
                window::invalidate(hwnd);
            }
        }
    }

    /// Copy the current file next to itself as `<name>_copy.<ext>`.
    pub fn save_copy(&self) {
        let Some(path) = self.filelist.current().map(|file| &file.path) else {
            return;
        };
        match save_copy_of(path) {
            Ok(target) => eprintln!("Saved: {}", target.display()),
            Err(e) => eprintln!("Save failed: {e}"),
        }
    }

    pub fn move_current_to_directory(&mut self, hwnd: HWND) {
        let Some(destination) = self.options.move_to.as_deref() else {
            eprintln!("Move failed: specify a destination with --move DIRECTORY");
            return;
        };
        let destination = Path::new(destination);
        if let Err(e) = std::fs::create_dir_all(destination) {
            eprintln!(
                "Move failed: could not create destination directory {}: {e}",
                destination.display()
            );
            return;
        }

        let Some(path) = self.filelist.current().map(|file| file.path.clone()) else {
            return;
        };
        let Some(file_name) = path.file_name() else {
            eprintln!("Move failed: current image has no file name");
            return;
        };
        let target = destination.join(file_name);
        if same_location(&target, &path) {
            eprintln!("Move skipped: destination is the current image directory");
            return;
        }

        // mpv holds the file open; release it before recycling or moving.
        self.release_video_file();
        self.current_image = None;
        self.renderer.clear_bitmap();

        match move_file(&path, &target) {
            Ok(()) => {
                eprintln!("Moved {} to {}", path.display(), target.display());
                if !self.filelist.remove_current() {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return;
                }
                self.load_current_image();
                self.reset_slideshow_timer(hwnd);
                window::invalidate(hwnd);
            }
            Err(e) => {
                let message = format!(
                    "Failed to move {} to {}: {e}",
                    path.display(),
                    target.display()
                );
                eprintln!("{message}");
                self.load_current_image();
                self.status_message = Some(message);
                window::invalidate(hwnd);
            }
        }
    }
}

/// Copy `path` to the first free name of `<name>_copy.<ext>`,
/// `<name>_copy2.<ext>`, ... and return it. An existing file is never
/// replaced: the target is created with `create_new`, so a file appearing
/// between the check and the copy just moves on to the next name.
fn save_copy_of(path: &Path) -> std::io::Result<PathBuf> {
    let mut source = std::fs::File::open(path)?;
    for n in 1..=999u32 {
        let target = copy_path(path, n);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut file) => {
                let copied = std::io::copy(&mut source, &mut file);
                if let Err(e) = copied {
                    drop(file);
                    let _ = std::fs::remove_file(&target);
                    return Err(e);
                }
                return Ok(target);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many copies already exist",
    ))
}

/// `<name>_copy.<ext>` for `n == 1`, otherwise `<name>_copy<n>.<ext>`.
fn copy_path(path: &Path, n: u32) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push("_copy");
    if n > 1 {
        name.push(n.to_string());
    }
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

/// Flags for `SHFileOperationW`. Locally, Windows asks before deleting a
/// file permanently (too big for the Recycle Bin, a drive without one).
/// Network shares have no Recycle Bin, so there every delete would prompt,
/// holding up the slideshow; there the file is deleted without asking.
fn delete_flags(network: bool) -> u16 {
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    };
    let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    if !network {
        flags |= FOF_WANTNUKEWARNING;
    }
    flags.0 as u16
}

/// Whether `path` (absolute, as `paths::for_shell` gives it) is on a network
/// share: `\\server\share\...` (also in its `\\?\UNC\` form) or a mapped
/// network drive. Other forms, such
/// as `\\?\Volume{...}` or `\\.\C:`, count as local, so Windows still asks
/// before a permanent delete there.
fn is_network_path(path: &Path) -> bool {
    path_is_network(path, drive_is_remote)
}

/// [`is_network_path`] with the drive-type lookup passed in, so that mapped
/// drives can be tested without mapping one.
fn path_is_network(path: &Path, drive_is_remote: impl Fn(char) -> bool) -> bool {
    let text = path.to_string_lossy();
    let has_prefix = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    if has_prefix("\\\\?\\UNC\\") {
        return true;
    }
    // `\\?\Z:\...` is the long-path form of a drive path.
    let drive_path = if has_prefix("\\\\?\\") {
        &text[4..]
    } else if let Some(rest) = text.strip_prefix("\\\\") {
        return !rest.starts_with(['?', '.']);
    } else {
        &text[..]
    };
    let mut chars = drive_path.chars();
    match (chars.next(), chars.next()) {
        (Some(drive), Some(':')) if drive.is_ascii_alphabetic() => drive_is_remote(drive),
        _ => false,
    }
}

fn drive_is_remote(drive: char) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let root: Vec<u16> = format!("{drive}:\\").encode_utf16().chain([0]).collect();
    // DRIVE_REMOTE
    unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) == 4 }
}

/// Whether two paths name the same place, however they are spelled
/// (relative or absolute, any letter case: Windows folders ignore case).
fn same_location(a: &Path, b: &Path) -> bool {
    let normal = |path: &Path| {
        crate::paths::verbatim(path)
            .or_else(|_| std::path::absolute(path))
            .map(|path| path.to_string_lossy().to_lowercase())
    };
    match (normal(a), normal(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The Recycle Bin call (`SHFileOperationW`) handles paths up to MAX_PATH
/// (260 UTF-16 units, the final NUL included).
const SHELL_MAX_PATH: usize = 259;

/// Send a file to the Recycle Bin so a delete can be undone. `owner` is
/// disabled while Windows shows a prompt.
fn recycle_file(path: &Path, owner: HWND) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{FO_DELETE, SHFILEOPSTRUCTW, SHFileOperationW};
    use windows::core::PCWSTR;

    let absolute = crate::paths::for_shell(path)?;
    if absolute.as_os_str().encode_wide().count() > SHELL_MAX_PATH {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidFilename,
            format!(
                "the path is longer than {SHELL_MAX_PATH} characters, which the Recycle Bin cannot take; \
                 move the file to a shorter path or delete it in Explorer"
            ),
        ));
    }
    // pFrom is a list of paths ending in a double NUL.
    let from: Vec<u16> = absolute.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: delete_flags(is_network_path(&absolute)),
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut op) };
    // The shell's (hidden) operation window takes activation and hands it to
    // another window when it closes; take it back so keys keep reaching
    // fehrust, unless the user switched to another app meanwhile.
    if owner != HWND::default() && !another_app_in_front() {
        unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
            use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
            let _ = SetForegroundWindow(owner);
            let _ = SetFocus(Some(owner));
        }
    }
    if result != 0 {
        return Err(std::io::Error::other(format!(
            "SHFileOperation failed with code {result:#x}"
        )));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err(std::io::Error::other("delete was cancelled"));
    }
    Ok(())
}

/// Whether a window of another process is in front (the user switched away).
fn another_app_in_front() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid != std::process::id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_location_ignores_spelling_and_case() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Photo.jpg");
        std::fs::write(&file, b"x").unwrap();
        let upper = std::path::PathBuf::from(file.to_string_lossy().to_uppercase());
        assert!(same_location(&file, &upper));
        let dotted = dir.path().join(".").join("Photo.jpg");
        assert!(same_location(&file, &dotted));
        assert!(!same_location(&file, &dir.path().join("other.jpg")));
    }

    #[test]
    fn recycle_file_explains_a_path_too_long_for_the_recycle_bin() {
        let dir = tempfile::tempdir().unwrap();
        let mut folder = crate::paths::verbatim(dir.path()).unwrap();
        while folder.as_os_str().len() < 300 {
            folder.push("a".repeat(60));
        }
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("long.jpg");
        std::fs::write(&file, b"x").unwrap();
        let error = recycle_file(&file, HWND::default()).unwrap_err();
        assert!(error.to_string().contains("Recycle Bin"), "{error}");
        assert!(file.exists());
    }

    #[test]
    #[ignore = "puts a file in the real Recycle Bin"]
    fn recycle_file_removes_file_from_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recycle-me.txt");
        std::fs::write(&file, b"x").unwrap();
        recycle_file(&file, HWND::default()).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn network_paths_skip_the_permanent_delete_prompt() {
        use windows::Win32::UI::Shell::FOF_WANTNUKEWARNING;
        let warns = |network| delete_flags(network) & FOF_WANTNUKEWARNING.0 as u16 != 0;
        assert!(warns(false));
        assert!(!warns(true));
        assert!(is_network_path(Path::new(r"\\server\share\a.jpg")));
        assert!(!is_network_path(Path::new(r"C:\Windows\a.jpg")));
        assert!(!is_network_path(Path::new("relative.jpg")));
        assert!(!is_network_path(Path::new(r"\\?\Volume{0a1b}\x.jpg")));
        assert!(!is_network_path(Path::new(r"\\.\C:\x.jpg")));
    }

    #[test]
    fn copy_path_keeps_the_extension() {
        let copy = |path| copy_path(Path::new(path), 1);
        assert_eq!(copy("dir/anim.gif"), Path::new("dir/anim_copy.gif"));
        assert_eq!(copy("dir/plain"), Path::new("dir/plain_copy"));
    }

    #[test]
    fn save_copy_never_overwrites_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        std::fs::write(&path, b"original").unwrap();
        std::fs::write(dir.path().join("a_copy.jpg"), b"other").unwrap();

        let target = save_copy_of(&path).unwrap();
        assert_eq!(target, dir.path().join("a_copy2.jpg"));
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        assert_eq!(
            std::fs::read(dir.path().join("a_copy.jpg")).unwrap(),
            b"other"
        );

        let third = save_copy_of(&path).unwrap();
        assert_eq!(third, dir.path().join("a_copy3.jpg"));
    }

    #[test]
    fn recycle_file_reports_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(recycle_file(&dir.path().join("missing.txt"), HWND::default()).is_err());
    }

    #[test]
    fn verbatim_unc_paths_are_network_paths() {
        assert!(is_network_path(Path::new(r"\\?\UNC\server\share\a.jpg")));
        assert!(!is_network_path(Path::new(r"\\?\C:\a.jpg")));
        assert!(!is_network_path(Path::new("")));
        assert!(!is_network_path(Path::new(r"\a.jpg")));
    }

    #[test]
    fn mapped_network_drives_count_as_network_in_every_spelling() {
        let z_is_mapped = |drive: char| drive.eq_ignore_ascii_case(&'z');
        for path in [r"Z:\a.jpg", r"z:\a.jpg", r"\\?\Z:\a.jpg", r"\\?\z:\a.jpg"] {
            assert!(path_is_network(Path::new(path), z_is_mapped), "{path}");
        }
        for path in [
            r"C:\a.jpg",
            r"\\?\C:\a.jpg",
            r"\\.\Z:\a.jpg",
            r"1:\a.jpg",
            "Z",
        ] {
            assert!(!path_is_network(Path::new(path), z_is_mapped), "{path}");
        }
    }

    #[test]
    fn unc_paths_are_network_without_asking_the_drive_type() {
        let never = |_: char| panic!("a UNC path has no drive letter");
        for path in [
            r"\\server\share\a.jpg",
            r"\\?\UNC\server\share\a.jpg",
            r"\\?\unc\server\share\a.jpg",
        ] {
            assert!(path_is_network(Path::new(path), never), "{path}");
        }
        assert!(!path_is_network(
            Path::new(r"\\?\Volume{0a1b}\a.jpg"),
            never
        ));
    }

    #[test]
    fn the_system_drive_is_local() {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(!is_network_path(&Path::new(&system).join("a.jpg")));
    }

    #[test]
    fn delete_flags_always_allow_undo_without_shell_confirmation() {
        use windows::Win32::UI::Shell::{
            FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
        };
        let always = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16;
        assert_eq!(delete_flags(true), always);
        assert_eq!(delete_flags(false), always | FOF_WANTNUKEWARNING.0 as u16);
    }
}
