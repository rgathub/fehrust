//! Maps fehrust's view state (zoom, pan, rotation, flips) onto mpv properties.

// Not wired into the player until a later task.
#![allow(dead_code)]

/// View state of the current video, in the same units fehrust uses for images:
/// `zoom` and `fit_zoom` are scale factors, `pan_x`/`pan_y` are screen pixels
/// (positive moves content right/down), `rotation` is in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoView {
    pub zoom: f64,
    pub fit_zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub video_w: u32,
    pub video_h: u32,
}

impl VideoView {
    /// Properties to set on mpv, in order: `video-zoom`, `video-pan-x`,
    /// `video-pan-y`, `video-rotate`, `vf`.
    ///
    /// Assumptions: `video-zoom` is log2 of the zoom relative to fit. Pan is
    /// divided by the scaled video size (`video_w * zoom`, `video_h * zoom`)
    /// as the fraction mpv expects; rotation by 90 degrees swapping the
    /// axes is not compensated for. mpv applies rotation and flips itself.
    pub fn mpv_properties(&self) -> Vec<(&'static str, String)> {
        let zoom = if self.zoom > 0.0 && self.fit_zoom > 0.0 {
            (self.zoom / self.fit_zoom).log2()
        } else {
            0.0
        };
        let frac = |pan: f64, dim: u32| {
            let size = dim as f64 * self.zoom;
            if size > 0.0 { pan / size } else { 0.0 }
        };
        let mut vf = Vec::new();
        if self.flip_h {
            vf.push("hflip");
        }
        if self.flip_v {
            vf.push("vflip");
        }
        vec![
            ("video-zoom", num(zoom)),
            ("video-pan-x", num(frac(self.pan_x, self.video_w))),
            ("video-pan-y", num(frac(self.pan_y, self.video_h))),
            ("video-rotate", num(self.rotation.rem_euclid(360.0))),
            ("vf", vf.join(",")),
        ]
    }
}

/// Formats a number without a trailing ".0" and without negative zero.
fn num(v: f64) -> String {
    if v == 0.0 { "0".into() } else { v.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> VideoView {
        VideoView {
            zoom: 1.0,
            fit_zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            video_w: 1000,
            video_h: 500,
        }
    }

    fn get(v: &VideoView, key: &str) -> String {
        v.mpv_properties()
            .into_iter()
            .find(|(k, _)| *k == key)
            .unwrap()
            .1
    }

    #[test]
    fn fit_is_zoom_zero() {
        let v = VideoView {
            zoom: 0.4,
            fit_zoom: 0.4,
            ..view()
        };
        assert_eq!(get(&v, "video-zoom"), "0");
    }

    #[test]
    fn double_fit_is_one() {
        let v = VideoView {
            zoom: 0.8,
            fit_zoom: 0.4,
            ..view()
        };
        assert_eq!(get(&v, "video-zoom"), "1");
    }

    #[test]
    fn pan_is_fraction_of_scaled_video() {
        // Displayed width = 1000 * 2 = 2000; pan 1000 px = 0.5.
        let v = VideoView {
            zoom: 2.0,
            fit_zoom: 2.0,
            pan_x: 1000.0,
            pan_y: -250.0,
            ..view()
        };
        assert_eq!(get(&v, "video-pan-x"), "0.5");
        assert_eq!(get(&v, "video-pan-y"), "-0.25");
    }

    #[test]
    fn rotation_is_normalised() {
        let v = VideoView {
            rotation: -90.0,
            ..view()
        };
        assert_eq!(get(&v, "video-rotate"), "270");
    }

    #[test]
    fn flips_become_filters() {
        assert_eq!(
            get(
                &VideoView {
                    flip_h: true,
                    ..view()
                },
                "vf"
            ),
            "hflip"
        );
        assert_eq!(
            get(
                &VideoView {
                    flip_h: true,
                    flip_v: true,
                    ..view()
                },
                "vf"
            ),
            "hflip,vflip"
        );
        assert_eq!(get(&view(), "vf"), "");
    }
}
