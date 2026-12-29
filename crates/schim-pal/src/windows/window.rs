use std::{
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
    rc::Rc,
};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use schim_core::{LogicalPoint, LogicalRect};
use windows_sys::{
    Win32::{
        Foundation::{GetLastError, HWND, LPARAM, LRESULT, SetLastError, WPARAM},
        Graphics::Dwm::{
            DWMNCRP_DISABLED, DWMNCRP_ENABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use super::capture::monitors;
use crate::PalError;

pub fn reduce_motion() -> bool {
    let mut animate = 1_i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes exactly one BOOL and retains no pointer.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0)
    };
    ok != 0 && animate == 0
}

fn error(api: &str) -> PalError {
    PalError::WindowFailed(format!("{api}: {}", io::Error::last_os_error()))
}

pub(super) fn hwnd(window: &impl HasWindowHandle) -> Result<HWND, PalError> {
    match window
        .window_handle()
        .map_err(|e| PalError::WindowFailed(e.to_string()))?
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as HWND),
        _ => Err(PalError::WindowFailed("expected a Win32 window".into())),
    }
}

type Handler = dyn Fn(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>;

/// Hidden top-level HWND on the calling thread, dispatched by winit's existing message loop.
pub(super) struct HiddenWindow {
    pub(super) hwnd: HWND,
    callback: Option<Rc<Box<Handler>>>,
}

impl HiddenWindow {
    pub(super) fn new() -> Result<Self, PalError> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(error("CreateWindowExW"));
        }
        Ok(Self {
            hwnd,
            callback: None,
        })
    }

    pub(super) fn listen(
        &mut self,
        handler: impl Fn(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT> + 'static,
    ) -> Result<(), PalError> {
        let callback: Rc<Box<Handler>> = Rc::new(Box::new(handler));
        let data = Rc::as_ptr(&callback) as usize;
        if unsafe { SetWindowSubclass(self.hwnd, Some(dispatch), 1, data) } == 0 {
            return Err(error("SetWindowSubclass"));
        }
        self.callback = Some(callback);
        Ok(())
    }
}

unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // Hold a reference across nested dispatch (TrackPopupMenu runs a nested message loop).
    let ptr = data as *const Box<Handler>;
    let callback = unsafe {
        Rc::increment_strong_count(ptr);
        Rc::from_raw(ptr)
    };
    if msg == WM_CLOSE {
        return 0;
    }
    callback(hwnd, msg, w, l).unwrap_or_else(|| unsafe { DefSubclassProc(hwnd, msg, w, l) })
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe {
            if self.callback.is_some() {
                RemoveWindowSubclass(self.hwnd, Some(dispatch), 1);
            }
            DestroyWindow(self.hwnd);
        }
    }
}

fn place(
    hwnd: HWND,
    rect: Option<LogicalRect>,
    flags: SET_WINDOW_POS_FLAGS,
) -> Result<(), PalError> {
    let (x, y, w, h, flags) = if let Some(r) = rect {
        let displays = monitors()?;
        let origin = LogicalPoint::new(r.x, r.y);
        let d = displays
            .iter()
            .find(|d| {
                let b = d.info.logical_rect;
                b.contains(origin) && r.x < b.right() && r.y < b.bottom()
            })
            .ok_or_else(|| PalError::WindowFailed("display has disconnected".into()))?;
        let s = f64::from(d.info.scale_factor);
        (
            (f64::from(d.bounds.left) + (r.x - d.info.logical_rect.x) * s).round() as i32,
            (f64::from(d.bounds.top) + (r.y - d.info.logical_rect.y) * s).round() as i32,
            (r.width * s).round() as i32,
            (r.height * s).round() as i32,
            flags,
        )
    } else {
        (0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE)
    };
    if unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, flags) } == 0 {
        return Err(error("SetWindowPos"));
    }
    Ok(())
}

pub fn configure_capture_overlay_window(
    window: &impl HasWindowHandle,
    rect: Option<LogicalRect>,
) -> Result<(), PalError> {
    let hwnd = hwnd(window)?;
    // Best effort on versions predating Windows 10 2004.
    if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } == 0 {
        tracing::warn!("display affinity unavailable, overlay may appear in capture");
    }
    place(hwnd, rect, SWP_SHOWWINDOW)
}

pub fn place_and_configure_pin_window(
    window: &impl HasWindowHandle,
    rect: Option<LogicalRect>,
    shadow: bool,
    passthrough: bool,
    opacity: f64,
) -> Result<(), PalError> {
    let hwnd = hwnd(window)?;
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let mut new_style = style;
        if passthrough {
            new_style |= WS_EX_TRANSPARENT;
        } else {
            new_style &= !WS_EX_TRANSPARENT;
        }
        if passthrough || opacity < 1.0 {
            new_style |= WS_EX_LAYERED;
        }
        if new_style != style {
            SetLastError(0);
            if SetWindowLongW(hwnd, GWL_EXSTYLE, new_style as i32) == 0 && GetLastError() != 0 {
                return Err(error("SetWindowLongW"));
            }
        }
        if new_style & WS_EX_LAYERED != 0
            && SetLayeredWindowAttributes(
                hwnd,
                0,
                (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                LWA_ALPHA,
            ) == 0
        {
            return Err(error("SetLayeredWindowAttributes"));
        }
        let policy = if shadow {
            DWMNCRP_ENABLED
        } else {
            DWMNCRP_DISABLED
        };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY as u32,
            (&policy as *const i32).cast(),
            4,
        );
    }
    place(hwnd, rect, SWP_NOACTIVATE | SWP_FRAMECHANGED)
}

pub fn focus_regular_window(window: &impl HasWindowHandle) -> Result<(), PalError> {
    let hwnd = hwnd(window)?;
    // Regular windows (settings) get a title bar and a taskbar button; winit leaves both on
    // the generic application icon.
    super::icon::apply_app_icon(hwnd);
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
    Ok(())
}

pub fn open_file_in_default_app(path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        tracing::warn!(code = result as isize, "ShellExecuteW failed");
    }
}

// Paint the input window once, until wgpu presents its first editor frame.
// Explicit channel masks let GDI read the shared RGBA buffer without copying.
pub struct FreezeLayer;
impl FreezeLayer {
    pub fn show(
        window: &impl HasWindowHandle,
        preview: &crate::CapturePreview,
    ) -> Result<Self, PalError> {
        use windows_sys::Win32::Graphics::Gdi::*;
        let hwnd = hwnd(window)?;
        let f = &preview.frame;
        let (w, h) = (f.width as i32, f.height as i32);
        let header = BITMAPV4HEADER {
            bV4Size: std::mem::size_of::<BITMAPV4HEADER>() as u32,
            bV4Width: w,
            bV4Height: -h,
            bV4Planes: 1,
            bV4BitCount: 32,
            bV4V4Compression: BI_BITFIELDS,
            bV4RedMask: 255,
            bV4GreenMask: 0xff00,
            bV4BlueMask: 0xff0000,
            ..Default::default()
        };
        unsafe {
            let dc = GetDC(hwnd);
            if dc.is_null() {
                return Err(error("GetDC"));
            }
            let rows = SetDIBitsToDevice(
                dc,
                0,
                0,
                f.width,
                f.height,
                0,
                0,
                0,
                f.height,
                f.data.as_ptr().cast(),
                std::ptr::from_ref(&header).cast(),
                DIB_RGB_COLORS,
            );
            ReleaseDC(hwnd, dc);
            if rows == 0 {
                return Err(error("SetDIBitsToDevice"));
            }
        }
        Ok(Self)
    }
}

use std::cell::Cell;
pub fn capture_pan(window: &impl HasWindowHandle, active: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
    if let Ok(handle) = hwnd(window) {
        unsafe {
            if active {
                SetCapture(handle);
            } else if GetCapture() == handle {
                ReleaseCapture();
            }
        }
    }
}

pub fn watch_pan(window: &impl HasWindowHandle, dragging: Rc<Cell<bool>>) -> Result<(), PalError> {
    unsafe extern "system" fn watch(
        h: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        data: usize,
    ) -> LRESULT {
        let ptr = data as *const Cell<bool>;
        // The subclass owns one strong reference until WM_NCDESTROY.
        unsafe {
            if msg == WM_CAPTURECHANGED && l as HWND != h {
                // Capture has already moved. Releasing here would cancel the new owner's drag.
                (*ptr).set(false);
            }
            if msg == WM_NCDESTROY {
                RemoveWindowSubclass(h, Some(watch), id);
                drop(Rc::from_raw(ptr));
            }
            DefSubclassProc(h, msg, w, l)
        }
    }
    let h = hwnd(window)?;
    let ptr = Rc::into_raw(dragging);
    if unsafe { SetWindowSubclass(h, Some(watch), 2, ptr as usize) } == 0 {
        unsafe {
            drop(Rc::from_raw(ptr));
        }
        return Err(error("SetWindowSubclass"));
    }
    Ok(())
}
