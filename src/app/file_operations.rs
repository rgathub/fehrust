use super::*;

impl AppState {
    pub fn remove_current_from_list(&mut self, hwnd: HWND) {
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

        self.current_image = None;
        self.renderer.clear_bitmap();

        match recycle_file(&path, hwnd) {
            Ok(()) => {
                eprintln!("Moved to Recycle Bin: {}", path.display());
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
                eprintln!("Failed to delete {}: {e}", path.display());
                self.load_current_image();
                window::invalidate(hwnd);
            }
        }
    }

    /// Copy the current file next to itself as `<name>_copy.<ext>`.
    pub fn save_copy(&self) {
        let Some(path) = self.filelist.current().map(|file| &file.path) else {
            return;
        };
        let target = copy_path(path);
        match std::fs::copy(path, &target) {
            Ok(_) => eprintln!("Saved: {}", target.display()),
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
        if target == path {
            eprintln!("Move skipped: destination is the current image directory");
            return;
        }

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
                eprintln!(
                    "Failed to move {} to {}: {e}",
                    path.display(),
                    target.display()
                );
                self.load_current_image();
                window::invalidate(hwnd);
            }
        }
    }
}

fn copy_path(path: &Path) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push("_copy");
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

/// Send a file to the Recycle Bin so a delete can be undone. `owner` is
/// disabled while Windows shows a prompt.
fn recycle_file(path: &Path, owner: HWND) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };
    use windows::core::PCWSTR;

    let absolute = crate::paths::for_shell(path)?;
    // pFrom is a list of paths ending in a double NUL.
    let from: Vec<u16> = absolute.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        // FOF_WANTNUKEWARNING asks before deleting permanently when the file
        // cannot go to the Recycle Bin (e.g. on a network share).
        fFlags: (FOF_ALLOWUNDO
            | FOF_WANTNUKEWARNING
            | FOF_NOCONFIRMATION
            | FOF_SILENT
            | FOF_NOERRORUI)
            .0 as u16,
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut op) };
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn copy_path_keeps_the_extension() {
        let copy = |path| copy_path(Path::new(path));
        assert_eq!(copy("dir/anim.gif"), Path::new("dir/anim_copy.gif"));
        assert_eq!(copy("dir/plain"), Path::new("dir/plain_copy"));
    }

    #[test]
    fn recycle_file_reports_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(recycle_file(&dir.path().join("missing.txt"), HWND::default()).is_err());
    }
}
