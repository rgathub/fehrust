use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::app::AppState;
use crate::window;

pub const IDM_NEXT: u16 = 1001;
pub const IDM_PREV: u16 = 1002;
pub const IDM_ZOOM_IN: u16 = 1003;
pub const IDM_ZOOM_OUT: u16 = 1004;
pub const IDM_FIT_WINDOW: u16 = 1005;
pub const IDM_ACTUAL_SIZE: u16 = 1006;
pub const IDM_ROTATE_CW: u16 = 1007;
pub const IDM_ROTATE_CCW: u16 = 1008;
pub const IDM_FLIP_H: u16 = 1009;
pub const IDM_FLIP_V: u16 = 1010;
pub const IDM_FULLSCREEN: u16 = 1011;
pub const IDM_TOGGLE_INFO: u16 = 1012;
pub const IDM_DELETE_LIST: u16 = 1013;
pub const IDM_QUIT: u16 = 1014;
pub const IDM_WALLPAPER: u16 = 1015;
pub const IDM_SAVE: u16 = 1016;
pub const IDM_DELETE_DISK: u16 = 1017;
pub const IDM_MOVE: u16 = 1018;

/// In thumbnail mode no single image is shown, so commands that act on "the
/// current image" would hit a file other than the selected tile. Only these
/// commands work there; the menu greys out the rest.
fn allowed_in_thumbnails(id: u16) -> bool {
    matches!(id, IDM_FULLSCREEN | IDM_QUIT)
}

pub fn show_context_menu(hwnd: HWND, thumbnails: bool) {
    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) => m,
            Err(_) => return,
        };

        let items: &[(u16, &str)] = &[
            (IDM_NEXT, "Next\tSpace"),
            (IDM_PREV, "Previous\tBackspace"),
            (0, ""),
            (IDM_ZOOM_IN, "Zoom In\t+"),
            (IDM_ZOOM_OUT, "Zoom Out\t-"),
            (IDM_FIT_WINDOW, "Fit to Window\t*"),
            (IDM_ACTUAL_SIZE, "Actual Size (100%)\t0"),
            (0, ""),
            (IDM_ROTATE_CW, "Rotate CW\t>"),
            (IDM_ROTATE_CCW, "Rotate CCW\t<"),
            (IDM_FLIP_H, "Flip Horizontal\t\\"),
            (IDM_FLIP_V, "Flip Vertical\t/"),
            (0, ""),
            (IDM_FULLSCREEN, "Toggle Fullscreen\tF11"),
            (IDM_TOGGLE_INFO, "Toggle Info\ti"),
            (0, ""),
            (IDM_SAVE, "Save Copy\ts"),
            (IDM_WALLPAPER, "Set as Wallpaper\tw"),
            (0, ""),
            (IDM_DELETE_LIST, "Delete from List\tDel"),
            (IDM_DELETE_DISK, "Delete File\tE"),
            (IDM_MOVE, "Move to Directory\tm"),
            (IDM_QUIT, "Quit\tQ"),
        ];

        for &(id, text) in items {
            if id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            } else {
                let text_wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                let flags = if thumbnails && !allowed_in_thumbnails(id) {
                    MF_STRING | MF_GRAYED
                } else {
                    MF_STRING
                };
                let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(text_wide.as_ptr()));
            }
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);

        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), hwnd, None);
        let _ = DestroyMenu(menu);
    }
}

pub fn handle_menu_command(state: &mut AppState, hwnd: HWND, cmd: u16) {
    // While the -r scan runs no file is shown; only Quit acts.
    if state.scanning && cmd != IDM_QUIT {
        return;
    }
    if state.thumbnail_view.is_some() && !allowed_in_thumbnails(cmd) {
        return;
    }
    match cmd {
        IDM_NEXT => {
            state.navigate_next();
            window::invalidate(hwnd);
        }
        IDM_PREV => {
            state.navigate_prev();
            window::invalidate(hwnd);
        }
        IDM_ZOOM_IN => {
            state.zoom = (state.zoom * 1.15).min(crate::transforms::ZOOM_MAX);
            window::invalidate(hwnd);
        }
        IDM_ZOOM_OUT => {
            state.zoom = (state.zoom / 1.15).max(crate::transforms::ZOOM_MIN);
            window::invalidate(hwnd);
        }
        IDM_FIT_WINDOW => {
            state.zoom_to_fit();
            window::invalidate(hwnd);
        }
        IDM_ACTUAL_SIZE => {
            state.zoom = 1.0;
            state.pan_x = 0.0;
            state.pan_y = 0.0;
            window::invalidate(hwnd);
        }
        IDM_ROTATE_CW => {
            state.rotation = (state.rotation + 90.0) % 360.0;
            window::invalidate(hwnd);
        }
        IDM_ROTATE_CCW => {
            state.rotation = (state.rotation - 90.0 + 360.0) % 360.0;
            window::invalidate(hwnd);
        }
        IDM_FLIP_H => {
            state.flip_h = !state.flip_h;
            window::invalidate(hwnd);
        }
        IDM_FLIP_V => {
            state.flip_v = !state.flip_v;
            window::invalidate(hwnd);
        }
        IDM_FULLSCREEN => {
            window::toggle_fullscreen(hwnd, &mut state.is_fullscreen, &mut state.saved_rect);
            window::invalidate(hwnd);
        }
        IDM_TOGGLE_INFO => {
            state.options.draw_info = !state.options.draw_info;
            state.refresh_video_overlay();
            window::invalidate(hwnd);
        }
        IDM_DELETE_LIST => {
            state.remove_current_from_list(hwnd);
        }
        IDM_DELETE_DISK => {
            state.delete_current_from_disk(hwnd);
        }
        IDM_MOVE => {
            state.move_current_to_directory(hwnd);
        }
        IDM_WALLPAPER => {
            if let Some(file) = state.filelist.current() {
                let path = file.path.clone();
                let mode = state.options.wallpaper_mode();
                match crate::wallpaper::set_wallpaper(&path, mode) {
                    Ok(()) => {}
                    Err(e) => eprintln!("Failed to set wallpaper: {e}"),
                }
            }
        }
        IDM_SAVE => state.save_copy(),
        IDM_QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_mode_allows_no_command_that_acts_on_a_file() {
        for id in [
            IDM_NEXT,
            IDM_PREV,
            IDM_DELETE_LIST,
            IDM_DELETE_DISK,
            IDM_MOVE,
            IDM_SAVE,
            IDM_WALLPAPER,
            IDM_ROTATE_CW,
            IDM_ZOOM_IN,
        ] {
            assert!(!allowed_in_thumbnails(id), "{id}");
        }
        assert!(allowed_in_thumbnails(IDM_QUIT));
        assert!(allowed_in_thumbnails(IDM_FULLSCREEN));
    }
}
