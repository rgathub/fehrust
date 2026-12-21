use std::collections::{HashMap, VecDeque};

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::*;

use crate::filelist::FileList;
use crate::image_loader::ImageLoader;

const THUMB_SIZE: f32 = 120.0;
const THUMB_PADDING: f32 = 10.0;
const LABEL_HEIGHT: f32 = 18.0;
const INDEX_THUMB_SIZE: f32 = 80.0;
const INDEX_PADDING: f32 = 6.0;
const MAX_CACHED_THUMBNAILS: usize = 128;

/// Cell dimensions for a thumbnail grid
struct CellMetrics {
    thumb_size: f32,
    padding: f32,
    cell_w: f32,
    cell_h: f32,
}

impl CellMetrics {
    fn normal() -> Self {
        let thumb_size = THUMB_SIZE;
        let padding = THUMB_PADDING;
        Self {
            thumb_size,
            padding,
            cell_w: thumb_size + padding * 2.0,
            cell_h: thumb_size + padding * 2.0 + LABEL_HEIGHT,
        }
    }

    fn index() -> Self {
        let thumb_size = INDEX_THUMB_SIZE;
        let padding = INDEX_PADDING;
        Self {
            thumb_size,
            padding,
            cell_w: thumb_size + padding * 2.0,
            cell_h: thumb_size + padding * 2.0 + LABEL_HEIGHT,
        }
    }
}

pub struct ThumbnailView {
    /// Cached bitmaps keyed by file index
    cache: HashMap<usize, ID2D1Bitmap>,
    recent: VecDeque<usize>,
    /// Scroll offset in pixels (positive = scrolled down)
    pub scroll_y: f32,
    /// Whether this is an index/contact sheet view (smaller cells)
    pub index_mode: bool,
    /// Currently selected thumbnail index (for keyboard nav)
    pub selected: usize,
}

impl ThumbnailView {
    pub fn new(index_mode: bool) -> Self {
        Self {
            cache: HashMap::new(),
            recent: VecDeque::new(),
            scroll_y: 0.0,
            index_mode,
            selected: 0,
        }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.recent.clear();
    }

    fn metrics(&self) -> CellMetrics {
        if self.index_mode {
            CellMetrics::index()
        } else {
            CellMetrics::normal()
        }
    }

    /// Calculate the number of columns that fit in the given viewport width
    fn cols(&self, viewport_w: f32) -> usize {
        let m = self.metrics();
        (viewport_w / m.cell_w).floor().max(1.0) as usize
    }

    /// Public accessor for column count (used by input handling)
    pub fn cols_for(&self, viewport_w: f32) -> usize {
        self.cols(viewport_w)
    }

    /// Total content height for scrolling
    pub fn total_height(&self, file_count: usize, viewport_w: f32) -> f32 {
        let cols = self.cols(viewport_w);
        let rows = file_count.div_ceil(cols);
        let m = self.metrics();
        rows as f32 * m.cell_h
    }

    /// Render the thumbnail grid
    pub fn render(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        filelist: &FileList,
        image_loader: &ImageLoader,
    ) -> Result<()> {
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.12,
                g: 0.12,
                b: 0.12,
                a: 1.0,
            }));

            let rt_size = rt.GetSize();
            let m = self.metrics();
            let cols = self.cols(rt_size.width);

            let bg_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.2,
                    g: 0.2,
                    b: 0.2,
                    a: 1.0,
                },
                None,
            )?;
            let tile_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.06,
                    b: 0.06,
                    a: 1.0,
                },
                None,
            )?;
            let d2d_factory = rt.GetFactory()?;
            let sel_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.3,
                    g: 0.5,
                    b: 0.9,
                    a: 1.0,
                },
                None,
            )?;
            let text_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.9,
                    g: 0.9,
                    b: 0.9,
                    a: 1.0,
                },
                None,
            )?;

            // Create DirectWrite resources for labels
            let dwrite_factory: windows::Win32::Graphics::DirectWrite::IDWriteFactory =
                windows::Win32::Graphics::DirectWrite::DWriteCreateFactory(
                    windows::Win32::Graphics::DirectWrite::DWRITE_FACTORY_TYPE_SHARED,
                )?;
            let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            let text_format = dwrite_factory.CreateTextFormat(
                PCWSTR(font_name.as_ptr()),
                None,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STRETCH_NORMAL,
                10.0,
                PCWSTR(w!("en-us").as_ptr()),
            )?;
            text_format.SetTextAlignment(
                windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;

            let file_count = filelist.len();
            for idx in 0..file_count {
                let col = idx % cols;
                let row = idx / cols;

                let cx = col as f32 * m.cell_w;
                let cy = row as f32 * m.cell_h - self.scroll_y;

                // Skip if entirely offscreen
                if cy + m.cell_h < 0.0 || cy > rt_size.height {
                    continue;
                }

                let thumb_x = cx + m.padding;
                let thumb_y = cy + m.padding;

                // Draw cell background
                let cell_rect = D2D_RECT_F {
                    left: cx + 2.0,
                    top: cy + 2.0,
                    right: cx + m.cell_w - 2.0,
                    bottom: cy + m.cell_h - 2.0,
                };

                if idx == self.selected {
                    rt.FillRectangle(&cell_rect, &sel_brush);
                } else {
                    rt.FillRectangle(&cell_rect, &bg_brush);
                }

                let is_video = filelist
                    .file_at(idx)
                    .is_some_and(|file| crate::filelist::is_video_file(&file.path));
                if is_video {
                    // Videos are never decoded: dark tile with a play triangle.
                    let tile = D2D_RECT_F {
                        left: thumb_x,
                        top: thumb_y,
                        right: thumb_x + m.thumb_size,
                        bottom: thumb_y + m.thumb_size,
                    };
                    rt.FillRectangle(&tile, &tile_brush);
                    let (cx, cy) = (thumb_x + m.thumb_size / 2.0, thumb_y + m.thumb_size / 2.0);
                    let half = m.thumb_size / 6.0;
                    if let Ok(geometry) = d2d_factory.CreatePathGeometry()
                        && let Ok(sink) = geometry.Open()
                    {
                        sink.BeginFigure(
                            windows_numerics::Vector2::new(cx - half * 0.7, cy - half),
                            D2D1_FIGURE_BEGIN_FILLED,
                        );
                        sink.AddLine(windows_numerics::Vector2::new(cx + half, cy));
                        sink.AddLine(windows_numerics::Vector2::new(cx - half * 0.7, cy + half));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        if sink.Close().is_ok() {
                            rt.FillGeometry(&geometry, &text_brush, None);
                        }
                    }
                }

                // Load thumbnail bitmap on demand
                if !is_video
                    && !self.cache.contains_key(&idx)
                    && let Some(file) = filelist.file_at(idx)
                    && let Ok(img) = image_loader.load_thumbnail(&file.path, m.thumb_size as u32)
                    && let Ok(bmp) = rt.CreateBitmapFromWicBitmap(&img.wic_bitmap, None)
                {
                    self.cache.insert(idx, bmp);
                }

                if self.cache.contains_key(&idx) {
                    self.recent.retain(|cached| *cached != idx);
                    self.recent.push_back(idx);
                    while self.recent.len() > MAX_CACHED_THUMBNAILS {
                        if let Some(oldest) = self.recent.pop_front() {
                            self.cache.remove(&oldest);
                        }
                    }
                }

                // Draw the thumbnail
                if let Some(bmp) = self.cache.get(&idx) {
                    let bmp_size = bmp.GetSize();
                    let scale = (m.thumb_size / bmp_size.width).min(m.thumb_size / bmp_size.height);
                    let draw_w = bmp_size.width * scale;
                    let draw_h = bmp_size.height * scale;
                    let ox = thumb_x + (m.thumb_size - draw_w) / 2.0;
                    let oy = thumb_y + (m.thumb_size - draw_h) / 2.0;

                    let dest = D2D_RECT_F {
                        left: ox,
                        top: oy,
                        right: ox + draw_w,
                        bottom: oy + draw_h,
                    };
                    rt.DrawBitmap(
                        bmp,
                        Some(&dest),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }

                // Draw filename label
                if let Some(file) = filelist.file_at(idx) {
                    let label = truncate_name(&file.name, 16);
                    let label_wide: Vec<u16> =
                        label.encode_utf16().chain(std::iter::once(0)).collect();
                    let label_rect = D2D_RECT_F {
                        left: cx,
                        top: cy + m.thumb_size + m.padding * 2.0 - 2.0,
                        right: cx + m.cell_w,
                        bottom: cy + m.cell_h,
                    };
                    rt.DrawText(
                        &label_wide[..label_wide.len() - 1],
                        &text_format,
                        &label_rect,
                        &text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            rt.EndDraw(None, None)?;
        }
        Ok(())
    }

    /// Determine which thumbnail was clicked. Returns file index.
    pub fn handle_click(&self, x: f32, y: f32, viewport_w: f32) -> Option<usize> {
        let m = self.metrics();
        let cols = self.cols(viewport_w);
        let abs_y = y + self.scroll_y;

        let col = (x / m.cell_w) as usize;
        let row = (abs_y / m.cell_h) as usize;

        if col >= cols {
            return None;
        }

        let idx = row * cols + col;
        Some(idx)
    }

    /// Scroll by a delta amount (positive = scroll down)
    pub fn scroll(&mut self, delta: f32, file_count: usize, viewport_w: f32, viewport_h: f32) {
        self.scroll_y += delta;
        let max_scroll = (self.total_height(file_count, viewport_w) - viewport_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
    }
}

fn truncate_name(name: &str, max_chars: usize) -> String {
    let mut chars = name.chars();
    let truncated: String = chars.by_ref().take(max_chars - 1).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_name_preserves_short_names() {
        assert_eq!(truncate_name("photo.jpg", 16), "photo.jpg");
    }

    #[test]
    fn truncate_name_adds_ellipsis() {
        assert_eq!(truncate_name("a-very-long-name.jpg", 10), "a-very-lo…");
    }

    #[test]
    fn thumbnail_grid_metrics_and_scroll_are_bounded() {
        let view = ThumbnailView::new(false);
        assert_eq!(view.cols_for(300.0), 2);
        assert_eq!(view.total_height(10, 300.0), 790.0);

        let mut view = ThumbnailView::new(false);
        view.scroll(-500.0, 10, 300.0, 200.0);
        assert_eq!(view.scroll_y, 0.0);
        view.scroll(10_000.0, 10, 300.0, 200.0);
        assert_eq!(view.scroll_y, 590.0);
    }

    #[test]
    fn thumbnail_click_maps_to_index() {
        let view = ThumbnailView::new(false);
        assert_eq!(view.handle_click(10.0, 10.0, 300.0), Some(0));
        assert_eq!(view.handle_click(150.0, 10.0, 300.0), Some(1));
        assert_eq!(view.handle_click(500.0, 10.0, 300.0), None);
    }

    #[test]
    fn thumbnail_grid_with_no_files_has_no_height_or_scroll() {
        let mut view = ThumbnailView::new(false);
        assert_eq!(view.total_height(0, 300.0), 0.0);
        view.scroll(100.0, 0, 300.0, 200.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn thumbnail_grid_narrow_viewport_keeps_one_column() {
        let view = ThumbnailView::new(false);
        assert_eq!(view.cols_for(0.0), 1);
        assert_eq!(view.cols_for(50.0), 1);
        // 3 files in one column: 3 rows of 158 px.
        assert_eq!(view.total_height(3, 50.0), 474.0);
    }

    #[test]
    fn thumbnail_scroll_stays_at_zero_when_content_fits() {
        let mut view = ThumbnailView::new(false);
        view.scroll(50.0, 2, 300.0, 1000.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn index_mode_uses_smaller_cells() {
        let view = ThumbnailView::new(true);
        // Index cells are 92 x 110 px.
        assert_eq!(view.cols_for(300.0), 3);
        assert_eq!(view.total_height(7, 300.0), 330.0);
        assert_eq!(view.handle_click(95.0, 115.0, 300.0), Some(4));
    }

    #[test]
    fn thumbnail_click_accounts_for_scroll() {
        let mut view = ThumbnailView::new(false);
        view.scroll(160.0, 10, 300.0, 200.0);
        assert_eq!(view.handle_click(10.0, 10.0, 300.0), Some(2));
    }

    #[test]
    fn thumbnail_click_past_last_row_is_left_to_the_caller() {
        // handle_click does not know the file count; callers check the
        // index against the list length.
        let view = ThumbnailView::new(false);
        assert_eq!(view.handle_click(10.0, 10_000.0, 300.0), Some(126));
        // The gap right of the last column is not a cell.
        assert_eq!(view.handle_click(290.0, 10.0, 300.0), None);
    }
}
