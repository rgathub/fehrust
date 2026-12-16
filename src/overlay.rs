use crate::app::AppState;
use crate::config::ViewMode;

pub fn build_info_string(state: &AppState) -> String {
    info_lines(state, true)
}

/// Info text without the caption (videos show the caption separately).
pub fn build_info_string_without_caption(state: &AppState) -> String {
    info_lines(state, false)
}

fn info_lines(state: &AppState, with_caption: bool) -> String {
    // With --info the command's output replaces the built-in lines.
    if state.options.info.is_some() && state.thumbnail_view.is_none() {
        let mut text = state.info_output.clone().unwrap_or_default();
        if with_caption && let Some(ref caption) = state.current_caption {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("Caption: {caption}"));
        }
        return text;
    }
    let mut lines = Vec::new();

    // Mode indicator
    match state.mode {
        ViewMode::Zoom => lines.push("Mode: ZOOM (drag up/down)".to_string()),
        ViewMode::Rotate => lines.push("Mode: ROTATE (drag left/right)".to_string()),
        ViewMode::Pan => lines.push("Mode: PAN".to_string()),
        ViewMode::Normal => {}
    }

    // Filename
    if let Some(file) = state.filelist.current() {
        lines.push(format!("File: {}", file.path.display()));
    }

    // Image dimensions
    if let Some(ref img) = state.current_image {
        lines.push(format!("Dimensions: {}x{}", img.width, img.height));
    }

    // Zoom
    lines.push(format!("Zoom: {:.0}%", state.zoom * 100.0));

    // File index
    lines.push(format!(
        "Image: {} of {}",
        state.filelist.current_index() + 1,
        state.filelist.len()
    ));

    // File size
    if let Some(file) = state.filelist.current()
        && let Ok(meta) = std::fs::metadata(&file.path)
    {
        lines.push(format!("Size: {}", format_file_size(meta.len())));
    }

    // EXIF summary
    if let Some(ref exif) = state.current_exif {
        let summary = exif.format_summary();
        if !summary.is_empty() {
            lines.push(String::new());
            lines.push(summary);
        }
    }

    // Caption
    if with_caption && let Some(ref caption) = state.current_caption {
        lines.push(String::new());
        lines.push(format!("Caption: {}", caption));
    }

    lines.join("\n")
}

/// Escapes text for an ASS event line. libass has no `\\` escape, so like
/// mpv's own `ass_escape` a backslash is followed by U+2060 (word joiner).
pub fn ass_text(text: &str) -> String {
    text.replace('\\', "\\\u{2060}")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace('\r', "")
        .replace('\n', "\\N")
}

/// `m:ss`, or `h:mm:ss` from one hour.
pub fn format_time(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds as u64
    } else {
        0
    };
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// libass sizes a font by its full line height, DirectWrite by its em; this
/// ratio (Consolas) makes the two render at the same size.
const ASS_SIZE_PER_EM: f32 = 1.17;

/// ASS font size in overlay pixels matching a DirectWrite size in DIPs.
fn ass_font_size(dips: f32, dpi_scale: f32) -> u32 {
    (dips * dpi_scale * ASS_SIZE_PER_EM).round() as u32
}

/// ASS events for the mpv OSD overlay, laid out like the image overlays:
/// info (with caption and elapsed/total time) bottom-left, above the
/// filename. Sizes are in window pixels, so the overlay must be shown with
/// the window's size as its resolution. Empty when nothing is shown.
pub fn video_overlay_ass(
    filename: Option<&str>,
    caption: Option<&str>,
    info: Option<&str>,
    position: f64,
    duration: f64,
    dpi_scale: f32,
) -> String {
    use crate::renderer::{FILENAME_FONT_SIZE, INFO_FONT_SIZE};
    let mut blocks = Vec::new();
    if info.is_some() || caption.is_some() {
        let mut lines = Vec::new();
        if let Some(info) = info {
            lines.push(ass_text(info));
            let time = if duration > 0.0 {
                format!("{} / {}", format_time(position), format_time(duration))
            } else {
                format_time(position)
            };
            lines.push(time);
        }
        if let Some(caption) = caption {
            lines.push(format!("Caption: {}", ass_text(caption)));
        }
        blocks.push(format!(
            "{{\\fs{}}}{}",
            ass_font_size(INFO_FONT_SIZE, dpi_scale),
            lines.join("\\N")
        ));
    }
    if let Some(name) = filename {
        blocks.push(format!(
            "{{\\fs{}}}{}",
            ass_font_size(FILENAME_FONT_SIZE, dpi_scale),
            ass_text(name)
        ));
    }
    if blocks.is_empty() {
        return String::new();
    }
    format!("{{\\an1\\fnConsolas}}{}", blocks.join("\\N"))
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_time_minutes_and_hours() {
        assert_eq!(format_time(65.4), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_time(-3.0), "0:00");
    }

    #[test]
    fn overlay_filename_only_has_no_time() {
        let ass = video_overlay_ass(Some("clip.mp4"), None, None, 65.0, 120.0, 1.0);
        assert!(ass.contains("clip.mp4"));
        assert!(!ass.contains("1:05"));
    }

    #[test]
    fn overlay_info_has_time() {
        let ass = video_overlay_ass(None, None, Some("Zoom: 100%"), 65.4, 120.0, 1.0);
        assert!(ass.contains("1:05 / 2:00"));
        assert!(ass.contains("Zoom: 100%"));
    }

    #[test]
    fn overlay_escapes_ass_specials() {
        let ass = video_overlay_ass(Some("a{b}c"), None, None, 0.0, 0.0, 1.0);
        assert!(ass.contains("a\\{b\\}c"));
    }

    #[test]
    fn overlay_backslash_uses_word_joiner() {
        let ass = video_overlay_ass(Some("C:\\dir\\x.mp4"), None, None, 0.0, 0.0, 1.0);
        assert!(ass.contains("C:\\\u{2060}dir\\\u{2060}x.mp4"));
        assert!(!ass.contains("\\\\"));
    }

    #[test]
    fn overlay_escapes_caption() {
        let ass = video_overlay_ass(None, Some("a{b}\nc"), None, 0.0, 0.0, 1.0);
        assert!(ass.contains("Caption: a\\{b\\}\\Nc"));
    }

    #[test]
    fn overlay_is_bottom_left_with_info_above_filename() {
        let ass = video_overlay_ass(Some("clip.mp4"), None, Some("Zoom"), 0.0, 0.0, 1.0);
        assert!(ass.starts_with("{\\an1\\fnConsolas}"));
        assert!(ass.find("Zoom").unwrap() < ass.find("clip.mp4").unwrap());
    }

    #[test]
    fn overlay_font_sizes_follow_dpi() {
        let ass = video_overlay_ass(Some("clip.mp4"), None, Some("Zoom"), 0.0, 0.0, 2.0);
        assert!(ass.contains(&format!("\\fs{}", ass_font_size(13.0, 2.0))));
        assert!(ass.contains(&format!("\\fs{}", ass_font_size(14.0, 2.0))));
    }

    #[test]
    fn overlay_empty_when_nothing_shown() {
        assert_eq!(video_overlay_ass(None, None, None, 5.0, 10.0, 1.0), "");
    }

    #[test]
    fn format_file_size_bytes() {
        assert_eq!(format_file_size(512), "512 B");
    }

    #[test]
    fn format_file_size_kb() {
        assert_eq!(format_file_size(2048), "2.0 KB");
    }

    #[test]
    fn format_file_size_mb() {
        assert_eq!(format_file_size(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn format_file_size_gb() {
        assert_eq!(format_file_size(2 * 1024 * 1024 * 1024), "2.0 GB");
    }

    #[test]
    fn format_file_size_zero() {
        assert_eq!(format_file_size(0), "0 B");
    }
}
