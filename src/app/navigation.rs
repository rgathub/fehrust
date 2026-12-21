use super::*;

impl AppState {
    pub fn zoom_to_fit(&mut self) {
        if self.video_active {
            if let Some(zoom) = self.video_fit_zoom() {
                self.zoom = zoom;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
            return;
        }
        if let Some(ref img) = self.current_image
            && self.window_width > 0
            && self.window_height > 0
        {
            // A quarter turn shows the image with width and height swapped.
            let (width, height) =
                transforms::rotated_size(img.width as f64, img.height as f64, self.rotation);
            self.zoom = transforms::fit_zoom(
                width,
                height,
                self.window_width as f64,
                self.window_height as f64,
            );
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
    }

    pub fn navigate_next(&mut self) {
        self.filelist.next();
        self.load_current_image();
    }

    pub fn navigate_prev(&mut self) {
        self.filelist.prev();
        self.load_current_image();
    }

    pub fn paint(&mut self) -> windows::core::Result<()> {
        let started = std::time::Instant::now();
        // Thumbnail / index mode rendering
        if let Some(ref mut thumb_view) = self.thumbnail_view {
            if let Some(rt) = self.renderer.render_target() {
                let result = thumb_view.render(rt, &self.filelist, &self.image_loader);
                self.metrics
                    .log("thumbnail_render", started, "mode=thumbnail");
                return result;
            }
            return Ok(());
        }

        self.apply_video_view();
        // A status message (load error, video message) replaces the filename bar.
        let (draw_filename, filename) = match &self.status_message {
            Some(message) => (true, message.clone()),
            None => (
                self.options.draw_filename,
                self.filelist
                    .current()
                    .map(|f| f.path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
        };

        let info_text = if self.options.draw_info {
            crate::overlay::build_info_string(self)
        } else {
            String::new()
        };

        let result = self.renderer.render(
            self.zoom,
            self.pan_x,
            self.pan_y,
            self.rotation,
            self.flip_h,
            self.flip_v,
            draw_filename,
            &filename,
            self.options.draw_info,
            &info_text,
            self.dpi_scale,
        );
        self.metrics.log("frame_render", started, "mode=image");
        if result.is_err() {
            self.renderer.recreate_render_target(
                self.hwnd,
                self.window_width,
                self.window_height,
            )?;
            self.reload_bitmap()?;
            window::invalidate(self.hwnd);
            return Ok(());
        }
        result
    }

    pub fn handle_resize(&mut self, width: u32, height: u32) -> windows::core::Result<()> {
        self.window_width = width;
        self.window_height = height;
        if self.renderer.resize(width, height).is_err() {
            self.renderer
                .recreate_render_target(self.hwnd, width, height)?;
            self.reload_bitmap()?;
        }

        self.set_video_bounds();
        if self.video_active {
            // The overlay is laid out in window pixels.
            self.refresh_video_overlay();
        }
        // Re-fit on resize if we're at fit-to-window zoom; mpv always fits videos.
        if self.options.scale_down || self.video_active {
            self.zoom_to_fit();
        }

        Ok(())
    }

    pub fn handle_timer(&mut self) {
        self.metrics.trace("slideshow_tick", format_args!(""));
        if self.scanning {
            return;
        }
        if self.is_showing_video() {
            // Videos advance the slideshow when they end.
            return;
        }
        if self.is_loading_current_image() {
            // Wait until the image (and its --info output) is on screen; the
            // delay restarts then.
            return;
        }
        if !self.paused && self.filelist.len() > 1 {
            let at_last = self.filelist.current_index() == self.filelist.len() - 1;
            if at_last {
                match self.options.on_last_slide_action() {
                    crate::config::OnLastSlide::Quit => {
                        if self.hwnd != HWND::default() {
                            unsafe {
                                let _ = DestroyWindow(self.hwnd);
                            }
                        }
                        return;
                    }
                    crate::config::OnLastSlide::Hold => {
                        self.paused = true;
                        return;
                    }
                    crate::config::OnLastSlide::Resume => {}
                }
            }
            self.navigate_next();
        }
    }

    pub(super) fn reset_slideshow_timer(&self, hwnd: HWND) {
        if self.scanning {
            // finish_scan starts it, once the whole list is known.
            return;
        }
        if let Some(ms) = slideshow_timer_ms(self.options.slideshow_delay) {
            unsafe {
                SetTimer(Some(hwnd), SLIDESHOW_TIMER_ID, ms, None);
            }
        }
    }
}
