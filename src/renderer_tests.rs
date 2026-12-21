use super::*;

#[test]
fn multiply_identity() {
    let id = windows_numerics::Matrix3x2::identity();
    let result = multiply_matrix3x2(id, id);
    assert_eq!(result.m11, 1.0);
    assert_eq!(result.m12, 0.0);
    assert_eq!(result.m21, 0.0);
    assert_eq!(result.m22, 1.0);
    assert_eq!(result.m31, 0.0);
    assert_eq!(result.m32, 0.0);
}

#[test]
fn multiply_with_identity() {
    let a = windows_numerics::Matrix3x2 {
        m11: 2.0,
        m12: 3.0,
        m21: 4.0,
        m22: 5.0,
        m31: 6.0,
        m32: 7.0,
    };
    let id = windows_numerics::Matrix3x2::identity();
    let result = multiply_matrix3x2(a, id);
    assert_eq!(result.m11, 2.0);
    assert_eq!(result.m12, 3.0);
    assert_eq!(result.m21, 4.0);
    assert_eq!(result.m22, 5.0);
    assert_eq!(result.m31, 6.0);
    assert_eq!(result.m32, 7.0);
}

#[test]
fn multiply_known_values() {
    let a = windows_numerics::Matrix3x2 {
        m11: 1.0,
        m12: 2.0,
        m21: 3.0,
        m22: 4.0,
        m31: 5.0,
        m32: 6.0,
    };
    let b = windows_numerics::Matrix3x2 {
        m11: 7.0,
        m12: 8.0,
        m21: 9.0,
        m22: 10.0,
        m31: 11.0,
        m32: 12.0,
    };
    let result = multiply_matrix3x2(a, b);
    assert_eq!(result.m11, 25.0);
    assert_eq!(result.m12, 28.0);
    assert_eq!(result.m21, 57.0);
    assert_eq!(result.m22, 64.0);
    assert_eq!(result.m31, 100.0);
    assert_eq!(result.m32, 112.0);
}

/// A hidden top-level window for a render target; destroyed on drop.
struct HiddenWindow(HWND);

impl HiddenWindow {
    fn new() -> Self {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("STATIC"),
                windows::core::w!("fehrust renderer test"),
                WS_POPUP,
                0,
                0,
                64,
                48,
                None,
                None,
                None,
                None,
            )
        }
        .expect("create hidden window");
        Self(hwnd)
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
        }
    }
}

fn render_plain(renderer: &Renderer) -> Result<()> {
    renderer.render(1.0, 0.0, 0.0, 0.0, false, false, false, "", false, "", 1.0)
}

#[test]
fn rendering_without_a_window_does_nothing() {
    let mut renderer = Renderer::new().unwrap();
    assert!(renderer.render_target().is_none());
    render_plain(&renderer).unwrap();
    // No bitmap yet: a frame update is ignored, not an error.
    renderer.update_bitmap(&[0; 16]).unwrap();
    renderer.resize(10, 10).unwrap();
}

#[test]
fn draws_an_image_with_every_transform_and_overlay() {
    let window = HiddenWindow::new();
    let loader = crate::image_loader::ImageLoader::new().unwrap();
    let image = loader
        .load(std::path::Path::new("tests/fixtures/no_orientation.jpg"))
        .unwrap();
    let mut renderer = Renderer::new().unwrap();
    renderer.create_render_target(window.0, 64, 48).unwrap();
    renderer.load_bitmap(&image, loader.wic_factory()).unwrap();

    for rotation in [0.0, 90.0, 180.0, 270.0] {
        for (flip_h, flip_v) in [(false, false), (true, false), (false, true)] {
            renderer
                .render(
                    1.5,
                    4.0,
                    -3.0,
                    rotation,
                    flip_h,
                    flip_v,
                    true,
                    "name.jpg",
                    true,
                    "line one\nline two",
                    1.25,
                )
                .unwrap();
        }
    }
    renderer.resize(80, 60).unwrap();
    render_plain(&renderer).unwrap();
}

#[test]
fn frame_updates_must_match_the_bitmap_size() {
    let window = HiddenWindow::new();
    let loader = crate::image_loader::ImageLoader::new().unwrap();
    // 32x16 pixels, 4 bytes each.
    let image = loader
        .load(std::path::Path::new("tests/fixtures/no_orientation.jpg"))
        .unwrap();
    let mut renderer = Renderer::new().unwrap();
    renderer.create_render_target(window.0, 64, 48).unwrap();
    renderer.load_bitmap(&image, loader.wic_factory()).unwrap();

    renderer.update_bitmap(&vec![0x80; 32 * 16 * 4]).unwrap();
    assert!(renderer.update_bitmap(&vec![0; 32 * 16 * 4 - 1]).is_err());
    assert!(renderer.update_bitmap(&[]).is_err());

    renderer.clear_bitmap();
    renderer.update_bitmap(&[]).unwrap();
    render_plain(&renderer).unwrap();
}

#[test]
fn a_recreated_target_drops_the_old_bitmap() {
    let window = HiddenWindow::new();
    let loader = crate::image_loader::ImageLoader::new().unwrap();
    let image = loader
        .load(std::path::Path::new("tests/fixtures/test_1x1.png"))
        .unwrap();
    let mut renderer = Renderer::new().unwrap();
    renderer.create_render_target(window.0, 64, 48).unwrap();
    renderer.load_bitmap(&image, loader.wic_factory()).unwrap();
    renderer.recreate_render_target(window.0, 64, 48).unwrap();
    assert!(renderer.render_target().is_some());
    // The bitmap belonged to the old target, so updates are now ignored.
    renderer.update_bitmap(&[]).unwrap();
    render_plain(&renderer).unwrap();
}
