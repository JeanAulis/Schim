use schim_core::RgbaFrame;
use std::{io, mem::size_of};
use windows_sys::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        Graphics::Gdi::*,
        System::{
            DataExchange::*,
            Memory::*,
            Ole::{CF_DIBV5, CF_UNICODETEXT},
        },
    },
    core::w,
};

use super::window::HiddenWindow;
use crate::{ClipboardProvider, PalError};

fn error(api: &str) -> PalError {
    PalError::ClipboardFailed(format!("{api}: {}", io::Error::last_os_error()))
}

struct Block(HGLOBAL);
impl Drop for Block {
    fn drop(&mut self) {
        unsafe { GlobalFree(self.0) };
    }
}

struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn publish(format: u32, size: usize, fill: impl FnOnce(&mut [u8])) -> Result<(), PalError> {
    if size == 0 || size > isize::MAX as usize {
        return Err(PalError::ClipboardFailed(
            "invalid clipboard block size".into(),
        ));
    }
    let raw = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size) };
    if raw.is_null() {
        return Err(error("GlobalAlloc"));
    }
    let block = Block(raw);
    let ptr = unsafe { GlobalLock(raw) };
    if ptr.is_null() {
        return Err(error("GlobalLock"));
    }
    fill(unsafe { std::slice::from_raw_parts_mut(ptr.cast(), size) });
    unsafe { GlobalUnlock(raw) };

    // EmptyClipboard needs a real owner HWND, even for eagerly rendered data.
    let owner = HiddenWindow::new()?;
    if unsafe { OpenClipboard(owner.hwnd) } == 0 {
        return Err(error("OpenClipboard"));
    }
    let _open = Open;
    if unsafe { EmptyClipboard() } == 0 {
        return Err(error("EmptyClipboard"));
    }
    if unsafe { SetClipboardData(format, raw) }.is_null() {
        return Err(error("SetClipboardData"));
    }
    std::mem::forget(block); // Ownership transferred to the OS.
    Ok(())
}

#[derive(Debug, Default)]
pub struct WindowsClipboard;
impl WindowsClipboard {
    pub fn read_unicode_text() -> Option<String> {
        // Keep the clipboard open and HGLOBAL locked until UTF-16 has been copied.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let _open = Open;
            let handle = GetClipboardData(CF_UNICODETEXT.into());
            if handle.is_null() {
                return None;
            }
            let len = GlobalSize(handle) / 2;
            if len == 0 || len > 65536 {
                return None;
            }
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let words = std::slice::from_raw_parts(ptr, len);
            let result = decode_unicode_text(words);
            GlobalUnlock(handle);
            result
        }
    }

    pub fn new() -> Self {
        Self
    }
}

impl ClipboardProvider for WindowsClipboard {
    fn change_count(&self) -> Option<isize> {
        let count =
            unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        (count != 0).then_some(count as isize)
    }

    fn read_text(&self) -> Option<String> {
        Self::read_unicode_text()
    }

    fn copy_file_url(&self, path: &std::path::Path) -> Result<(), PalError> {
        use std::os::windows::ffi::OsStrExt;
        let path =
            std::path::absolute(path).map_err(|e| PalError::ClipboardFailed(e.to_string()))?;
        let data = super::recording_data::drop_files(path.as_os_str().encode_wide())
            .ok_or_else(|| PalError::ClipboardFailed("invalid path".into()))?;
        publish(
            windows_sys::Win32::System::Ole::CF_HDROP.into(),
            data.len(),
            |dst| dst.copy_from_slice(&data),
        )
    }

    fn copy_text(&self, text: &str) -> Result<(), PalError> {
        let units = text.split_inclusive('\n').flat_map(|line| {
            let (body, ending) = match line.strip_suffix('\n') {
                Some(body) => (body.strip_suffix('\r').unwrap_or(body), "\r\n"),
                None => (line, ""),
            };
            body.encode_utf16().chain(ending.encode_utf16())
        });
        let size = units
            .clone()
            .count()
            .checked_add(1)
            .and_then(|n| n.checked_mul(2))
            .ok_or_else(|| PalError::ClipboardFailed("text too large".into()))?;
        publish(CF_UNICODETEXT.into(), size, |dst| {
            for (unit, out) in units.zip(dst.as_chunks_mut::<2>().0) {
                *out = unit.to_le_bytes();
            }
        })
    }

    fn copy_png_bytes(&self, png: &[u8]) -> Result<(), PalError> {
        if png.is_empty() {
            return Err(PalError::ClipboardFailed("empty PNG".into()));
        }
        let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        if format == 0 {
            return Err(error("RegisterClipboardFormatW"));
        }
        publish(format, png.len(), |dst| dst.copy_from_slice(png))
    }

    fn copy_rgba_frame(&self, frame: &RgbaFrame) -> Result<(), PalError> {
        let invalid = || PalError::ClipboardFailed("invalid DIB dimensions".into());
        let w = i32::try_from(frame.width).map_err(|_| invalid())?;
        let h = i32::try_from(frame.height).map_err(|_| invalid())?;
        let bytes = frame
            .width
            .checked_mul(frame.height)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(invalid)?;
        if w == 0 || h == 0 || frame.data.len() != bytes as usize {
            return Err(invalid());
        }
        let header_size = size_of::<BITMAPV5HEADER>();
        let total = header_size
            .checked_add(bytes as usize)
            .ok_or_else(invalid)?;
        publish(CF_DIBV5.into(), total, |dst| {
            let header = BITMAPV5HEADER {
                bV5Size: header_size as u32,
                bV5Width: w,
                bV5Height: -h,
                bV5Planes: 1,
                bV5BitCount: 32,
                bV5Compression: BI_BITFIELDS,
                bV5SizeImage: bytes,
                bV5RedMask: 0x00ff0000,
                bV5GreenMask: 0x0000ff00,
                bV5BlueMask: 0x000000ff,
                bV5AlphaMask: 0xff000000,
                bV5CSType: 0x73524742, // LCS_sRGB
                bV5Intent: LCS_GM_IMAGES as u32,
                ..Default::default()
            };
            unsafe {
                dst.as_mut_ptr()
                    .cast::<BITMAPV5HEADER>()
                    .write_unaligned(header)
            };
            for (src, out) in frame
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst[header_size..].as_chunks_mut::<4>().0)
            {
                *out = [src[2], src[1], src[0], src[3]];
            }
        })
    }
}

/// Decodes a CF_UNICODETEXT buffer, rejecting empty, oversized, unterminated or invalid UTF-16.
fn decode_unicode_text(words: &[u16]) -> Option<String> {
    if words.is_empty() || words.len() > 65536 {
        return None;
    }
    words
        .iter()
        .position(|&x| x == 0)
        .and_then(|end| String::from_utf16(&words[..end]).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_boundaries_and_invalid_input() {
        assert_eq!(decode_unicode_text(&[]), None);
        assert_eq!(decode_unicode_text(&[b'A' as u16, b'B' as u16]), None);
        assert_eq!(decode_unicode_text(&[0]), Some(String::new()));
        assert_eq!(decode_unicode_text(&[0xD800, 0]), None);

        let mut text = "你好😀".encode_utf16().collect::<Vec<_>>();
        text.push(0);
        assert_eq!(decode_unicode_text(&text).as_deref(), Some("你好😀"));

        let mut max = vec![b'A' as u16; 65536];
        max[65535] = 0;
        assert_eq!(decode_unicode_text(&max).unwrap().len(), 65535);
        let too_long = vec![b'A' as u16; 65537];
        assert_eq!(decode_unicode_text(&too_long), None);
    }
}
