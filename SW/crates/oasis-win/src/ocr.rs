//! One screenshot of one window, read with Windows' own OCR (`Windows.Media.Ocr`, on this computer,
//! no network): the last fallback of screen control for an app that shows no UI Automation controls
//! (a game, a custom-drawn app). Taken only when asked for, never streamed (owner 2026-12-16).

use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};

/// A word or a run of words read on screen, in screen pixels (left, top, right, bottom).
#[derive(Debug, Clone, PartialEq)]
pub struct OcrText {
    pub text: String,
    pub rect: (i32, i32, i32, i32),
}

/// The screen area `rect` (left, top, right, bottom; what is on top there is what is read) as
/// words, and runs of two to four words of a line (a name can be several words: "Proton Mail").
/// Empty when nothing can be read or no OCR language is installed.
pub fn read(rect: (i32, i32, i32, i32)) -> Vec<OcrText> {
    let (w, h) = (rect.2 - rect.0, rect.3 - rect.1);
    if w <= 0 || h <= 0 || w > 10_000 || h > 10_000 {
        return Vec::new();
    }
    let Some(mut pixels) = capture(rect.0, rect.1, w, h) else { return Vec::new() };
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255; // GDI leaves alpha at 0; opaque for the bitmap
    }
    recognize(&pixels, w, h, (rect.0, rect.1)).unwrap_or_default()
}

/// BGRA pixels of a screen area, top row first.
#[allow(unsafe_code)]
fn capture(left: i32, top: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    // SAFETY: GDI objects are made, used and released here; the buffer holds exactly w*h*4 bytes,
    // which is what GetDIBits writes for a 32-bit top-down bitmap of that size.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, w, h, screen, left, top, SRCCOPY) != 0;
        SelectObject(memory, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let lines = if copied { GetDIBits(memory, bitmap, 0, h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) } else { 0 };
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        (lines == h).then_some(pixels)
    }
}

fn recognize(pixels: &[u8], w: i32, h: i32, origin: (i32, i32)) -> windows::core::Result<Vec<OcrText>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let buffer = CryptographicBuffer::CreateFromByteArray(pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h, BitmapAlphaMode::Premultiplied)?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut out = Vec::new();
    for line in result.Lines()? {
        let mut words: Vec<OcrText> = Vec::new();
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let (l, t) = (origin.0 + r.X.round() as i32, origin.1 + r.Y.round() as i32);
            words.push(OcrText { text: word.Text()?.to_string(), rect: (l, t, l + r.Width.round() as i32, t + r.Height.round() as i32) });
        }
        out.extend(runs(&words));
    }
    Ok(out)
}

/// Each word, and each run of two to four neighbouring words of one line, with the box around it.
fn runs(words: &[OcrText]) -> Vec<OcrText> {
    let mut out = Vec::new();
    for start in 0..words.len() {
        for len in 1..=4 {
            let Some(run) = words.get(start..start + len) else { break };
            let text = run.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            let rect = run.iter().skip(1).fold(run[0].rect, |a, w| (a.0.min(w.rect.0), a.1.min(w.rect.1), a.2.max(w.rect.2), a.3.max(w.rect.3)));
            out.push(OcrText { text, rect });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_runs_of_a_line() {
        let w = |t: &str, x: i32| OcrText { text: t.into(), rect: (x, 10, x + 50, 30) };
        let got = runs(&[w("PROTON", 0), w("MAIL", 60), w("YOUTUBE", 200)]);
        let texts: Vec<&str> = got.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["PROTON", "PROTON MAIL", "PROTON MAIL YOUTUBE", "MAIL", "MAIL YOUTUBE", "YOUTUBE"]);
        assert_eq!(got[1].rect, (0, 10, 110, 30));
    }
}
