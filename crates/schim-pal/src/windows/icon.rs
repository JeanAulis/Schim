//! Schim's icons on Windows: the colour app icon for title bars and the taskbar, and the
//! monochrome glyph for the notification area.
//!
//! The `.ico` files are compiled into the binary and turned into `HICON`s at runtime, so the
//! icons work even in builds that did not embed the exe resource.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null_mut;

use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const APP_ICON: &[u8] = include_bytes!("../../../../assets/icons/Schim.ico");
/// White glyph, for dark taskbars.
const TRAY_GLYPH_WHITE: &[u8] = include_bytes!("../../../../assets/icons/TrayGlyph-white.ico");
/// Near-black glyph, for light taskbars.
const TRAY_GLYPH_BLACK: &[u8] = include_bytes!("../../../../assets/icons/TrayGlyph-black.ico");

const DEFAULT_DPI: u32 = 96;

/// An `HICON` created by this module, destroyed on drop.
pub(super) struct OwnedIcon(HICON);

impl OwnedIcon {
    pub(super) fn handle(&self) -> HICON {
        self.0
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

/// What decides which tray glyph to show; when it changes, the icon has to be rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrayIconKey {
    light_taskbar: bool,
    size: u32,
}

impl TrayIconKey {
    pub(super) fn current(hwnd: HWND) -> Self {
        Self {
            light_taskbar: taskbar_uses_light_theme(),
            size: metric_for_window(hwnd, SM_CXSMICON, 16),
        }
    }
}

/// The notification-area glyph matching the taskbar theme and the system DPI.
pub(super) fn tray_icon(key: TrayIconKey) -> Option<OwnedIcon> {
    let ico = if key.light_taskbar {
        TRAY_GLYPH_BLACK
    } else {
        TRAY_GLYPH_WHITE
    };
    icon_from_ico(ico, key.size)
}

/// Gives a regular window Schim's icon in its title bar, the taskbar and Alt+Tab.
pub(super) fn apply_app_icon(hwnd: HWND) {
    let small = metric_for_window(hwnd, SM_CXSMICON, 16);
    let big = metric_for_window(hwnd, SM_CXICON, 32);
    for (which, size) in [(ICON_SMALL, small), (ICON_BIG, big)] {
        if let Some(icon) = cached_app_icon(size) {
            unsafe { SendMessageW(hwnd, WM_SETICON, which as usize, icon as isize) };
        }
    }
}

thread_local! {
    /// Window icons must outlive every window that shows them, and there are only a couple of
    /// sizes per DPI, so they are created once per size and kept for the process lifetime.
    static APP_ICONS: RefCell<HashMap<u32, OwnedIcon>> = RefCell::new(HashMap::new());
}

fn cached_app_icon(size: u32) -> Option<HICON> {
    APP_ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some(icon) = icons.get(&size) {
            return Some(icon.handle());
        }
        let icon = icon_from_ico(APP_ICON, size)?;
        let handle = icon.handle();
        icons.insert(size, icon);
        Some(handle)
    })
}

fn metric_for_window(hwnd: HWND, metric: SYSTEM_METRICS_INDEX, fallback: u32) -> u32 {
    let dpi = match unsafe { GetDpiForWindow(hwnd) } {
        0 => DEFAULT_DPI,
        dpi => dpi,
    };
    match unsafe { GetSystemMetricsForDpi(metric, dpi) } {
        n if n > 0 => n as u32,
        _ => fallback,
    }
}

/// The taskbar follows the "Windows mode" setting (`SystemUsesLightTheme`), not the app mode.
/// Missing on older Windows 10 builds, whose taskbar is always dark.
fn taskbar_uses_light_theme() -> bool {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut len,
        )
    };
    status == ERROR_SUCCESS && value != 0
}

/// Builds an `HICON` of `size` pixels from the best image in an `.ico` file.
fn icon_from_ico(ico: &[u8], size: u32) -> Option<OwnedIcon> {
    let image = best_ico_image(ico, size)?;
    // 0x0003_0000 is the icon format version every Windows since 3.0 expects.
    let icon = unsafe {
        CreateIconFromResourceEx(
            image.as_ptr(),
            image.len() as u32,
            1,
            0x0003_0000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    };
    if icon.is_null() {
        tracing::warn!(size, error = %std::io::Error::last_os_error(), "CreateIconFromResourceEx failed");
        None
    } else {
        Some(OwnedIcon(icon))
    }
}

/// Returns the encoded image (PNG or DIB) in `ico` that best fits `size`: the smallest one at
/// least that large, else the largest. Downscaling a bigger image looks better than upscaling.
pub(super) fn best_ico_image(ico: &[u8], size: u32) -> Option<&[u8]> {
    let read_u16 = |at: usize| {
        ico.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let read_u32 = |at: usize| {
        ico.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    if read_u16(0)? != 0 || read_u16(2)? != 1 {
        return None;
    }
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..usize::from(read_u16(4)?) {
        let entry = 6 + i * 16;
        let side = match *ico.get(entry)? {
            0 => 256,
            n => u32::from(n),
        };
        let len = read_u32(entry + 8)? as usize;
        let offset = read_u32(entry + 12)? as usize;
        let Some(bytes) = ico.get(offset..offset.checked_add(len)?) else {
            continue;
        };
        let better = match best {
            None => true,
            Some((current, _)) if current >= size => side >= size && side < current,
            Some((current, _)) => side > current,
        };
        if better {
            best = Some((side, bytes));
        }
    }
    best.map(|(_, bytes)| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side_of(ico: &[u8], image: &[u8]) -> u32 {
        // Map the returned slice back to its directory entry.
        let offset = image.as_ptr() as usize - ico.as_ptr() as usize;
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        (0..count)
            .map(|i| 6 + i * 16)
            .find(|&e| {
                u32::from_le_bytes(ico[e + 12..e + 16].try_into().unwrap()) as usize == offset
            })
            .map(|e| if ico[e] == 0 { 256 } else { u32::from(ico[e]) })
            .unwrap()
    }

    #[test]
    fn picks_the_smallest_image_that_is_large_enough() {
        for (want, got) in [
            (16, 16),
            (18, 20),
            (24, 24),
            (30, 32),
            (48, 48),
            (100, 256),
            (512, 256),
        ] {
            let image = best_ico_image(APP_ICON, want).unwrap();
            assert_eq!(side_of(APP_ICON, image), got, "request {want}");
        }
        for ico in [TRAY_GLYPH_WHITE, TRAY_GLYPH_BLACK] {
            for (want, got) in [
                (16, 16),
                (20, 20),
                (24, 24),
                (32, 32),
                (40, 40),
                (48, 48),
                (96, 64),
            ] {
                assert_eq!(side_of(ico, best_ico_image(ico, want).unwrap()), got);
            }
        }
    }

    #[test]
    fn rejects_files_that_are_not_icons() {
        assert!(best_ico_image(b"\x89PNG\r\n\x1a\n", 16).is_none());
        assert!(best_ico_image(&[0, 0, 1, 0], 16).is_none());
    }
}
