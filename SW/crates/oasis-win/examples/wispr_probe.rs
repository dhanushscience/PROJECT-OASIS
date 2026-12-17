//! Probe: what does Wispr Flow do when it pastes, and can OASIS take the text instead?
//!
//! `cargo run -p oasis-win --example wispr_probe -- log`    only logs clipboard changes and injected keys
//! `cargo run -p oasis-win --example wispr_probe -- block`  also swallows the injected Ctrl+V after a Wispr clipboard write
//!
//! Stop with Ctrl+C. Throw-away test tool; the real bridge belongs in the engine.
#![cfg(windows)]
#![allow(unsafe_code)]

use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardOwner, OpenClipboard,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, SetWindowsHookExW,
    KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL,
};

const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const CF_UNICODETEXT: u32 = 13;
const LLKHF_INJECTED: u32 = 0x10;
const VK_V: u32 = 0x56;
const WINDOW_MS: u64 = 1500;

static BLOCK: AtomicBool = AtomicBool::new(false);
static BLOCK_UNTIL: AtomicU64 = AtomicU64::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn now() -> u64 {
    // SAFETY: no arguments, no preconditions.
    unsafe { GetTickCount64() }
}

fn owner_exe() -> String {
    // SAFETY: plain Win32 queries; every handle is checked and closed.
    unsafe {
        let hwnd = GetClipboardOwner();
        if hwnd.is_null() {
            return "(no owner)".into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return format!("(pid {pid}, no access)");
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return format!("(pid {pid})");
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn clipboard_text(hwnd: HWND) -> Option<String> {
    // SAFETY: clipboard opened and closed in this function; the locked memory is only read up to its NUL.
    unsafe {
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(hwnd) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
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
        if k.flags & LLKHF_INJECTED != 0 && (k.vkCode == VK_V || k.vkCode == 0x11 || k.vkCode == 0xA2) {
            let in_window = now() < BLOCK_UNTIL.load(Ordering::Relaxed);
            let swallow = BLOCK.load(Ordering::Relaxed) && in_window && k.vkCode == VK_V;
            println!("[{}] injected key vk=0x{:X} msg=0x{:X} in_window={} {}", now(), k.vkCode, wp, in_window, if swallow { "SWALLOWED" } else { "passed" });
            if swallow {
                return 1;
            }
        }
    }
    // SAFETY: forwarding the unchanged hook arguments.
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

fn main() {
    let block = std::env::args().nth(1).as_deref() == Some("block");
    BLOCK.store(block, Ordering::Relaxed);
    println!("wispr_probe mode={}  (Ctrl+C to stop)", if block { "BLOCK" } else { "LOG" });
    // SAFETY: standard message-only window + clipboard listener + keyboard hook on this thread, then a message loop.
    unsafe {
        let hwnd = CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 0, 0, (-3isize) as HWND, null_mut(), null_mut(), null());
        assert!(!hwnd.is_null(), "window failed");
        assert!(AddClipboardFormatListener(hwnd) != 0, "clipboard listener failed");
        let hk = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(null()), 0);
        assert!(!hk.is_null(), "hook failed");
        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_CLIPBOARDUPDATE {
                let exe = owner_exe();
                let wispr = exe.to_lowercase().contains("wispr");
                if wispr && block {
                    BLOCK_UNTIL.store(now() + WINDOW_MS, Ordering::Relaxed);
                }
                let text = clipboard_text(hwnd);
                println!("[{}] clipboard changed by {exe}{} text={:?}", now(), if wispr { "  <== WISPR" } else { "" }, text);
            }
            DispatchMessageW(&msg);
        }
    }
}
