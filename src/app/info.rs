//! feh-style `--info`: run a command per file and show its output.

use super::*;
use crate::filelist::FehFile;
use crate::info_command::{INFO_TIMEOUT, run_info_command};

/// Everything a worker thread needs to run `--info` for one file.
pub(super) struct InfoRequest {
    template: String,
    file: FehFile,
    index: usize,
    total: usize,
    paused: bool,
    window: (u32, u32),
    /// EXIF orientation turns the image a quarter turn: the shown width and
    /// height are the decoded ones swapped.
    quarter_turn: bool,
}

impl InfoRequest {
    /// Expands the % codes for a file of the given size (when known).
    pub(super) fn command_line(&self, size: Option<(u32, u32)>) -> String {
        let size = size.map(|(w, h)| if self.quarter_turn { (h, w) } else { (w, h) });
        // The image is shown fitted to the window, so %z is the fit zoom.
        let zoom = match size {
            Some((w, h)) if self.window.0 > 0 && self.window.1 > 0 => transforms::fit_zoom(
                w as f64,
                h as f64,
                self.window.0 as f64,
                self.window.1 as f64,
            ),
            _ => 1.0,
        };
        crate::format::expand_command(
            &self.template,
            Some(&self.file),
            self.index,
            self.total,
            zoom,
            size.map(|s| s.0),
            size.map(|s| s.1),
            self.paused,
        )
    }

    pub(super) fn run(
        &self,
        width: u32,
        height: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<String> {
        run_info_command(
            &self.command_line(Some((width, height))),
            INFO_TIMEOUT,
            cancelled,
        )
    }
}

impl AppState {
    /// The `--info` request for the current file, if `--info` is set.
    pub(super) fn info_request(&self) -> Option<InfoRequest> {
        let template = self.options.info.clone()?;
        let file = self.filelist.current()?.clone();
        Some(InfoRequest {
            template,
            file,
            index: self.filelist.current_index(),
            total: self.filelist.len(),
            paused: self.paused,
            window: (self.window_width, self.window_height),
            quarter_turn: self
                .current_exif
                .as_ref()
                .is_some_and(|exif| (5..=8).contains(&exif.orientation)),
        })
    }

    /// Runs `--info` for a video in the background; playback is not delayed.
    pub(super) fn start_video_info(&mut self) {
        // No point running it when the video can't play (no DLL, multiwindow).
        if !matches!(self.video, video::VideoState::Ready(_)) {
            return;
        }
        let Some(request) = self.info_request() else {
            return;
        };
        let load_id = self.next_load_id;
        let tx = self.info_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        let load_cancel = Arc::clone(&self.load_cancel);
        let background_cancel = Arc::clone(&self.background_cancel);
        let handle = thread::spawn(move || {
            let cancelled = || {
                background_cancel.load(Ordering::Acquire)
                    || load_cancel.load(Ordering::Acquire) != load_id
            };
            let output = run_info_command(&request.command_line(None), INFO_TIMEOUT, &cancelled);
            let _ = tx.send((load_id, output));
            if hwnd_raw != 0 {
                unsafe {
                    let hwnd = HWND(hwnd_raw as *mut _);
                    let _ = PostMessageW(Some(hwnd), WM_INFO_READY, WPARAM(0), LPARAM(0));
                }
            }
        });
        self.worker_handles.push(handle);
    }

    /// Shows finished video `--info` output, dropping results for files the
    /// user has already moved past.
    pub fn process_info_results(&mut self, hwnd: HWND) {
        while let Ok((load_id, output)) = self.info_rx.try_recv() {
            if load_id != self.next_load_id {
                continue;
            }
            self.info_output = output;
            self.refresh_video_overlay();
            window::invalidate(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Options;
    use clap::Parser;

    fn state_with_info(dir: &Path, info: &str) -> AppState {
        let file = dir.join("a b.png");
        // Never decoded here: only its path and place in the list matter.
        std::fs::write(&file, b"").unwrap();
        let options = Options::parse_from(["fehrust", "--info", info, file.to_str().unwrap()])
            .with_implied_flags();
        AppState::new(options).unwrap()
    }

    #[test]
    fn command_line_expands_codes_with_quoted_path() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_with_info(dir.path(), "echo %u %w %h %l %F");
        let request = state.info_request().unwrap();
        let expected = format!("echo 1 4 2 1 \"{}\"", dir.path().join("a b.png").display());
        assert_eq!(request.command_line(Some((4, 2))), expected);
        // Videos: size unknown, so %w and %h are empty.
        assert_eq!(
            request.command_line(None),
            format!("echo 1   1 \"{}\"", dir.path().join("a b.png").display())
        );
    }

    #[test]
    fn info_output_replaces_built_in_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state_with_info(dir.path(), "echo hi");
        assert_eq!(crate::overlay::build_info_string(&state), "");
        state.info_output = Some("hi".into());
        assert_eq!(crate::overlay::build_info_string(&state), "hi");
    }

    #[test]
    fn stale_image_info_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state_with_info(dir.path(), "echo hi");
        let path = state.filelist.current().unwrap().path.clone();
        state.next_load_id = 5;
        let failed = || Err::<DecodedImage, String>("not an image".into());
        state
            .image_load_tx
            .send((4, path.clone(), failed(), Some("old".into())))
            .unwrap();
        state.process_image_loads(HWND::default());
        assert_eq!(state.info_output, None);
        state
            .image_load_tx
            .send((5, path, failed(), Some("new".into())))
            .unwrap();
        state.process_image_loads(HWND::default());
        assert_eq!(state.info_output.as_deref(), Some("new"));
    }

    /// Waits for the decode worker's result and handles it.
    fn finish_load(state: &mut AppState) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state.is_loading_current_image() {
            assert!(std::time::Instant::now() < deadline, "load never finished");
            std::thread::sleep(std::time::Duration::from_millis(20));
            state.process_image_loads(HWND::default());
        }
    }

    #[test]
    fn loading_image_is_not_restarted_or_skipped_until_shown() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let options =
            Options::parse_from(["fehrust", "--info", "echo hi", dir.path().to_str().unwrap()])
                .with_implied_flags();
        let mut state = AppState::new(options).unwrap();
        assert_eq!(state.filelist.len(), 2);
        state.options.slideshow_delay = Some(60.0);
        state.load_current_image();
        let first = state.filelist.current().unwrap().path.clone();
        assert!(state.is_loading_current_image());
        // A batch must not restart it, and a slideshow tick must not skip it.
        assert!(!state.needs_reload_after_batch());
        state.handle_timer();
        assert_eq!(state.filelist.current().unwrap().path, first);
        // Once its result arrives (here a decode error), loading is over.
        finish_load(&mut state);
        assert!(!state.is_loading_current_image());
        state.handle_timer();
        assert_ne!(state.filelist.current().unwrap().path, first);
    }

    #[test]
    fn quarter_turn_swaps_width_and_height() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_with_info(dir.path(), "echo %w %h");
        let mut request = state.info_request().unwrap();
        request.quarter_turn = true;
        assert_eq!(request.command_line(Some((4, 2))), "echo 2 4");
    }

    #[test]
    fn stale_video_info_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state_with_info(dir.path(), "echo hi");
        state.next_load_id = 5;
        state.info_tx.send((4, Some("old".into()))).unwrap();
        state.process_info_results(HWND::default());
        assert_eq!(state.info_output, None);
        state.info_tx.send((5, Some("new".into()))).unwrap();
        state.process_info_results(HWND::default());
        assert_eq!(state.info_output.as_deref(), Some("new"));
    }
}
