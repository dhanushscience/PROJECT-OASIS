//! OASIS's pointer character (owner's `Cursor.svg`, 2026-12-16): an arrow with a round face. It
//! glides from the real pointer to what screen control acts on, its eyes looking where it goes;
//! on landing it looks at the tip and blinks, then waits there a moment. It never takes focus or
//! clicks: its window is see-through to the mouse.
//!
//! The picture is drawn here from the SVG's shapes (no SVG library): the arrow path flattened to
//! a polygon, circles and ellipses, 3×3 samples a pixel for smooth edges.

use std::time::{Duration, Instant};

/// Screen pixels per SVG unit.
const SCALE: f64 = 0.3;
/// The part of the SVG drawn (nothing lies above or left of it).
const ORIGIN: (f64, f64) = (40.0, 40.0);
const SIZE: (f64, f64) = (169.0, 164.0);
/// The arrow's tip in SVG units: the point that lands on the target.
const TIP: (f64, f64) = (50.2, 50.2);
/// The arrow outline: start, then cubic curves and lines, from the SVG path.
const START: (f64, f64) = (48.4189, 58.733);
enum Seg {
    Line((f64, f64)),
    Cubic((f64, f64), (f64, f64), (f64, f64)),
}
const PATH: [Seg; 7] = [
    Seg::Cubic((45.979, 52.2875), (52.2875, 45.979), (58.733, 48.4189)),
    Seg::Line((163.404, 88.0415)),
    Seg::Cubic((166.484, 89.2073), (165.75, 94.3742), (162.485, 94.8055)),
    Seg::Cubic((148.027, 96.7159), (126.705, 101.309), (114.13, 112.263)),
    Seg::Cubic((101.414, 123.341), (96.522, 146.141), (94.6414, 161.689)),
    Seg::Cubic((94.2423, 164.988), (88.9446, 165.79), (87.7679, 162.682)),
    Seg::Line(START),
];
/// The arrow's black edge, inside its outline (the SVG's 10-wide stroke masked to the shape).
const EDGE: f64 = 5.0;
const FACE: ((f64, f64), f64) = ((158.484, 153.396), 50.0);
const EYES: [(f64, f64); 2] = [(137.427, 140.859), (170.56, 140.859)];
const EYE_R: (f64, f64) = (5.076, 12.536);
/// How far the eyes move to look somewhere, in SVG units.
const LOOK: (f64, f64) = (10.0, 8.0);
/// How long the glide from the real pointer takes, and when the blink comes after landing.
const GLIDE: Duration = Duration::from_millis(380);
const BLINK_AT: Duration = Duration::from_millis(160);
const BLINK_FOR: Duration = Duration::from_millis(130);
/// A soft shadow under the character, so its light face stands out on a white page (owner
/// 2026-12-16): pixels of room around the picture, the shadow's offset, blur and strength.
const PAD: usize = 6;
const SHADOW_OFFSET: (usize, usize) = (1, 2);
const SHADOW_BLUR: usize = 2;
const SHADOW_ALPHA: f64 = 0.55;

/// The arrow outline as a polygon.
fn outline() -> Vec<(f64, f64)> {
    let mut out = vec![START];
    let mut at = START;
    for seg in &PATH {
        match *seg {
            Seg::Line(p) => out.push(p),
            Seg::Cubic(a, b, c) => {
                for i in 1..=12 {
                    let t = i as f64 / 12.0;
                    let u = 1.0 - t;
                    let f = |p0: f64, p1: f64, p2: f64, p3: f64| u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
                    out.push((f(at.0, a.0, b.0, c.0), f(at.1, a.1, b.1, c.1)));
                }
                at = c;
                continue;
            }
        }
        at = *out.last().unwrap_or(&at);
    }
    out
}

fn inside(poly: &[(f64, f64)], p: (f64, f64)) -> bool {
    let mut odd = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
        j = i;
    }
    odd
}

fn edge_distance(poly: &[(f64, f64)], p: (f64, f64)) -> f64 {
    let mut best = f64::MAX;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[j], poly[i]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        let t = if len > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
        let (x, y) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
        best = best.min(x * x + y * y);
        j = i;
    }
    best.sqrt()
}

/// The character's size in pixels.
fn pixels() -> (usize, usize) {
    ((SIZE.0 * SCALE).ceil() as usize, (SIZE.1 * SCALE).ceil() as usize)
}

/// The window's size in pixels: the character with room for its shadow.
fn canvas() -> (usize, usize) {
    let (w, h) = pixels();
    (w + 2 * PAD, h + 2 * PAD)
}

/// One box-blur pass over `v` (`w`×`h`), along rows or along columns.
fn box_blur(v: &[f64], w: usize, h: usize, horizontal: bool) -> Vec<f64> {
    let r = SHADOW_BLUR as isize;
    let mut out = vec![0.0; v.len()];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0;
            for k in -r..=r {
                let (sx, sy) = if horizontal { (x as isize + k, y as isize) } else { (x as isize, y as isize + k) };
                if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                    sum += v[sy as usize * w + sx as usize];
                }
            }
            out[y * w + x] = sum / (2 * r + 1) as f64;
        }
    }
    out
}

/// The character (`w`×`h`, premultiplied BGRA) on the canvas, over its blurred black shadow.
fn with_shadow(picture: &[u32], w: usize, h: usize) -> Vec<u32> {
    let (cw, ch) = canvas();
    let mut mask = vec![0.0; cw * ch];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x + PAD + SHADOW_OFFSET.0, y + PAD + SHADOW_OFFSET.1);
            if sx < cw && sy < ch {
                mask[sy * cw + sx] = f64::from(picture[y * w + x] >> 24) / 255.0;
            }
        }
    }
    for _ in 0..2 {
        mask = box_blur(&box_blur(&mask, cw, ch, true), cw, ch, false);
    }
    let mut out = vec![0u32; cw * ch];
    for (i, m) in mask.iter().enumerate() {
        let (x, y) = (i % cw, i / cw);
        let front = (x >= PAD && y >= PAD && x - PAD < w && y - PAD < h).then(|| picture[(y - PAD) * w + x - PAD]).unwrap_or(0);
        let fa = f64::from(front >> 24) / 255.0;
        // Black shadow under the character: premultiplied, so only the alpha grows.
        let a = fa + m * SHADOW_ALPHA * (1.0 - fa);
        out[i] = ((a * 255.0).round().clamp(0.0, 255.0) as u32) << 24 | (front & 0x00FF_FFFF);
    }
    out
}

/// Draw the character on its shadow: `look` (-1..=1 each way) moves the eyes, `open` (0..=1) closes them for a
/// blink. Premultiplied BGRA, top row first, as `UpdateLayeredWindow` takes it.
fn draw(poly: &[(f64, f64)], look: (f64, f64), open: f64) -> Vec<u32> {
    let (w, h) = pixels();
    let eyes = EYES.map(|(x, y)| (x + look.0 * LOOK.0, y + look.1 * LOOK.1));
    let ry = (EYE_R.1 * open).max(1.2);
    let sample = |x: f64, y: f64| -> Option<(f64, f64, f64)> {
        let in_eye = eyes.iter().any(|&(ex, ey)| ((x - ex) / EYE_R.0).powi(2) + ((y - ey) / ry).powi(2) <= 1.0);
        let (c, r) = FACE;
        if (x - c.0).powi(2) + (y - c.1).powi(2) <= r * r {
            return Some(if in_eye { (30.0, 30.0, 30.0) } else { (244.0, 250.0, 253.0) });
        }
        if !inside(poly, (x, y)) {
            return None;
        }
        if edge_distance(poly, (x, y)) < EDGE {
            return Some((0.0, 0.0, 0.0));
        }
        // The SVG's gradient: white at (42, 42) to #999 at (135.6, 135.6).
        let t = (((x - 42.14) + (y - 42.14)) / (2.0 * 93.47)).clamp(0.0, 1.0);
        let g = 255.0 - t * (255.0 - 153.0);
        Some((g, g, g))
    };
    let mut out = vec![0u32; w * h];
    const N: usize = 3;
    for py in 0..h {
        for px in 0..w {
            let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
            for sy in 0..N {
                for sx in 0..N {
                    let x = ORIGIN.0 + (px as f64 + (sx as f64 + 0.5) / N as f64) / SCALE;
                    let y = ORIGIN.1 + (py as f64 + (sy as f64 + 0.5) / N as f64) / SCALE;
                    if let Some((cr, cg, cb)) = sample(x, y) {
                        r += cr;
                        g += cg;
                        b += cb;
                        a += 255.0;
                    }
                }
            }
            let n = (N * N) as f64;
            let ch = |v: f64| (v / n).round().clamp(0.0, 255.0) as u32;
            out[py * w + px] = ch(a) << 24 | ch(r) << 16 | ch(g) << 8 | ch(b);
        }
    }
    with_shadow(&out, w, h)
}

/// Where the tip is `t` (0..=1) of the way from `from` to `to`, easing out.
fn glide(from: (i32, i32), to: (i32, i32), t: f64) -> (i32, i32) {
    let t = t.clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    let at = |a: i32, b: i32| a + ((b - a) as f64 * e).round() as i32;
    (at(from.0, to.0), at(from.1, to.1))
}

/// Where the eyes look: along the way it moves while gliding, at the tip (up and left) once landed.
fn look_at(from: (i32, i32), to: (i32, i32), landed: bool) -> (f64, f64) {
    let (dx, dy) = if landed { (-1.0, -1.0) } else { ((to.0 - from.0) as f64, (to.1 - from.1) as f64) };
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 { (0.0, 0.0) } else { (dx / len, dy / len) }
}

/// How open the eyes are at `since` after landing: one blink.
fn openness(since: Duration) -> f64 {
    if since < BLINK_AT || since > BLINK_AT + BLINK_FOR {
        return 1.0;
    }
    let t = (since - BLINK_AT).as_secs_f64() / BLINK_FOR.as_secs_f64();
    (2.0 * t - 1.0).abs().max(0.1)
}

/// Point at the centre of `rect` (left, top, right, bottom) for `time` after landing, on its own
/// thread; returns at once.
pub fn flash(rect: (i32, i32, i32, i32), time: Duration) {
    std::thread::spawn(move || show(((rect.0 + rect.2) / 2, (rect.1 + rect.3) / 2), time));
}

#[allow(unsafe_code)]
fn show(target: (i32, i32), time: Duration) {
    use windows_sys::Win32::Foundation::{POINT, SIZE as WSIZE};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA,
        AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, PeekMessageW, RegisterClassW,
        ShowWindow, TranslateMessage, UpdateLayeredWindow, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    let poly = outline();
    let (w, h) = canvas();
    let hot = (((TIP.0 - ORIGIN.0) * SCALE).round() as i32 + PAD as i32, ((TIP.1 - ORIGIN.1) * SCALE).round() as i32 + PAD as i32);
    let class: Vec<u16> = "OasisScreenPointer\0".encode_utf16().collect();
    // SAFETY: plain Win32 calls with valid arguments; the window, bitmap and DCs are made, used and
    // released on this one thread, which pumps the window's messages meanwhile. The bitmap's bits
    // are written only within its w×h size while it is alive.
    unsafe {
        let mut start = POINT { x: target.0, y: target.1 };
        if GetCursorPos(&mut start) == 0 {
            start = POINT { x: target.0, y: target.1 };
        }
        let from = (start.x, start.y);
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc); // fails harmlessly when already registered
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let window = CreateWindowExW(ex, class.as_ptr(), std::ptr::null(), WS_POPUP, from.0 - hot.0, from.1 - hot.1, w as i32, h as i32, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());
        if window.is_null() {
            return;
        }
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            DestroyWindow(window);
            return;
        }
        let old = SelectObject(memory, bitmap);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let size = WSIZE { cx: w as i32, cy: h as i32 };
        let zero = POINT { x: 0, y: 0 };
        let mut msg: MSG = std::mem::zeroed();
        let mut shown = false;
        let mut eyes = look_at(from, target, false);
        // What was drawn last (tip, eyes and blink, rounded): unchanged frames are not drawn again.
        let mut last: Option<[i32; 5]> = None;
        let started = Instant::now();
        while started.elapsed() < GLIDE + time {
            let t = started.elapsed().as_secs_f64() / GLIDE.as_secs_f64();
            let landed = t >= 1.0;
            let tip = glide(from, target, t);
            // The eyes turn smoothly toward where they look.
            let want = look_at(from, target, landed);
            eyes = (eyes.0 + (want.0 - eyes.0) * 0.35, eyes.1 + (want.1 - eyes.1) * 0.35);
            let open = if landed { openness(started.elapsed().saturating_sub(GLIDE)) } else { 1.0 };
            let r = |v: f64| (v * 20.0).round() as i32;
            let state = [tip.0, tip.1, r(eyes.0), r(eyes.1), r(open)];
            if last != Some(state) {
                let picture = draw(&poly, eyes, open);
                std::ptr::copy_nonoverlapping(picture.as_ptr(), bits as *mut u32, picture.len());
                let at = POINT { x: tip.0 - hot.0, y: tip.1 - hot.1 };
                UpdateLayeredWindow(window, screen, &at, &size, memory, &zero, 0, &blend, ULW_ALPHA);
                if !shown {
                    ShowWindow(window, SW_SHOWNOACTIVATE);
                    shown = true;
                }
                last = Some(state);
            }
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        DestroyWindow(window);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(p: &[u32], x: usize, y: usize) -> (u32, u32) {
        let (w, _) = canvas();
        let v = p[y * w + x];
        (v >> 24, v & 0xFF)
    }

    fn at(u: (f64, f64)) -> (usize, usize) {
        (((u.0 - ORIGIN.0) * SCALE) as usize + PAD, ((u.1 - ORIGIN.1) * SCALE) as usize + PAD)
    }

    #[test]
    fn the_picture_has_the_arrow_face_and_eyes_and_clear_corners() {
        let poly = outline();
        let p = draw(&poly, (0.0, 0.0), 1.0);
        let (w, h) = canvas();
        assert_eq!(px(&p, w - 1, 0).0, 0, "top right is see-through");
        assert_eq!(px(&p, 0, h - 1).0, 0, "bottom left is see-through");
        let (x, y) = at((75.0, 75.0));
        assert_eq!(px(&p, x, y).0, 255, "inside the arrow");
        let (x, y) = at(EYES[0]);
        assert!(px(&p, x, y).1 < 60, "an eye is dark");
        let (x, y) = at((158.0, 185.0));
        assert!(px(&p, x, y).1 > 230, "the face is light");
        // Just below the face: no character, but its shadow, so a white page shows its edge.
        let (x, y) = at((FACE.0 .0, FACE.0 .1 + FACE.1));
        let (a, colour) = px(&p, x, y + 2);
        assert!(a > 40 && colour < 40, "a dark shadow under the face: alpha {a}, blue {colour}");
    }

    #[test]
    fn the_eyes_move_where_it_looks_and_close_to_blink() {
        let poly = outline();
        let (x, y) = at((EYES[0].0 + LOOK.0, EYES[0].1));
        assert!(px(&draw(&poly, (1.0, 0.0), 1.0), x, y).1 < 60, "looking right moves the eye right");
        assert!(px(&draw(&poly, (-1.0, 0.0), 1.0), x, y).1 > 200, "looking left moves it away");
        let (x, y) = at((EYES[0].0, EYES[0].1 - 9.0));
        assert!(px(&draw(&poly, (0.0, 0.0), 0.1), x, y).1 > 200, "a closed eye is a thin line");
        assert_eq!(openness(Duration::ZERO), 1.0);
        assert!(openness(BLINK_AT + BLINK_FOR / 2) < 0.2);
    }

    #[test]
    fn it_glides_from_the_pointer_and_looks_at_the_tip_once_landed() {
        assert_eq!(glide((0, 0), (100, 50), 0.0), (0, 0));
        assert_eq!(glide((0, 0), (100, 50), 1.0), (100, 50));
        assert_eq!(glide((0, 0), (100, 50), 7.0), (100, 50));
        assert!(glide((0, 0), (100, 50), 0.5).0 > 50, "eases out");
        assert_eq!(look_at((0, 0), (100, 0), false), (1.0, 0.0));
        let (x, y) = look_at((0, 0), (100, 0), true);
        assert!(x < 0.0 && y < 0.0, "landed: looks up and left, at the tip");
    }
}
