//! GIF animation: frame compositing and playback timing.
//!
//! GIF frames may cover only part of the canvas and depend on the frames
//! before them. They are composited into full-canvas frames up front, so
//! playback can jump to any frame by uploading a single buffer.

use std::time::{Duration, Instant};

/// Delays this short (or missing) are treated as [`DEFAULT_DELAY`], as
/// browsers do; many GIFs store 0 without meaning "as fast as possible".
const MIN_DELAY: Duration = Duration::from_millis(10);
const DEFAULT_DELAY: Duration = Duration::from_millis(100);

/// If playback falls this far behind (system sleep, a blocked UI thread),
/// resume from the current frame instead of catching up.
const MAX_LAG: Duration = Duration::from_secs(1);

const BYTES_PER_PIXEL: usize = 4;

/// What happens to a frame's area before the next frame is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposal {
    Keep,
    Clear,
    RestorePrevious,
}

impl Disposal {
    pub fn from_gif(value: u16) -> Self {
        match value {
            2 => Disposal::Clear,
            3 => Disposal::RestorePrevious,
            _ => Disposal::Keep,
        }
    }
}

/// A frame as stored in the file: possibly smaller than the canvas.
/// Pixels are tightly packed 32bpp premultiplied BGRA.
pub struct RawFrame {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub disposal: Disposal,
}

/// Draws raw frames over each other following the GIF disposal rules.
pub struct Compositor {
    width: u32,
    height: u32,
    canvas: Vec<u8>,
}

impl Compositor {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            canvas: vec![0; width as usize * height as usize * BYTES_PER_PIXEL],
        }
    }

    /// Draw a frame and return the full canvas as it should be displayed.
    pub fn push(&mut self, frame: &RawFrame) -> Vec<u8> {
        let previous = (frame.disposal == Disposal::RestorePrevious).then(|| self.canvas.clone());

        self.for_each_row(frame, |canvas_row, frame_row| {
            for (dst, src) in canvas_row
                .as_chunks_mut::<BYTES_PER_PIXEL>()
                .0
                .iter_mut()
                .zip(frame_row.as_chunks::<BYTES_PER_PIXEL>().0)
            {
                // GIF pixels are either opaque or fully transparent.
                if src[3] != 0 {
                    dst.copy_from_slice(src);
                }
            }
        });
        let shown = self.canvas.clone();

        match frame.disposal {
            Disposal::Keep => {}
            Disposal::Clear => self.for_each_row(frame, |canvas_row, _| canvas_row.fill(0)),
            Disposal::RestorePrevious => {
                if let Some(previous) = previous {
                    self.canvas = previous;
                }
            }
        }
        shown
    }

    /// Visit the canvas rows a frame covers, clipped to the canvas.
    fn for_each_row(&mut self, frame: &RawFrame, mut visit: impl FnMut(&mut [u8], &[u8])) {
        let cols = frame.width.min(self.width.saturating_sub(frame.left)) as usize;
        let rows = frame.height.min(self.height.saturating_sub(frame.top)) as usize;
        if cols == 0 {
            return;
        }
        let canvas_stride = self.width as usize * BYTES_PER_PIXEL;
        let frame_stride = frame.width as usize * BYTES_PER_PIXEL;
        let row_bytes = cols * BYTES_PER_PIXEL;
        for row in 0..rows {
            let dst =
                (frame.top as usize + row) * canvas_stride + frame.left as usize * BYTES_PER_PIXEL;
            let src = row * frame_stride;
            visit(
                &mut self.canvas[dst..dst + row_bytes],
                &frame.pixels[src..src + row_bytes],
            );
        }
    }
}

pub struct AnimationFrame {
    pub pixels: Vec<u8>,
    pub delay: Duration,
}

pub struct Animation {
    pub frames: Vec<AnimationFrame>,
    /// How many times to play; `None` loops forever.
    pub plays: Option<u32>,
}

/// Convert a GIF delay in hundredths of a second.
pub fn gif_delay(centiseconds: u16) -> Duration {
    let delay = Duration::from_millis(u64::from(centiseconds) * 10);
    if delay <= MIN_DELAY {
        DEFAULT_DELAY
    } else {
        delay
    }
}

/// Tracks which frame of an animation is showing.
pub struct Player {
    animation: Animation,
    index: usize,
    plays_done: u32,
    next_due: Instant,
    finished: bool,
}

impl Player {
    /// `animation` must have at least one frame.
    pub fn new(animation: Animation, now: Instant) -> Self {
        let next_due = now + animation.frames[0].delay;
        Self {
            animation,
            index: 0,
            plays_done: 0,
            next_due,
            finished: false,
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.animation.frames[self.index].pixels
    }

    /// Move to the frame that should be visible at `now`, skipping frames if
    /// playback is late. Returns whether the visible frame changed.
    pub fn advance(&mut self, now: Instant) -> bool {
        let before = self.index;
        if now.saturating_duration_since(self.next_due) > MAX_LAG {
            self.next_due = now;
        }
        while !self.finished && self.next_due <= now {
            if self.index + 1 < self.animation.frames.len() {
                self.index += 1;
            } else {
                self.plays_done = self.plays_done.saturating_add(1);
                if self
                    .animation
                    .plays
                    .is_some_and(|plays| self.plays_done >= plays)
                {
                    self.finished = true;
                    break;
                }
                self.index = 0;
            }
            self.next_due += self.animation.frames[self.index].delay;
        }
        self.index != before
    }

    /// Time until the next frame, or `None` once playback has finished.
    pub fn time_to_next(&self, now: Instant) -> Option<Duration> {
        (!self.finished).then(|| self.next_due.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const NONE: [u8; 4] = [0, 0, 0, 0];

    fn raw(left: u32, width: u32, pixels: &[[u8; 4]], disposal: Disposal) -> RawFrame {
        RawFrame {
            left,
            top: 0,
            width,
            height: 1,
            pixels: pixels.concat(),
            disposal,
        }
    }

    #[test]
    fn partial_and_transparent_frames_keep_earlier_pixels() {
        let mut c = Compositor::new(3, 1);
        c.push(&raw(0, 3, &[RED, RED, RED], Disposal::Keep));
        let shown = c.push(&raw(1, 2, &[BLUE, NONE], Disposal::Keep));
        assert_eq!(shown, [RED, BLUE, RED].concat());
    }

    #[test]
    fn clear_disposal_erases_only_the_frame_area() {
        let mut c = Compositor::new(3, 1);
        c.push(&raw(0, 3, &[RED, RED, RED], Disposal::Keep));
        let shown = c.push(&raw(1, 1, &[BLUE], Disposal::Clear));
        assert_eq!(shown, [RED, BLUE, RED].concat());
        let shown = c.push(&raw(0, 1, &[BLUE], Disposal::Keep));
        assert_eq!(shown, [BLUE, NONE, RED].concat());
    }

    #[test]
    fn restore_previous_disposal_undoes_the_frame() {
        let mut c = Compositor::new(2, 1);
        c.push(&raw(0, 2, &[RED, RED], Disposal::Keep));
        c.push(&raw(0, 1, &[BLUE], Disposal::RestorePrevious));
        let shown = c.push(&raw(1, 1, &[BLUE], Disposal::Keep));
        assert_eq!(shown, [RED, BLUE].concat());
    }

    #[test]
    fn frames_outside_the_canvas_are_clipped() {
        let mut c = Compositor::new(2, 1);
        let shown = c.push(&raw(1, 3, &[RED, BLUE, BLUE], Disposal::Clear));
        assert_eq!(shown, [NONE, RED].concat());
        let shown = c.push(&raw(9, 1, &[BLUE], Disposal::Keep));
        assert_eq!(shown, [NONE, NONE].concat());
    }

    #[test]
    fn very_short_delays_use_the_default() {
        assert_eq!(gif_delay(0), DEFAULT_DELAY);
        assert_eq!(gif_delay(1), DEFAULT_DELAY);
        assert_eq!(gif_delay(2), Duration::from_millis(20));
    }

    fn player(delays_ms: &[u64], plays: Option<u32>, now: Instant) -> Player {
        let frames = delays_ms
            .iter()
            .map(|ms| AnimationFrame {
                pixels: Vec::new(),
                delay: Duration::from_millis(*ms),
            })
            .collect();
        Player::new(Animation { frames, plays }, now)
    }

    #[test]
    fn player_respects_each_delay_and_loops() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut p = player(&[100, 200], None, t);
        assert!(!p.advance(at(99)));
        assert!(p.advance(at(100)));
        assert_eq!(p.index, 1);
        assert_eq!(p.time_to_next(at(100)), Some(Duration::from_millis(200)));
        assert!(!p.advance(at(299)));
        assert!(p.advance(at(300)));
        assert_eq!(p.index, 0);
    }

    #[test]
    fn player_skips_frames_when_late_but_not_after_a_long_stall() {
        let t = Instant::now();
        let mut p = player(&[100, 100, 100, 100], None, t);
        p.advance(t + Duration::from_millis(250));
        assert_eq!(p.index, 2);
        p.advance(t + Duration::from_secs(60));
        assert_eq!(p.index, 3);
    }

    #[test]
    fn player_stops_on_the_last_frame_after_the_final_play() {
        let t = Instant::now();
        let mut p = player(&[100, 100], Some(2), t);
        p.advance(t + Duration::from_millis(399));
        assert_eq!(p.index, 1);
        assert!(p.time_to_next(t).is_some());
        p.advance(t + Duration::from_millis(400));
        assert_eq!(p.index, 1);
        assert_eq!(p.time_to_next(t), None);
    }
}
