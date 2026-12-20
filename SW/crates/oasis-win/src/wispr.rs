//! Take the text Wispr Flow is about to paste, so OASIS can use it instead of Parakeet's.
//!
//! Wispr Flow has no API. It puts each finished dictation on the clipboard, then sends Ctrl+V (found
//! with `examples/wispr_probe.rs`, 2026-12-17: the clipboard owner is `Wispr Flow Helper.exe`, the
//! injected keys follow in about 50 ms, and its own clipboard comes back in about 500 ms). So, while
//! [`listen_always`] is on (Wispr Flow is the chosen speech source):
//!
//! 1. A clipboard write by Wispr Flow is read as the text ([`take_text`]).
//! 2. A key hook swallows the Ctrl+V that Wispr Flow then sends, so nothing is typed. Only a V key
//!    from another program (not stamped with `input::OASIS_KEY_TAG`) in the next moment is swallowed;
//!    OASIS's own paste, and the user's own typing, are never touched.
//!
//! OASIS presses Wispr Flow's key ([`hold_talk`]) only while the talk button is held or locked by a
//! double-click, never on a click (owner 2026-12-17). Off, the bridge does nothing and Wispr Flow types
//! as it always does.

#![allow(unsafe_code)]

use core::ptr::{null, null_mut};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardOwner, OpenClipboard,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, SetWindowsHookExW, KBDLLHOOKSTRUCT,
    MSG, WH_KEYBOARD_LL,
};

use crate::input::{send_key, KeyEvent, OASIS_KEY_TAG};

const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_KEYUP: usize = 0x0101;
const CF_UNICODETEXT: u32 = 13;
const LLKHF_INJECTED: u32 = 0x10;
const VK_V: u32 = 0x56;
/// How long after Wispr Flow's clipboard write its Ctrl+V can still be swallowed (it came after ~50 ms).
const SWALLOW_MS: u64 = 400;

/// Tick (ms) until which an injected V key from another program is swallowed. 0: none.
static SWALLOW_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Wispr Flow is the chosen speech source: its dictations are taken.
static ALWAYS: AtomicBool = AtomicBool::new(false);
static TEXTS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// The last text Wispr Flow put on the clipboard, until its own restore of the user's clipboard.
static LAST: Mutex<Option<String>> = Mutex::new(None);
static START: Once = Once::new();
/// When OASIS last let go of Wispr Flow's talk key ([`take_released`]).
static RELEASED: Mutex<Option<Instant>> = Mutex::new(None);

fn now() -> u64 {
    // SAFETY: no arguments, no preconditions.
    unsafe { GetTickCount64() }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Whether the Wispr Flow app is installed for this user.
pub fn installed() -> bool {
    std::env::var_os("LOCALAPPDATA").is_some_and(|d| std::path::Path::new(&d).join("WisprFlow").join("Wispr Flow.exe").exists())
}

fn start() {
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("oasis-wispr".into()).spawn(listen);
    });
}

/// Take Wispr Flow's dictations (`true`) or leave them to paste (`false`). Cheap to call often.
pub fn listen_always(on: bool) {
    let on = on && installed();
    if on {
        start();
    }
    ALWAYS.store(on, Ordering::Relaxed);
}

/// Press (`down`) or let go of Wispr Flow's talk key, `keys` in press order (let go in reverse).
pub fn hold_talk(keys: &[u16], down: bool) {
    let mut order: Vec<u16> = keys.to_vec();
    if !down {
        order.reverse();
    }
    for vk in order {
        let _ = send_key(KeyEvent { vk, release: !down, scancode_only: false, extended: false });
    }
    if !down {
        *RELEASED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}

/// When OASIS last let go of the talk key, once: the next Wispr Flow text is timed from it.
// shortcut: a let-go that brought no text times the next one said with Wispr Flow's own key; fine for a log number.
pub fn take_released() -> Option<Instant> {
    RELEASED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The text on the clipboard, once it is the user's own: for a few moments after a Wispr Flow dictation
/// it holds that dictation, and Wispr Flow puts the earlier clipboard back about half a second later.
/// `None` when it holds no text, or still the dictation after 1.5 s.
pub fn clipboard_text_settled() -> Option<String> {
    for _ in 0..15 {
        let now = crate::clipboard::get_text();
        let ours = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if now.is_none() || now != ours {
            return now;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// The oldest Wispr Flow text not yet taken, if any.
pub fn take_text() -> Option<String> {
    TEXTS.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

fn clipboard_owner_is_wispr() -> bool {
    // SAFETY: plain Win32 queries; the process handle is checked and closed.
    unsafe {
        let hwnd = GetClipboardOwner();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok != 0 && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase().contains("wispr")
    }
}

fn clipboard_text(hwnd: HWND) -> Option<String> {
    // SAFETY: the clipboard is opened and closed here; the locked memory is read only up to its NUL.
    unsafe {
        let opened = (0..10).any(|_| {
            let ok = OpenClipboard(hwnd) != 0;
            if !ok {
                std::thread::sleep(Duration::from_millis(10));
            }
            ok
        });
        if !opened {
            return None;
        }
        let mut out = None;
        let h = GetClipboardData(CF_UNICODETEXT);
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(core::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL, lParam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lp as *const KBDLLHOOKSTRUCT) };
        let others = k.flags & LLKHF_INJECTED != 0 && k.dwExtraInfo != OASIS_KEY_TAG;
        if others && k.vkCode == VK_V && now() < SWALLOW_UNTIL.load(Ordering::Relaxed) {
            if wp == WM_KEYUP {
                SWALLOW_UNTIL.store(0, Ordering::Relaxed); // the pair is complete
            }
            return 1;
        }
    }
    // SAFETY: forwarding the unchanged hook arguments.
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

fn listen() {
    // SAFETY: a message-only window, a clipboard listener and a keyboard hook on this thread, then its message loop.
    unsafe {
        let hwnd = CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 0, 0, (-3isize) as HWND, null_mut(), null_mut(), null());
        if hwnd.is_null() || AddClipboardFormatListener(hwnd) == 0 {
            return;
        }
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(null()), 0).is_null() {
            return;
        }
        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_CLIPBOARDUPDATE && ALWAYS.load(Ordering::Relaxed) && clipboard_owner_is_wispr() {
                SWALLOW_UNTIL.store(now() + SWALLOW_MS, Ordering::Relaxed);
                if let Some(text) = clipboard_text(hwnd).filter(|t| !t.trim().is_empty()) {
                    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
                    TEXTS.lock().unwrap_or_else(|e| e.into_inner()).push_back(text);
                }
            }
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn letting_go_of_the_talk_key_is_timed_once() {
        super::hold_talk(&[], false); // no keys: nothing is pressed on the test PC
        assert!(super::take_released().is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1)));
        assert!(super::take_released().is_none(), "one text per let-go");
    }
}
