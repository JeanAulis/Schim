use super::{capture::monitors, window::hwnd};
use crate::PalError;
use raw_window_handle::HasWindowHandle;
use schim_core::{DisplayId, LogicalRect};
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::w,
};
pub(super) fn area(id: DisplayId, r: Option<LogicalRect>) -> Result<RECT, PalError> {
    let d = monitors()?
        .into_iter()
        .find(|d| d.info.id == id)
        .ok_or_else(|| PalError::RecordingFailed("display disconnected".into()))?;
    let b = d.bounds;
    let Some(r) = r else { return Ok(b) };
    let scale = |x: f64| (x * d.info.scale_factor as f64).round() as i32;
    let rect = RECT {
        left: b.left + scale(r.x).max(0),
        top: b.top + scale(r.y).max(0),
        right: b.right.min(b.left + scale(r.right())),
        bottom: b.bottom.min(b.top + scale(r.y + r.height)),
    };
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return Err(PalError::RecordingFailed("empty region".into()));
    }
    Ok(rect)
}
fn exclude(h: HWND) {
    let mut affinity = 0;
    unsafe {
        if SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) == 0
            || GetWindowDisplayAffinity(h, &mut affinity) == 0
            || affinity != WDA_EXCLUDEFROMCAPTURE
        {
            tracing::warn!("display affinity unavailable, recording overlay may appear in capture");
        }
    }
}
pub fn configure_recording_done_hud(
    window: &impl HasWindowHandle,
    rect: LogicalRect,
) -> Result<(), PalError> {
    exclude(hwnd(window)?);
    super::configure_capture_overlay_window(window, Some(rect))
}
pub struct RecordingFrame(Vec<HWND>);
impl RecordingFrame {
    pub fn open(id: DisplayId, r: Option<LogicalRect>) -> Result<Self, PalError> {
        let b = area(id, r)?;
        let (x, y, w, h) = (b.left, b.top, b.right - b.left, b.bottom - b.top);
        let mut frame = Self(vec![]);
        for (x, y, w, h) in [
            (x, y, w, 2),
            (x, y + h - 2, w, 2),
            (x, y, 2, h),
            (x + w - 2, y, 2, h),
        ] {
            unsafe {
                let handle = CreateWindowExW(
                    WS_EX_NOACTIVATE
                        | WS_EX_TOOLWINDOW
                        | WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST,
                    w!("STATIC"),
                    std::ptr::null(),
                    WS_POPUP | 6, /* SS_WHITERECT */
                    x,
                    y,
                    w,
                    h,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                if handle.is_null() {
                    return Err(PalError::RecordingFailed(format!(
                        "CreateWindowExW failed for recording frame: {}",
                        std::io::Error::last_os_error()
                    )));
                }
                frame.0.push(handle);
                exclude(handle);
                ShowWindow(handle, SW_SHOWNOACTIVATE);
            }
        }
        frame.set_paused(false);
        Ok(frame)
    }
    pub fn set_paused(&self, p: bool) {
        for &h in &self.0 {
            unsafe {
                SetLayeredWindowAttributes(h, 0, if p { 90 } else { 240 }, LWA_ALPHA);
            }
        }
    }
    pub fn refresh(&self) {
        for &h in &self.0 {
            unsafe {
                InvalidateRect(h, std::ptr::null(), 1);
            }
        }
    }
}
impl Drop for RecordingFrame {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            unsafe {
                DestroyWindow(h);
            }
        }
    }
}
