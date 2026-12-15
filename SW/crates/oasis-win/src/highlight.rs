//! A coloured frame drawn around a screen rectangle for a moment, so the user sees what screen
//! control acts on. It never takes focus or clicks: the windows are see-through to the mouse.

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes,
    ShowWindow, TranslateMessage, LWA_ALPHA, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Frame width in pixels.
const THICK: i32 = 4;
/// OASIS orange, as 0x00BBGGRR.
const COLOUR: u32 = 0x0000_8CFF;

/// The four bars of a frame around `rect` (left, top, right, bottom): x, y, width, height each.
fn bars(rect: (i32, i32, i32, i32)) -> [(i32, i32, i32, i32); 4] {
    let (l, t, r, b) = rect;
    let w = r - l + 2 * THICK;
    [(l - THICK, t - THICK, w, THICK), (l - THICK, b, w, THICK), (l - THICK, t, THICK, b - t), (r, t, THICK, b - t)]
}

/// Show a frame around `rect` for `time`, on its own thread; returns at once.
pub fn flash(rect: (i32, i32, i32, i32), time: Duration) {
    std::thread::spawn(move || show(rect, time));
}

#[allow(unsafe_code)]
fn show(rect: (i32, i32, i32, i32), time: Duration) {
    let class: Vec<u16> = "OasisScreenHighlight\0".encode_utf16().collect();
    // SAFETY: plain Win32 calls with valid arguments; the windows are made, shown and destroyed on
    // this one thread, which pumps their messages meanwhile.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            hbrBackground: CreateSolidBrush(COLOUR),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc); // fails harmlessly when already registered
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let windows: Vec<HWND> = bars(rect)
            .iter()
            .map(|&(x, y, w, h)| CreateWindowExW(ex, class.as_ptr(), std::ptr::null(), WS_POPUP, x, y, w, h, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null()))
            .filter(|h| !h.is_null())
            .collect();
        for &h in &windows {
            SetLayeredWindowAttributes(h, 0, 235, LWA_ALPHA);
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let until = Instant::now() + time;
        let mut msg: MSG = std::mem::zeroed();
        while Instant::now() < until {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        for h in windows {
            DestroyWindow(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_sits_just_outside_the_rectangle() {
        let [top, bottom, left, right] = bars((100, 200, 300, 260));
        assert_eq!(top, (96, 196, 208, 4));
        assert_eq!(bottom, (96, 260, 208, 4));
        assert_eq!(left, (96, 200, 4, 60));
        assert_eq!(right, (300, 200, 4, 60));
    }
}
