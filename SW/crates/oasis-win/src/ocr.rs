//! One screenshot of one window, read with Windows' own OCR (`Windows.Media.Ocr`, on this computer,
//! no network): the last fallback of screen control for an app that shows no UI Automation controls
//! (a game, a custom-drawn app). Taken only when asked for, never streamed (owner 2026-12-16).

use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapInterpolationMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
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

/// A picture of a screen area for the goal planner: kept in memory, never written to disk.
pub struct Picture {
    pixels: Vec<u8>,
    w: i32,
    h: i32,
}

/// The size of [`thumb`].
pub const THUMB: (usize, usize) = (96, 60);

fn sane(rect: (i32, i32, i32, i32)) -> Option<(i32, i32)> {
    let (w, h) = (rect.2 - rect.0, rect.3 - rect.1);
    (w > 0 && h > 0 && w <= 10_000 && h <= 10_000).then_some((w, h))
}

/// The screen area at full size (GDI's smoothed scaling measured slower than the JPEG encoder's,
/// 2026-12-18); dropped as soon as it is a JPEG ([`Picture::jpeg`]).
pub fn picture(rect: (i32, i32, i32, i32)) -> Option<Picture> {
    let (w, h) = sane(rect)?;
    let mut pixels = capture(rect.0, rect.1, w, h)?;
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(Picture { pixels, w, h })
}

/// A small grey copy of the screen area ([`THUMB`]), to tell whether it changed: copied at that
/// size, so it is cheap enough to take many times a second.
pub fn thumb(rect: (i32, i32, i32, i32)) -> Option<Vec<u8>> {
    let (w, h) = sane(rect)?;
    let pixels = capture_scaled(rect.0, rect.1, w, h, THUMB.0 as i32, THUMB.1 as i32)?;
    Some(grey(&pixels))
}

fn grey(bgra: &[u8]) -> Vec<u8> {
    bgra.chunks_exact(4).map(|px| ((u32::from(px[0]) * 29 + u32::from(px[1]) * 150 + u32::from(px[2]) * 77) >> 8) as u8).collect()
}

impl Picture {
    /// As a JPEG, its long edge at most `max_edge`. Taken by value: each full-size copy is let go
    /// as soon as the next is made.
    pub fn jpeg(self, max_edge: u32) -> Option<Vec<u8>> {
        encode(self, max_edge).ok()
    }
}

fn encode(p: Picture, max_edge: u32) -> windows::core::Result<Vec<u8>> {
    let Picture { pixels, w, h } = p;
    let buffer = CryptographicBuffer::CreateFromByteArray(&pixels)?;
    drop(pixels);
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h, BitmapAlphaMode::Premultiplied)?;
    drop(buffer);
    let stream = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::JpegEncoderId()?, &stream)?.join()?;
    encoder.SetSoftwareBitmap(&bitmap)?;
    let scale = (f64::from(max_edge) / f64::from(w.max(h))).min(1.0);
    let transform = encoder.BitmapTransform()?;
    transform.SetScaledWidth((f64::from(w) * scale).round() as u32)?;
    transform.SetScaledHeight((f64::from(h) * scale).round() as u32)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    encoder.FlushAsync()?.join()?;
    let size = u32::try_from(stream.Size()?).unwrap_or(0);
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut out = vec![0u8; size as usize];
    reader.ReadBytes(&mut out)?;
    Ok(out)
}

/// BGRA pixels of a screen area, top row first.
fn capture(left: i32, top: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    capture_scaled(left, top, w, h, w, h)
}

/// BGRA pixels of a screen area of `w` by `h`, copied at `ow` by `oh` (smoothed when smaller), top row first.
#[allow(unsafe_code)]
fn capture_scaled(left: i32, top: i32, w: i32, h: i32, ow: i32, oh: i32) -> Option<Vec<u8>> {
    // SAFETY: GDI objects are made, used and released here; the buffer holds exactly ow*oh*4 bytes,
    // which is what GetDIBits writes for a 32-bit top-down bitmap of that size.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, ow, oh);
        let old = SelectObject(memory, bitmap);
        let copied = if (ow, oh) == (w, h) {
            BitBlt(memory, 0, 0, w, h, screen, left, top, SRCCOPY) != 0
        } else {
            SetStretchBltMode(memory, HALFTONE);
            SetBrushOrgEx(memory, 0, 0, std::ptr::null_mut()); // HALFTONE needs it set after the mode
            StretchBlt(memory, 0, 0, ow, oh, screen, left, top, w, h, SRCCOPY) != 0
        };
        SelectObject(memory, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ow,
            biHeight: -oh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut pixels = vec![0u8; (ow * oh * 4) as usize];
        let lines = if copied { GetDIBits(memory, bitmap, 0, oh as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) } else { 0 };
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        (lines == oh).then_some(pixels)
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
    fn a_picture_becomes_a_thumbnail_and_a_jpeg() {
        let p = Picture { pixels: vec![255; 200 * 100 * 4], w: 200, h: 100 };
        assert_eq!(p.jpeg(100).expect("a jpeg")[..2], [0xFF, 0xD8]);
        assert_eq!(grey(&[255, 255, 255, 0, 0, 0, 0, 0]), [255, 0]);
        // On a desktop session: the copies come at the asked size.
        if let Some(t) = thumb((0, 0, 400, 300)) {
            assert_eq!(t.len(), THUMB.0 * THUMB.1);
        }
        if let Some(p) = picture((0, 0, 400, 300)) {
            assert_eq!(p.pixels.len(), 400 * 300 * 4);
        }
    }

    #[test]
    fn words_and_runs_of_a_line() {
        let w = |t: &str, x: i32| OcrText { text: t.into(), rect: (x, 10, x + 50, 30) };
        let got = runs(&[w("PROTON", 0), w("MAIL", 60), w("YOUTUBE", 200)]);
        let texts: Vec<&str> = got.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["PROTON", "PROTON MAIL", "PROTON MAIL YOUTUBE", "MAIL", "MAIL YOUTUBE", "YOUTUBE"]);
        assert_eq!(got[1].rect, (0, 10, 110, 30));
    }
}
