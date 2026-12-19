use super::capture::{Display, monitors, snapshot_region};
use crate::{PalError, RegionCapturer, platform::region_pixels};
use schim_core::{DisplayId, LogicalRect, PhysicalSize, RgbaFrame};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub struct WindowsRegionCapturer(Display);

fn crop(mut display: Display, local: LogicalRect) -> Result<Display, PalError> {
    let [left, top, right, bottom] = region_pixels(
        (display.bounds.left, display.bounds.top),
        display.info.physical_size,
        display.info.scale_factor.into(),
        local,
    )
    .ok_or_else(|| PalError::CaptureFailed("empty or invalid region".into()))?;
    display.bounds = RECT {
        left,
        top,
        right,
        bottom,
    };
    display.info.physical_size = PhysicalSize::new((right - left) as u32, (bottom - top) as u32);
    Ok(display)
}

impl WindowsRegionCapturer {
    pub fn open(id: DisplayId, local: LogicalRect) -> Result<Self, PalError> {
        let d = monitors()?
            .into_iter()
            .find(|d| d.info.id == id)
            .ok_or_else(|| PalError::CaptureFailed("display disconnected".into()))?;
        crop(d, local).map(Self)
    }
}

impl RegionCapturer for WindowsRegionCapturer {
    fn capture_frame(&self) -> Result<RgbaFrame, PalError> {
        snapshot_region(&self.0)
    }
    fn dimensions(&self) -> (u32, u32) {
        let size = self.0.info.physical_size;
        (size.width, size.height)
    }
    fn scale_factor(&self) -> f32 {
        self.0.info.scale_factor
    }
}

// Four click-through strips outside the sampled pixels also work when
// WDA_EXCLUDEFROMCAPTURE isn't supported by the compositor.
pub struct WindowsScrollFrameOverlay(Vec<HWND>);
impl WindowsScrollFrameOverlay {
    pub fn open(mut global: LogicalRect) -> Result<Self, PalError> {
        let d = monitors()?
            .into_iter()
            .find(|d| {
                let b = d.info.logical_rect;
                global.x >= b.x && global.y >= b.y && global.x < b.right() && global.y < b.bottom()
            })
            .ok_or_else(|| PalError::WindowFailed("display disconnected".into()))?;
        global.x -= d.info.logical_rect.x;
        global.y -= d.info.logical_rect.y;
        let display = crop(d, global)?;
        let r = display.bounds;
        let n = (2. * display.info.scale_factor).round() as i32;
        let (x, y, width, height) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        let mut overlay = Self(Vec::new());
        const SS_WHITERECT: u32 = 6;
        for (l, t, w, h) in [
            (x - n, y - n, width + 2 * n, n),
            (x - n, r.bottom, width + 2 * n, n),
            (x - n, y, n, height),
            (r.right, y, n, height),
        ] {
            unsafe {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_NOACTIVATE
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST,
                    w!("STATIC"),
                    null(),
                    WS_POPUP | SS_WHITERECT,
                    l,
                    t,
                    w,
                    h,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                if hwnd.is_null() {
                    return Err(PalError::WindowFailed(
                        std::io::Error::last_os_error().to_string(),
                    ));
                }
                overlay.0.push(hwnd);
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                SetLayeredWindowAttributes(hwnd, 0, 175, LWA_ALPHA);
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(overlay)
    }
    pub fn set_warning(&self, warning: bool) {
        for &hwnd in &self.0 {
            unsafe {
                SetLayeredWindowAttributes(hwnd, 0, if warning { 255 } else { 175 }, LWA_ALPHA);
            }
        }
    }
}
impl Drop for WindowsScrollFrameOverlay {
    fn drop(&mut self) {
        for &hwnd in &self.0 {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }
}
