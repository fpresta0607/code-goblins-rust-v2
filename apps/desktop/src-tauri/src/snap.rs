#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::{GetClientRect, HTMAXBUTTON, WM_NCHITTEST},
    },
};

fn over_maximize(from_right: i32, top: i32, dpi: u32) -> bool {
    let scale = |value| (value * dpi as i32 + 48) / 96;
    from_right > scale(44) && from_right <= scale(84) && (scale(4)..scale(36)).contains(&top)
}

#[cfg(windows)]
unsafe extern "system" fn hit_test(
    window: HWND,
    message: u32,
    word: WPARAM,
    data: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCHITTEST {
        let mut point = POINT {
            x: data as i16 as i32,
            y: (data >> 16) as i16 as i32,
        };
        let mut client = RECT::default();
        unsafe {
            if ScreenToClient(window, &mut point) != 0
                && GetClientRect(window, &mut client) != 0
                && over_maximize(client.right - point.x, point.y, GetDpiForWindow(window))
            {
                return HTMAXBUTTON as LRESULT;
            }
        }
    }
    unsafe { DefSubclassProc(window, message, word, data) }
}

#[cfg(windows)]
pub fn install(window: HWND) -> std::io::Result<()> {
    if unsafe { SetWindowSubclass(window, Some(hit_test), 1, 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[test]
fn only_the_maximize_control_offers_snap_at_each_scale() {
    for (dpi, left, top, right, bottom) in [(96, 84, 4, 44, 36), (120, 105, 5, 55, 45)] {
        assert!(over_maximize(right + 1, top, dpi));
        assert!(over_maximize(left, bottom - 1, dpi));
        assert!(!over_maximize(left + 1, top, dpi));
        assert!(!over_maximize(right, top, dpi));
        assert!(!over_maximize(left - 1, top - 1, dpi));
        assert!(!over_maximize(left - 1, bottom, dpi));
    }
}
