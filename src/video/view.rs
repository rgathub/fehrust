//! Maps fehrust's view state (zoom, pan, rotation, flips) onto mpv properties.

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

/// `rotation` as mpv's `video-rotate` accepts it: whole degrees in 0..=359.
pub fn mpv_rotation(rotation: f64) -> f64 {
    rotation.round().rem_euclid(360.0)
}

/// Whether a rotation (as from `mpv_rotation`) turns the video on its side,
/// swapping its displayed width and height.
pub fn is_quarter_turn(rotation: f64) -> bool {
    rotation == 90.0 || rotation == 270.0
}

impl VideoView {
    /// Properties to set on mpv, in order: `video-zoom`, `video-pan-x`,
    /// `video-pan-y`, `video-rotate`, `vf`.
    ///
    /// Assumptions: `video-zoom` is log2 of the zoom relative to fit. Pan is
    /// in screen axes on both sides, so it is not swapped; it is divided by
    /// the displayed (post-rotation) scaled video size as the fraction mpv
    /// expects. At 90/270 degrees that size is `video_h * zoom` wide and
    /// `video_w * zoom` tall. mpv applies rotation and flips itself.
    pub fn mpv_properties(&self) -> Vec<(&'static str, String)> {
        let zoom = if self.zoom > 0.0 && self.fit_zoom > 0.0 {
            (self.zoom / self.fit_zoom).log2()
        } else {
            0.0
        };
        // mpv's video-rotate takes whole degrees 0..=359.
        let rotation = mpv_rotation(self.rotation);
        let quarter = is_quarter_turn(rotation);
        let (disp_w, disp_h) = if quarter {
            (self.video_h, self.video_w)
        } else {
            (self.video_w, self.video_h)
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
            ("video-pan-x", num(frac(self.pan_x, disp_w))),
            ("video-pan-y", num(frac(self.pan_y, disp_h))),
            ("video-rotate", num(rotation)),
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

    #[test]
    fn rotation_is_rounded_to_whole_degrees_for_mpv() {
        assert_eq!(mpv_rotation(0.5), 1.0);
        assert_eq!(mpv_rotation(89.6), 90.0);
        assert_eq!(mpv_rotation(359.6), 0.0);
        assert_eq!(mpv_rotation(-90.0), 270.0);
        assert!(is_quarter_turn(mpv_rotation(270.2)));
        assert!(!is_quarter_turn(mpv_rotation(45.0)));
    }

    #[test]
    fn half_degree_rotation_is_sent_as_integer() {
        let view = VideoView {
            zoom: 1.0,
            fit_zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: 12.5,
            flip_h: false,
            flip_v: false,
            video_w: 160,
            video_h: 90,
        };
        let props = view.mpv_properties();
        let rotate = props.iter().find(|(k, _)| *k == "video-rotate").unwrap();
        assert_eq!(rotate.1, "13");
    }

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
    fn pan_divisor_follows_rotation() {
        // 1920x1080 at zoom 1: pan 960 px / 540 px.
        let at = |rot: f64| {
            let v = VideoView {
                rotation: rot,
                video_w: 1920,
                video_h: 1080,
                pan_x: 960.0,
                pan_y: 540.0,
                ..view()
            };
            (get(&v, "video-pan-x"), get(&v, "video-pan-y"))
        };
        assert_eq!(at(0.0), ("0.5".to_string(), "0.5".to_string()));
        assert_eq!(at(180.0), ("0.5".to_string(), "0.5".to_string()));
        // Displayed size is 1080 wide, 1920 tall.
        let (x, y) = at(90.0);
        assert_eq!(x, (960.0f64 / 1080.0).to_string());
        assert_eq!(y, (540.0f64 / 1920.0).to_string());
        assert_eq!(at(270.0), (x, y));
        assert_eq!(at(-90.0).0, at(90.0).0);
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
