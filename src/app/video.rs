use super::*;
use crate::config::OnLastSlide;
use crate::video::ffi::MpvLib;
use crate::video::player::{VideoEvent, VideoPlayer};
use crate::video::view::VideoView;

pub const MULTIWINDOW_MESSAGE: &str = "Video playback is not available in multi-window mode";
pub const ROTATE_SAVE_MESSAGE: &str = "Rotate and save is not supported for videos";
pub const WALLPAPER_MESSAGE: &str = "Videos cannot be set as wallpaper";

/// The mpv player, created lazily when the first video is shown.
pub enum VideoState {
    Unloaded,
    Unavailable(String),
    Ready(VideoPlayer),
}

/// What a running slideshow does when the current video ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlideshowStep {
    Stay,
    Next,
    Hold,
    Quit,
}

pub fn slideshow_on_video_end(paused: bool, at_last: bool, on_last: OnLastSlide) -> SlideshowStep {
    if paused {
        return SlideshowStep::Stay;
    }
    if !at_last {
        return SlideshowStep::Next;
    }
    match on_last {
        OnLastSlide::Hold => SlideshowStep::Hold,
        OnLastSlide::Quit => SlideshowStep::Quit,
        OnLastSlide::Resume => SlideshowStep::Next,
    }
}

/// Whether a file-discovery or remote batch must (re)load the current file:
/// only when nothing is shown for it yet. A video already handed to mpv
/// (playing, or failed with its error shown) is not restarted.
pub fn needs_reload(
    image_loaded: bool,
    video_active: bool,
    video_path: Option<&Path>,
    current: Option<&Path>,
) -> bool {
    if image_loaded || video_active {
        return false;
    }
    !(video_path.is_some() && video_path == current)
}

impl AppState {
    pub(super) fn needs_reload_after_batch(&self) -> bool {
        // The current image is still loading: restarting would cancel it, and
        // with a slow --info command it might never finish.
        if self.is_loading_current_image() {
            return false;
        }
        // Thumbnail and index views skip full loads; a video starts only when
        // its tile is opened.
        if self.thumbnail_view.is_some()
            && self
                .filelist
                .current()
                .is_some_and(|f| crate::filelist::is_video_file(&f.path))
        {
            return false;
        }
        needs_reload(
            self.current_image.is_some(),
            self.video_active,
            self.video_path.as_deref(),
            self.filelist.current().map(|f| f.path.as_path()),
        )
    }

    fn player(&mut self) -> Option<&mut VideoPlayer> {
        match &mut self.video {
            VideoState::Ready(player) => Some(player),
            _ => None,
        }
    }

    pub fn current_is_video(&self) -> bool {
        self.filelist
            .current()
            .is_some_and(|file| crate::filelist::is_video_file(&file.path))
    }

    /// True while the current file is a video playing in the mpv child window.
    /// The current image's decode (and `--info` command) is still running.
    pub(super) fn is_loading_current_image(&self) -> bool {
        self.loading_path.is_some()
            && self.loading_path.as_deref() == self.filelist.current().map(|f| f.path.as_path())
    }

    pub fn is_showing_video(&self) -> bool {
        self.video_active && matches!(self.video, VideoState::Ready(_))
    }

    /// Shows a status message: in the filename bar, and as an mpv overlay
    /// while a video covers the client area.
    pub fn show_message(&mut self, message: &str) {
        self.status_message = Some(message.to_string());
        self.refresh_video_overlay();
        if self.hwnd != HWND::default() {
            window::invalidate(self.hwnd);
        }
    }

    /// Redraws the filename/info overlay in mpv's OSD (the Direct2D overlays
    /// are hidden under the video window).
    pub fn refresh_video_overlay(&mut self) {
        if !self.is_showing_video() {
            return;
        }
        let filename = match &self.status_message {
            Some(message) => Some(message.clone()),
            None if self.options.draw_filename => self
                .filelist
                .current()
                .map(|f| f.path.to_string_lossy().into_owned()),
            None => None,
        };
        let info = self
            .options
            .draw_info
            .then(|| crate::overlay::build_info_string_without_caption(self));
        let caption = if self.options.draw_info {
            self.current_caption.clone()
        } else {
            None
        };
        let ass = crate::overlay::video_overlay_ass(
            filename.as_deref(),
            caption.as_deref(),
            info.as_deref(),
            self.video_position,
            self.video_duration,
            self.dpi_scale,
        );
        self.video_overlay_second = Some(self.video_position as u64);
        let size = (self.window_width, self.window_height);
        if let Some(player) = self.player() {
            player.set_overlay(&ass, size);
        }
    }

    /// Shows and plays `path`. mpv always starts it playing (`play` resets
    /// mpv's pause). The slideshow `paused` flag is left as it is: it only
    /// controls whether the slideshow advances when the video ends; `p` on the
    /// video then sets both from mpv's real pause state.
    pub fn show_video(&mut self, path: &Path) {
        self.video_active = true;
        // The previous image would otherwise stay in fehrust's own window under
        // the video and flash up when the video goes away (e.g. on delete).
        self.renderer.clear_bitmap();
        self.video_path = Some(path.to_path_buf());
        self.video_position = 0.0;
        self.video_duration = 0.0;
        self.video_overlay_second = None;
        self.video_size = None;
        self.last_video_view = None;
        if self.hwnd == HWND::default() {
            return;
        }
        if matches!(self.video, VideoState::Unloaded) {
            self.video = match MpvLib::load().and_then(|lib| VideoPlayer::new(lib, self.hwnd)) {
                Ok(player) => VideoState::Ready(player),
                Err(error) => VideoState::Unavailable(error.to_string()),
            };
        }
        let (width, height) = (self.window_width as i32, self.window_height as i32);
        match &mut self.video {
            VideoState::Ready(player) => {
                player.set_bounds(width, height);
                player.play(path);
                // The slideshow advances on VideoEvent::Ended instead.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), SLIDESHOW_TIMER_ID);
                }
                self.refresh_video_overlay();
            }
            VideoState::Unavailable(message) => self.status_message = Some(message.clone()),
            VideoState::Unloaded => {}
        }
    }

    /// Stops playback and waits (bounded) until mpv has closed the file, so
    /// it can be recycled or moved.
    pub fn release_video_file(&mut self) {
        if !self.video_active {
            return;
        }
        if let Some(player) = self.player()
            && !player.stop_and_wait(std::time::Duration::from_secs(2))
        {
            eprintln!("mpv did not release the file within 2 s");
        }
        let was_active = self.video_active;
        self.stop_video();
        if was_active && self.hwnd != HWND::default() {
            // Hiding mpv's window reveals fehrust's; repaint it now rather
            // than after the delete or move (slow on a network share), so no
            // stale frame shows in between.
            let _ = self.paint();
        }
    }

    /// Destroys the mpv instance; called from WM_DESTROY.
    pub fn drop_video(&mut self) {
        self.video_active = false;
        self.video_path = None;
        self.video = VideoState::Unloaded;
    }

    /// Stops playback (releasing the file) and hides the video window.
    pub fn stop_video(&mut self) {
        if !self.video_active {
            return;
        }
        self.video_active = false;
        self.video_size = None;
        self.last_video_view = None;
        let was_playing = if let Some(player) = self.player() {
            player.set_overlay("", (1, 1));
            player.stop();
            true
        } else {
            false
        };
        if was_playing && self.hwnd != HWND::default() {
            self.reset_slideshow_timer(self.hwnd);
        }
    }

    pub fn handle_mpv_wakeup(&mut self, hwnd: HWND) {
        let Some(player) = self.player() else {
            return;
        };
        let events = player.drain_events();
        if !self.video_active {
            // Events from a file that was stopped.
            return;
        }
        for event in events {
            match event {
                VideoEvent::Started { width, height } => {
                    self.video_size = Some((width, height));
                    self.zoom_to_fit();
                    self.update_title();
                    self.refresh_video_overlay();
                    window::invalidate(hwnd);
                }
                VideoEvent::Time { position, duration } => {
                    self.video_position = position;
                    self.video_duration = duration;
                    // Only the info overlay shows time; refresh once a second.
                    if self.options.draw_info && self.video_overlay_second != Some(position as u64)
                    {
                        self.refresh_video_overlay();
                    }
                }
                VideoEvent::Ended => {
                    if slideshow_timer_ms(self.options.slideshow_delay).is_some()
                        && self.filelist.len() > 1
                    {
                        let at_last = self.filelist.current_index() + 1 == self.filelist.len();
                        let step = slideshow_on_video_end(
                            self.paused,
                            at_last,
                            self.options.on_last_slide_action(),
                        );
                        match step {
                            SlideshowStep::Stay => {}
                            SlideshowStep::Hold => self.paused = true,
                            SlideshowStep::Quit => unsafe {
                                let _ = DestroyWindow(hwnd);
                                return;
                            },
                            SlideshowStep::Next => {
                                self.navigate_next();
                                window::invalidate(hwnd);
                                return;
                            }
                        }
                    }
                }
                VideoEvent::Failed(message) => {
                    // Hide the child and resume the slideshow timer, then show
                    // mpv's error text in place of the image.
                    self.stop_video();
                    self.status_message = Some(message);
                    window::invalidate(hwnd);
                    return;
                }
            }
        }
    }

    pub fn video_seek(&mut self, seconds: f64) {
        if self.is_showing_video()
            && let Some(player) = self.player()
        {
            player.seek(seconds);
        }
    }

    pub fn video_toggle_mute(&mut self) {
        if self.is_showing_video()
            && let Some(player) = self.player()
        {
            player.toggle_mute();
        }
    }

    /// `p` on a video: toggles video pause and the slideshow flag together.
    pub fn video_toggle_pause(&mut self) {
        let paused = !self.paused;
        if let Some(player) = self.player() {
            player.toggle_pause();
            // Keep both flags in step with what mpv actually did.
            self.paused = player.is_paused();
        } else {
            self.paused = paused;
        }
    }

    /// Zoom at which mpv's own scaling shows the whole video (mpv upscales).
    pub(super) fn video_fit_zoom(&self) -> Option<f64> {
        let (w, h) = self.video_size?;
        // mpv fits the rotated video, so on its side width and height swap.
        let (w, h) =
            if crate::video::view::is_quarter_turn(crate::video::view::mpv_rotation(self.rotation))
            {
                (h, w)
            } else {
                (w, h)
            };
        if w == 0 || h == 0 || self.window_width == 0 || self.window_height == 0 {
            return None;
        }
        Some((self.window_width as f64 / w as f64).min(self.window_height as f64 / h as f64))
    }

    /// Pushes zoom/pan/rotation/flips to mpv.
    pub(super) fn apply_video_view(&mut self) {
        if !self.is_showing_video() {
            return;
        }
        let (Some((video_w, video_h)), Some(fit_zoom)) = (self.video_size, self.video_fit_zoom())
        else {
            return;
        };
        let view = VideoView {
            zoom: self.zoom,
            fit_zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            rotation: self.rotation,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            video_w,
            video_h,
        };
        if self.last_video_view == Some(view) {
            return;
        }
        self.last_video_view = Some(view);
        if let Some(player) = self.player() {
            player.apply_view(&view);
        }
    }

    pub(super) fn set_video_bounds(&mut self) {
        let (w, h) = (self.window_width as i32, self.window_height as i32);
        if let Some(player) = self.player() {
            player.set_bounds(w, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SlideshowStep, needs_reload, slideshow_on_video_end};
    use crate::config::OnLastSlide;
    use std::path::Path;

    #[test]
    fn failed_video_is_not_restarted_for_same_file() {
        let a = Path::new("a.mp4");
        assert!(!needs_reload(false, false, Some(a), Some(a)));
    }

    #[test]
    fn playing_video_or_loaded_image_is_not_reloaded() {
        let a = Path::new("a.mp4");
        assert!(!needs_reload(false, true, Some(a), Some(a)));
        assert!(!needs_reload(true, false, None, Some(Path::new("x.png"))));
    }

    #[test]
    fn other_or_unloaded_file_is_loaded() {
        let a = Path::new("a.mp4");
        assert!(needs_reload(
            false,
            false,
            Some(a),
            Some(Path::new("b.mp4"))
        ));
        assert!(needs_reload(false, false, None, Some(Path::new("x.png"))));
        assert!(needs_reload(false, false, None, None));
    }

    #[test]
    fn paused_slideshow_stays() {
        assert_eq!(
            slideshow_on_video_end(true, false, OnLastSlide::Resume),
            SlideshowStep::Stay
        );
        assert_eq!(
            slideshow_on_video_end(true, true, OnLastSlide::Quit),
            SlideshowStep::Stay
        );
    }

    #[test]
    fn not_last_advances() {
        assert_eq!(
            slideshow_on_video_end(false, false, OnLastSlide::Hold),
            SlideshowStep::Next
        );
    }

    #[test]
    fn last_follows_on_last_slide() {
        assert_eq!(
            slideshow_on_video_end(false, true, OnLastSlide::Hold),
            SlideshowStep::Hold
        );
        assert_eq!(
            slideshow_on_video_end(false, true, OnLastSlide::Quit),
            SlideshowStep::Quit
        );
        assert_eq!(
            slideshow_on_video_end(false, true, OnLastSlide::Resume),
            SlideshowStep::Next
        );
    }
}
