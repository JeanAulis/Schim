//! One-shot capture. Keep the native bitmap for only the monitor being read.
use std::{io, mem::size_of, ptr::null_mut, sync::Arc};

use schim_core::{
    DisplayId, LogicalRect, MonitorInfo, MonitorTopology, PhysicalSize, RgbaFrame, WindowRectInfo,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::{Dwm::*, Gdi::*},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

use crate::{CapturedDisplayFrame, PalError, ScreenCapturer};

fn error(api: &str) -> PalError {
    PalError::CaptureFailed(format!("{api}: {}", io::Error::last_os_error()))
}

pub(super) struct Display {
    pub(super) info: MonitorInfo,
    pub(super) bounds: RECT,
}

pub(super) fn monitors() -> Result<Vec<Display>, PalError> {
    let mut displays = Vec::<Display>::new();
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
        let displays = unsafe { &mut *(data as *mut Vec<Display>) };
        let mut native = MONITORINFOEXW::default();
        native.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut native.monitorInfo) } == 0 {
            return 0;
        }
        let bounds = native.monitorInfo.rcMonitor;
        let mut dpi = 96;
        let mut dpi_y = 96;
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } < 0 {
            dpi = 96;
        }
        let scale = f64::from(dpi.max(96)) / 96.0;
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 0 || height <= 0 {
            return 1;
        }
        let len = native
            .szDevice
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(native.szDevice.len());
        displays.push(Display {
            info: MonitorInfo {
                // USER handles have 32 significant bits on both Win32 and Win64.
                id: DisplayId(monitor as usize as u32),
                name: String::from_utf16_lossy(&native.szDevice[..len]),
                // Anchor each monitor at its physical desktop origin. Only offsets
                // inside a monitor are scaled; this keeps mixed-DPI bounds disjoint.
                logical_rect: LogicalRect::new(
                    bounds.left.into(),
                    bounds.top.into(),
                    f64::from(width) / scale,
                    f64::from(height) / scale,
                ),
                physical_size: PhysicalSize::new(width as u32, height as u32),
                scale_factor: scale as f32,
                is_primary: native.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            },
            bounds,
        });
        1
    }
    if unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(visit),
            &mut displays as *mut _ as LPARAM,
        )
    } == 0
    {
        return Err(error("EnumDisplayMonitors"));
    }
    Ok(displays)
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

fn snapshot(
    screen: &ScreenDc,
    display: &Display,
    cursor: Option<&Cursor>,
) -> Result<RgbaFrame, PalError> {
    let size = display.info.physical_size;
    let (w, h) = (size.width as i32, size.height as i32);
    let len = (size.width as usize)
        .checked_mul(size.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| PalError::CaptureFailed("frame too large".into()))?;
    let raw_dc = unsafe { CreateCompatibleDC(screen.0) };
    if raw_dc.is_null() {
        return Err(error("CreateCompatibleDC"));
    }
    let dc = MemoryDc(raw_dc);
    let raw_bitmap = unsafe { CreateCompatibleBitmap(screen.0, w, h) };
    if raw_bitmap.is_null() {
        return Err(error("CreateCompatibleBitmap"));
    }
    let bitmap = Bitmap(raw_bitmap);
    let old = unsafe { SelectObject(dc.0, bitmap.0) };
    if old.is_null() {
        return Err(error("SelectObject"));
    }
    let copied = unsafe {
        BitBlt(
            dc.0,
            0,
            0,
            w,
            h,
            screen.0,
            display.bounds.left,
            display.bounds.top,
            SRCCOPY | CAPTUREBLT,
        )
    };
    let copy_error = (copied == 0).then(|| error("BitBlt"));
    if let Some(cursor) = cursor {
        unsafe {
            DrawIconEx(
                dc.0,
                cursor.x - display.bounds.left,
                cursor.y - display.bounds.top,
                cursor.icon,
                0,
                0,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
    // Destroy the memory DC before reading the bitmap, including on copy failure.
    drop(dc);
    if let Some(err) = copy_error {
        return Err(err);
    }

    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0; len];
    if unsafe {
        GetDIBits(
            screen.0,
            bitmap.0,
            0,
            size.height,
            data.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        )
    } != h
    {
        return Err(error("GetDIBits"));
    }
    drop(bitmap);
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    RgbaFrame::new(size.width, size.height, display.info.scale_factor, data)
        .map_err(|e| PalError::CaptureFailed(e.to_string()))
}

#[derive(Debug, Default)]
pub struct WindowsScreenCapturer;
impl WindowsScreenCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for WindowsScreenCapturer {
    fn displays(&self) -> Result<MonitorTopology, PalError> {
        Ok(MonitorTopology::new(
            monitors()?.into_iter().map(|d| d.info).collect(),
        ))
    }

    fn capture_all_displays(&self) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        self.capture_displays(&self.displays()?)
    }

    fn capture_displays(
        &self,
        topology: &MonitorTopology,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        self.capture_displays_with_options(topology, Default::default())
    }

    fn capture_displays_with_options(
        &self,
        topology: &MonitorTopology,
        options: crate::CaptureOptions,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        capture(topology, options, None)
    }

    fn capture_behind_overlays(
        &self,
        topology: &MonitorTopology,
        _: &[u32],
        _: bool,
        options: crate::CaptureOptions,
        trace: crate::CaptureTrace,
        feedback: Option<&crate::CaptureFeedback<'_>>,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        capture(topology, options, feedback.map(|f| (trace, f)))
    }

    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError> {
        let mut state = WindowList {
            displays: monitors()?,
            windows: Vec::new(),
        };
        if unsafe { EnumWindows(Some(visit_window), &mut state as *mut _ as LPARAM) } == 0 {
            return Err(error("EnumWindows"));
        }
        Ok(state.windows)
    }
}

struct WindowList {
    displays: Vec<Display>,
    windows: Vec<WindowRectInfo>,
}

fn process_name(pid: u32) -> String {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return String::new();
        }
        std::path::Path::new(&String::from_utf16_lossy(&path[..len as usize]))
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

#[test]
fn process_names_are_best_effort() {
    assert!(process_name(0).is_empty());
    assert_eq!(
        process_name(std::process::id()),
        std::env::current_exe()
            .unwrap()
            .file_stem()
            .unwrap()
            .to_string_lossy()
    );
}

unsafe extern "system" fn visit_window(hwnd: HWND, data: LPARAM) -> i32 {
    let state = unsafe { &mut *(data as *mut WindowList) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == std::process::id()
        || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || hwnd == GetShellWindow() }
    {
        return 1;
    }
    let mut cloaked = 0u32;
    let mut rect = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        );
        if cloaked != 0 {
            return 1;
        }
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) < 0
            && GetWindowRect(hwnd, &mut rect) == 0
        {
            return 1;
        }
    }
    let mut affinity = WDA_NONE;
    if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) } != 0 && affinity != WDA_NONE {
        return 1;
    }
    let owner_name = process_name(pid);
    // Split a window spanning monitors before converting from pixels to logical offsets.
    for d in &state.displays {
        let l = rect.left.max(d.bounds.left);
        let t = rect.top.max(d.bounds.top);
        let r = rect.right.min(d.bounds.right);
        let b = rect.bottom.min(d.bounds.bottom);
        if r <= l || b <= t {
            continue;
        }
        let scale = f64::from(d.info.scale_factor);
        state.windows.push(WindowRectInfo {
            window_id: hwnd as usize as u32,
            owner_pid: pid as i32,
            title: String::new(),
            owner_name: owner_name.clone(),
            logical_rect: LogicalRect::new(
                d.info.logical_rect.x + f64::from(l - d.bounds.left) / scale,
                d.info.logical_rect.y + f64::from(t - d.bounds.top) / scale,
                f64::from(r - l) / scale,
                f64::from(b - t) / scale,
            ),
            z_order: state.windows.len(),
        });
    }
    1
}

struct Cursor {
    icon: HICON,
    x: i32,
    y: i32,
}

impl Cursor {
    fn current() -> Option<Self> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetCursorInfo(&mut info) == 0 || info.flags != CURSOR_SHOWING {
                return None;
            }
            let icon = CopyIcon(info.hCursor);
            if icon.is_null() {
                return None;
            }
            let mut hotspot = ICONINFO::default();
            if GetIconInfo(icon, &mut hotspot) == 0 {
                DestroyIcon(icon);
                return None;
            }
            for bitmap in [hotspot.hbmMask, hotspot.hbmColor] {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
            }
            Some(Self {
                icon,
                x: info.ptScreenPos.x - hotspot.xHotspot as i32,
                y: info.ptScreenPos.y - hotspot.yHotspot as i32,
            })
        }
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.icon);
        }
    }
}

pub fn pointer_location(topology: &MonitorTopology) -> Option<(DisplayId, schim_core::PointF)> {
    let mut pt = Default::default();
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return None;
    }
    let id = DisplayId(unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONULL) } as usize as u32);
    let m = topology.monitor_by_id(id)?;
    // Monitor origins are desktop pixels. Scale only the monitor-local offset.
    let s = f64::from(m.scale_factor);
    Some((
        m.id,
        schim_core::PointF::new(
            ((f64::from(pt.x) - m.logical_rect.x) / s) as f32,
            ((f64::from(pt.y) - m.logical_rect.y) / s) as f32,
        ),
    ))
}

fn capture(
    topology: &MonitorTopology,
    options: crate::CaptureOptions,
    feedback: Option<(crate::CaptureTrace, &crate::CaptureFeedback<'_>)>,
) -> Result<Vec<CapturedDisplayFrame>, PalError> {
    let displays = monitors()?;
    let mut order: Vec<_> = topology.monitors.iter().collect();
    let priority = feedback.and_then(|(_, f)| f.priority);
    order.sort_by_key(|m| (Some(m.id) != priority, !m.is_primary));
    let raw = unsafe { GetDC(null_mut()) };
    if raw.is_null() {
        return Err(error("GetDC"));
    }
    let screen = ScreenDc(raw);
    let cursor = options.show_cursor.then(Cursor::current).flatten();
    order
        .into_iter()
        .map(|m| {
            let display = displays
                .iter()
                .find(|d| {
                    d.info.id == m.id
                        && d.info.physical_size == m.physical_size
                        && d.info.logical_rect == m.logical_rect
                })
                .ok_or_else(|| PalError::CaptureFailed("display configuration changed".into()))?;
            let frame = Arc::new(snapshot(&screen, display, cursor.as_ref())?);
            if let Some((trace, f)) = feedback {
                (f.preview)(crate::CapturePreview {
                    display: m.id,
                    callback_us: trace.elapsed_us(),
                    frame: frame.clone(),
                });
            }
            Ok(CapturedDisplayFrame {
                display_id: m.id,
                frame,
            })
        })
        .collect()
}

pub(super) fn snapshot_region(display: &Display) -> Result<RgbaFrame, PalError> {
    // Region capturers move from the UI thread to the stitching thread.
    // Acquire and release the desktop DC on the same thread.
    let raw = unsafe { GetDC(null_mut()) };
    if raw.is_null() {
        return Err(error("GetDC"));
    }
    snapshot(&ScreenDc(raw), display, None)
}
