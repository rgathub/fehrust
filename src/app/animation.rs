use super::*;
use std::time::Instant;

impl AppState {
    pub(super) fn start_animation(&mut self, animation: crate::animation::Animation) {
        self.animation = Some(crate::animation::Player::new(animation, Instant::now()));
        self.schedule_next_frame();
    }

    pub(super) fn stop_animation(&mut self) {
        if self.animation.take().is_some() {
            self.kill_animation_timer();
        }
    }

    /// Show the frame that is due now and schedule the next one.
    pub fn handle_animation_timer(&mut self, hwnd: HWND) {
        let changed = self
            .animation
            .as_mut()
            .is_some_and(|player| player.advance(Instant::now()));
        if changed {
            self.upload_animation_frame();
            window::invalidate(hwnd);
        }
        self.schedule_next_frame();
    }

    /// Recreate the bitmap after the render target was lost.
    pub(super) fn reload_bitmap(&mut self) -> windows::core::Result<()> {
        if let Some(image) = self.current_image.as_ref() {
            self.renderer
                .load_bitmap(image, self.image_loader.wic_factory())?;
            self.upload_animation_frame();
        }
        Ok(())
    }

    fn upload_animation_frame(&mut self) {
        if let Some(player) = self.animation.as_ref()
            && let Err(e) = self.renderer.update_bitmap(player.pixels())
        {
            eprintln!("Failed to show animation frame: {e}");
        }
    }

    fn schedule_next_frame(&self) {
        let wait = self
            .animation
            .as_ref()
            .and_then(|player| player.time_to_next(Instant::now()));
        match wait {
            // SetTimer replaces the running timer with the same ID and raises
            // very short waits to its own minimum. Round up so the timer never
            // fires just before the frame is due.
            Some(wait) => unsafe {
                SetTimer(
                    Some(self.hwnd),
                    ANIMATION_TIMER_ID,
                    wait.as_micros().div_ceil(1000) as u32,
                    None,
                );
            },
            None => self.kill_animation_timer(),
        }
    }

    fn kill_animation_timer(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), ANIMATION_TIMER_ID);
        }
    }
}
