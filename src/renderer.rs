use windows::{
    Win32::Foundation::*, Win32::Graphics::Direct2D::Common::*, Win32::Graphics::Direct2D::*,
    core::*,
};

use crate::image_loader::LoadedImage;

/// Overlay font sizes and bar height in DIPs; videos use the same values.
pub const INFO_FONT_SIZE: f32 = 13.0;
pub const FILENAME_FONT_SIZE: f32 = 14.0;
pub const FILENAME_BAR_HEIGHT: f32 = 24.0;

pub struct Renderer {
    factory: ID2D1Factory,
    dwrite_factory: windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    current_bitmap: Option<ID2D1Bitmap>,
    checker_light: Option<ID2D1SolidColorBrush>,
    checker_dark: Option<ID2D1SolidColorBrush>,
    overlay_background: Option<ID2D1SolidColorBrush>,
    overlay_text: Option<ID2D1SolidColorBrush>,
}

fn multiply_matrix3x2(
    a: windows_numerics::Matrix3x2,
    b: windows_numerics::Matrix3x2,
) -> windows_numerics::Matrix3x2 {
    windows_numerics::Matrix3x2 {
        m11: a.m11 * b.m11 + a.m12 * b.m21,
        m12: a.m11 * b.m12 + a.m12 * b.m22,
        m21: a.m21 * b.m11 + a.m22 * b.m21,
        m22: a.m21 * b.m12 + a.m22 * b.m22,
        m31: a.m31 * b.m11 + a.m32 * b.m21 + b.m31,
        m32: a.m31 * b.m12 + a.m32 * b.m22 + b.m32,
    }
}

impl Renderer {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite_factory = windows::Win32::Graphics::DirectWrite::DWriteCreateFactory(
                windows::Win32::Graphics::DirectWrite::DWRITE_FACTORY_TYPE_SHARED,
            )?;

            Ok(Self {
                factory,
                dwrite_factory,
                render_target: None,
                current_bitmap: None,
                checker_light: None,
                checker_dark: None,
                overlay_background: None,
                overlay_text: None,
            })
        }
    }

    pub fn create_render_target(&mut self, hwnd: HWND, width: u32, height: u32) -> Result<()> {
        unsafe {
            let render_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 0.0,
                dpiY: 0.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };

            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width, height },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };

            let rt = self
                .factory
                .CreateHwndRenderTarget(&render_props, &hwnd_props)?;

            self.checker_light = Some(rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.8,
                    g: 0.8,
                    b: 0.8,
                    a: 1.0,
                },
                None,
            )?);
            self.checker_dark = Some(rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.6,
                    g: 0.6,
                    b: 0.6,
                    a: 1.0,
                },
                None,
            )?);
            self.overlay_background = Some(rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.7,
                },
                None,
            )?);
            self.overlay_text = Some(rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?);
            self.render_target = Some(rt);
            Ok(())
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if let Some(rt) = &self.render_target {
            unsafe {
                rt.Resize(&D2D_SIZE_U { width, height })?;
            }
        }
        Ok(())
    }

    pub fn recreate_render_target(&mut self, hwnd: HWND, width: u32, height: u32) -> Result<()> {
        self.render_target = None;
        self.current_bitmap = None;
        self.checker_light = None;
        self.checker_dark = None;
        self.overlay_background = None;
        self.overlay_text = None;
        self.create_render_target(hwnd, width, height)
    }

    pub fn load_bitmap(
        &mut self,
        image: &LoadedImage,
        _wic_factory: &windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2,
    ) -> Result<()> {
        if let Some(rt) = &self.render_target {
            unsafe {
                let bitmap = rt.CreateBitmapFromWicBitmap(&image.wic_bitmap, None)?;
                self.current_bitmap = Some(bitmap);
            }
        }
        Ok(())
    }

    /// Replace the current bitmap's pixels with another frame of the same
    /// size (tightly packed 32bpp premultiplied BGRA).
    pub fn update_bitmap(&mut self, pixels: &[u8]) -> Result<()> {
        let Some(bitmap) = &self.current_bitmap else {
            return Ok(());
        };
        unsafe {
            let size = bitmap.GetPixelSize();
            let stride = size.width as usize * 4;
            if pixels.len() != stride * size.height as usize {
                return Err(Error::new(E_INVALIDARG, "frame size does not match bitmap"));
            }
            bitmap.CopyFromMemory(None, pixels.as_ptr().cast(), stride as u32)
        }
    }

    pub fn clear_bitmap(&mut self) {
        self.current_bitmap = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        zoom: f64,
        pan_x: f64,
        pan_y: f64,
        rotation: f64,
        flip_h: bool,
        flip_v: bool,
        draw_filename: bool,
        filename: &str,
        draw_info: bool,
        info_text: &str,
        dpi_scale: f32,
    ) -> Result<()> {
        let rt = match &self.render_target {
            Some(rt) => rt,
            None => return Ok(()),
        };

        unsafe {
            rt.BeginDraw();

            // Clear to black background
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            }));

            if let Some(bitmap) = &self.current_bitmap {
                let bmp_size = bitmap.GetSize();
                let rt_size = rt.GetSize();

                let img_w = bmp_size.width as f64 * zoom;
                let img_h = bmp_size.height as f64 * zoom;

                // Center image in window + pan offset
                let x = (rt_size.width as f64 - img_w) / 2.0 + pan_x;
                let y = (rt_size.height as f64 - img_h) / 2.0 + pan_y;

                let dest_rect = D2D_RECT_F {
                    left: x as f32,
                    top: y as f32,
                    right: (x + img_w) as f32,
                    bottom: (y + img_h) as f32,
                };

                // Build combined transform (flip + rotation)
                let needs_transform = flip_h || flip_v || rotation.abs() > 0.001;
                if needs_transform {
                    let cx = x + img_w / 2.0;
                    let cy = y + img_h / 2.0;
                    let mut transform = windows_numerics::Matrix3x2::identity();

                    if flip_h || flip_v {
                        let sx: f32 = if flip_h { -1.0 } else { 1.0 };
                        let sy: f32 = if flip_v { -1.0 } else { 1.0 };
                        let flip = windows_numerics::Matrix3x2 {
                            m11: sx,
                            m12: 0.0,
                            m21: 0.0,
                            m22: sy,
                            m31: if flip_h { 2.0 * cx as f32 } else { 0.0 },
                            m32: if flip_v { 2.0 * cy as f32 } else { 0.0 },
                        };
                        transform = multiply_matrix3x2(transform, flip);
                    }

                    if rotation.abs() > 0.001 {
                        let rot = windows_numerics::Matrix3x2::rotation_around(
                            rotation as f32,
                            windows_numerics::Vector2::new(cx as f32, cy as f32),
                        );
                        transform = multiply_matrix3x2(transform, rot);
                    }

                    rt.SetTransform(&transform);
                }

                // Checkerboard behind the image for transparency, drawn under
                // the same flip/rotation so it covers exactly the image.
                // Undo the transform even if the checkerboard fails, so it
                // can't leak into the next frame.
                if let Err(e) = self.draw_checkerboard(rt, &dest_rect) {
                    rt.SetTransform(&windows_numerics::Matrix3x2::identity());
                    return Err(e);
                }

                rt.DrawBitmap(
                    bitmap,
                    Some(&dest_rect),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );

                if needs_transform {
                    rt.SetTransform(&windows_numerics::Matrix3x2::identity());
                }
            }

            // Draw filename overlay (bottom bar)
            if draw_filename && !filename.is_empty() {
                self.draw_text_overlay(rt, filename, dpi_scale)?;
            }

            // Draw info overlay (bottom-left box, above the filename bar)
            if draw_info && !info_text.is_empty() {
                let bar = if draw_filename && !filename.is_empty() {
                    FILENAME_BAR_HEIGHT * dpi_scale
                } else {
                    0.0
                };
                self.draw_info_overlay(rt, info_text, dpi_scale, bar)?;
            }

            rt.EndDraw(None, None)?;
        }

        Ok(())
    }

    fn draw_checkerboard(&self, rt: &ID2D1HwndRenderTarget, rect: &D2D_RECT_F) -> Result<()> {
        unsafe {
            let light = self
                .checker_light
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Checkerboard resources are not initialized"))?;
            let dark = self
                .checker_dark
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Checkerboard resources are not initialized"))?;

            let cell_size = 16.0f32;
            let mut col = 0u32;
            let mut cx = rect.left;
            while cx < rect.right {
                let mut row = 0u32;
                let mut cy = rect.top;
                while cy < rect.bottom {
                    let brush = if (row + col).is_multiple_of(2) {
                        &light
                    } else {
                        &dark
                    };
                    let cell = D2D_RECT_F {
                        left: cx,
                        top: cy,
                        right: (cx + cell_size).min(rect.right),
                        bottom: (cy + cell_size).min(rect.bottom),
                    };
                    rt.FillRectangle(&cell, *brush);
                    cy += cell_size;
                    row += 1;
                }
                cx += cell_size;
                col += 1;
            }
        }
        Ok(())
    }

    fn draw_text_overlay(
        &self,
        rt: &ID2D1HwndRenderTarget,
        text: &str,
        dpi_scale: f32,
    ) -> Result<()> {
        unsafe {
            let rt_size = rt.GetSize();

            let bg_brush = self
                .overlay_background
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Overlay resources are not initialized"))?;
            let text_brush = self
                .overlay_text
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Overlay resources are not initialized"))?;

            let text_wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let font_name: Vec<u16> = "Consolas\0".encode_utf16().collect();

            let text_format = self.dwrite_factory.CreateTextFormat(
                PCWSTR(font_name.as_ptr()),
                None,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STRETCH_NORMAL,
                FILENAME_FONT_SIZE * dpi_scale,
                PCWSTR(w!("en-us").as_ptr()),
            )?;

            let bar_height = FILENAME_BAR_HEIGHT * dpi_scale;
            let bar_y = rt_size.height - bar_height;

            let bg_rect = D2D_RECT_F {
                left: 0.0,
                top: bar_y,
                right: rt_size.width,
                bottom: rt_size.height,
            };
            rt.FillRectangle(&bg_rect, bg_brush);

            let text_rect = D2D_RECT_F {
                left: 6.0,
                top: bar_y + 3.0,
                right: rt_size.width - 6.0,
                bottom: rt_size.height,
            };
            rt.DrawText(
                &text_wide[..text_wide.len() - 1],
                &text_format,
                &text_rect,
                text_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );

            Ok(())
        }
    }

    fn draw_info_overlay(
        &self,
        rt: &ID2D1HwndRenderTarget,
        text: &str,
        dpi_scale: f32,
        bottom_reserved: f32,
    ) -> Result<()> {
        unsafe {
            let bg_brush = self
                .overlay_background
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Overlay resources are not initialized"))?;
            let text_brush = self
                .overlay_text
                .as_ref()
                .ok_or_else(|| Error::new(E_FAIL, "Overlay resources are not initialized"))?;

            let font_name: Vec<u16> = "Consolas\0".encode_utf16().collect();
            let text_format = self.dwrite_factory.CreateTextFormat(
                PCWSTR(font_name.as_ptr()),
                None,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE_NORMAL,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STRETCH_NORMAL,
                INFO_FONT_SIZE * dpi_scale,
                PCWSTR(w!("en-us").as_ptr()),
            )?;

            let text_wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let rt_size = rt.GetSize();
            let max_width = (rt_size.width * 0.5).max(300.0);

            let text_layout = self.dwrite_factory.CreateTextLayout(
                &text_wide[..text_wide.len() - 1],
                &text_format,
                max_width,
                rt_size.height,
            )?;

            let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
            text_layout.GetMetrics(&mut metrics)?;

            let padding = 8.0f32;
            let box_width = metrics.width + padding * 2.0;
            let box_height = metrics.height + padding * 2.0;

            let bottom = rt_size.height - bottom_reserved;
            let top = (bottom - box_height).max(0.0);
            let bg_rect = D2D_RECT_F {
                left: 0.0,
                top,
                right: box_width,
                bottom,
            };
            rt.FillRectangle(&bg_rect, bg_brush);

            let text_rect = D2D_RECT_F {
                left: padding,
                top: top + padding,
                right: box_width - padding,
                bottom,
            };
            rt.DrawText(
                &text_wide[..text_wide.len() - 1],
                &text_format,
                &text_rect,
                text_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );

            Ok(())
        }
    }

    pub fn render_target(&self) -> Option<&ID2D1HwndRenderTarget> {
        self.render_target.as_ref()
    }
}

#[cfg(test)]
#[path = "renderer_tests.rs"]
mod tests;
