//! macOS ScreenCaptureKit pixel capture, CoreGraphics display topology, and Z-order window tree.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFNumberType, CFRetained, CFString, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDirectDisplayID, CGDisplayBounds,
    CGDisplayCopyDisplayMode, CGDisplayMode, CGDisplayPixelsHigh, CGDisplayPixelsWide,
    CGGetActiveDisplayList, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGMainDisplayID,
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerName, kCGWindowOwnerPID,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
    SCWindow,
};
use schim_core::{
    DisplayId, LogicalRect, MonitorInfo, MonitorTopology, PhysicalSize, RgbaFrame, WindowRectInfo,
};

use crate::macos::permissions;
use crate::{CapturedDisplayFrame, PalError, ScreenCapturer};

#[derive(Debug, Default)]
pub struct MacScreenCapturer;

impl MacScreenCapturer {
    pub fn new() -> Self {
        Self
    }

    /// Generates a clear synthetic Retina-scaled grid test pattern when Screen Recording TCC
    /// is unavailable in headless/CI environments so UI and GPU export pipelines stay verifiable.
    pub fn synthetic_diagnostic_frame(width: u32, height: u32, scale_factor: f32) -> Arc<RgbaFrame> {
        let mut data = vec![0u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                let grid = (x % 32 == 0) || (y % 32 == 0);
                if grid {
                    data[idx] = 72;
                    data[idx + 1] = 88;
                    data[idx + 2] = 114;
                } else {
                    data[idx] = ((x * 255) / width.max(1)) as u8;
                    data[idx + 1] = ((y * 255) / height.max(1)) as u8;
                    data[idx + 2] = 128;
                }
                data[idx + 3] = 255;
            }
        }
        Arc::new(
            RgbaFrame::new(width, height, scale_factor, data)
                .expect("synthetic frame dimensions are valid"),
        )
    }
}

impl ScreenCapturer for MacScreenCapturer {
    fn displays(&self) -> Result<MonitorTopology, PalError> {
        enumerate_cg_displays()
    }

    fn capture_all_displays(&self) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        if !permissions::has_screen_capture_permission() {
            let _ = permissions::request_screen_capture_permission();
            if !permissions::has_screen_capture_permission() {
                return Err(PalError::PermissionDenied("Screen Recording"));
            }
        }

        let topology = enumerate_cg_displays()?;
        let content = fetch_shareable_content()?;
        let sc_displays = unsafe { content.displays() };
        let empty_windows: Retained<NSArray<SCWindow>> = NSArray::new();

        let mut captured = Vec::with_capacity(sc_displays.count());
        for i in 0..sc_displays.count() {
            let sc_disp: Retained<SCDisplay> = sc_displays.objectAtIndex(i);
            let display_id = unsafe { sc_disp.displayID() };
            let monitor = topology.monitor_by_id(DisplayId(display_id));
            let (phys_w, phys_h, scale_factor) = match monitor {
                Some(m) => (
                    m.physical_size.width.max(1),
                    m.physical_size.height.max(1),
                    m.scale_factor,
                ),
                None => {
                    let pw = CGDisplayPixelsWide(display_id).max(1) as u32;
                    let ph = CGDisplayPixelsHigh(display_id).max(1) as u32;
                    let pt_w = unsafe { sc_disp.width() }.max(1) as f32;
                    (pw, ph, (pw as f32 / pt_w).max(1.0))
                }
            };

            let cg_img = capture_sc_display_image(&sc_disp, &empty_windows, phys_w, phys_h)?;
            let frame = cg_image_to_rgba_frame(&cg_img, scale_factor)?;
            captured.push(CapturedDisplayFrame {
                display_id: DisplayId(display_id),
                frame: Arc::new(frame),
            });
        }

        if captured.is_empty() {
            return Err(PalError::CaptureFailed(
                "ScreenCaptureKit returned zero displays".into(),
            ));
        }

        Ok(captured)
    }

    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError> {
        enumerate_onscreen_windows()
    }
}

/// Enumerates all active macOS displays using CoreGraphics global top-left display coordinates.
pub fn enumerate_cg_displays() -> Result<MonitorTopology, PalError> {
    let mut ids = [0 as CGDirectDisplayID; 16];
    let mut count: u32 = 0;
    let err = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if err.0 != 0 {
        return Err(PalError::CaptureFailed(format!(
            "CGGetActiveDisplayList failed with CGError {}",
            err.0
        )));
    }

    let main_id = CGMainDisplayID();
    let mut monitors = Vec::with_capacity(count as usize);

    for &id in &ids[..count as usize] {
        let bounds = CGDisplayBounds(id);
        let (phys_w, phys_h) = match CGDisplayCopyDisplayMode(id) {
            Some(mode) => (
                CGDisplayMode::pixel_width(Some(&mode)).max(1) as u32,
                CGDisplayMode::pixel_height(Some(&mode)).max(1) as u32,
            ),
            None => (
                CGDisplayPixelsWide(id).max(1) as u32,
                CGDisplayPixelsHigh(id).max(1) as u32,
            ),
        };
        let scale_factor = if bounds.size.width > 1.0 {
            (phys_w as f64 / bounds.size.width) as f32
        } else {
            1.0
        };
        monitors.push(MonitorInfo {
            id: DisplayId(id),
            name: if id == main_id {
                format!("Main Display ({})", id)
            } else {
                format!("Display ({})", id)
            },
            logical_rect: LogicalRect::new(
                bounds.origin.x,
                bounds.origin.y,
                bounds.size.width,
                bounds.size.height,
            ),
            physical_size: PhysicalSize::new(phys_w, phys_h),
            scale_factor: scale_factor.max(1.0),
            is_primary: id == main_id,
        });
    }

    Ok(MonitorTopology::new(monitors))
}

/// Enumerates visible normal-layer windows front-to-back in global top-left logical coordinates.
pub fn enumerate_onscreen_windows() -> Result<Vec<WindowRectInfo>, PalError> {
    let opts = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(arr) = CGWindowListCopyWindowInfo(opts, 0) else {
        return Ok(Vec::new());
    };

    let self_pid = std::process::id() as i32;
    let count = arr.count();
    let mut result = Vec::with_capacity(count as usize);

    for idx in 0..count {
        let raw_dict = unsafe { arr.value_at_index(idx) } as *const CFDictionary;
        if raw_dict.is_null() {
            continue;
        }
        let dict = unsafe { &*raw_dict };

        let layer = dict_i32(dict, unsafe { kCGWindowLayer }).unwrap_or(-1);
        if layer != 0 {
            continue;
        }
        let on_screen = dict_bool(dict, unsafe { kCGWindowIsOnscreen }).unwrap_or(true);
        if !on_screen {
            continue;
        }
        let alpha = dict_f64(dict, unsafe { kCGWindowAlpha }).unwrap_or(1.0);
        if alpha <= 0.05 {
            continue;
        }
        let pid = dict_i32(dict, unsafe { kCGWindowOwnerPID }).unwrap_or(0);
        if pid == self_pid {
            continue;
        }

        let Some(bounds) = dict_cg_rect(dict, unsafe { kCGWindowBounds }) else {
            continue;
        };
        if bounds.size.width < 12.0 || bounds.size.height < 12.0 {
            continue;
        }

        let window_id = dict_i32(dict, unsafe { kCGWindowNumber }).unwrap_or(0) as u32;
        let owner_name = dict_string(dict, unsafe { kCGWindowOwnerName }).unwrap_or_default();
        let title = dict_string(dict, unsafe { kCGWindowName }).unwrap_or_default();

        result.push(WindowRectInfo {
            window_id,
            owner_pid: pid,
            title,
            owner_name,
            logical_rect: LogicalRect::new(
                bounds.origin.x,
                bounds.origin.y,
                bounds.size.width,
                bounds.size.height,
            ),
            z_order: result.len(),
        });
    }

    Ok(result)
}

pub(crate) fn fetch_shareable_content() -> Result<Retained<SCShareableContent>, PalError> {
    let (tx, rx) = mpsc::channel::<Result<Retained<SCShareableContent>, String>>();
    let block = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        if !err.is_null() {
            let err_ref = unsafe { &*err };
            let _ = tx.send(Err(err_ref.localizedDescription().to_string()));
            return;
        }
        if content.is_null() {
            let _ = tx.send(Err("SCShareableContent returned null".into()));
            return;
        }
        let retained = unsafe { Retained::retain(content) };
        match retained {
            Some(c) => {
                let _ = tx.send(Ok(c));
            }
            None => {
                let _ = tx.send(Err("failed to retain SCShareableContent".into()));
            }
        }
    });

    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false,
            true,
            &block,
        );
    }

    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| PalError::CaptureFailed("timed out fetching SCShareableContent".into()))?
        .map_err(PalError::CaptureFailed)
}

pub(crate) fn capture_sc_display_image(
    display: &SCDisplay,
    excluded_windows: &NSArray<SCWindow>,
    phys_w: u32,
    phys_h: u32,
) -> Result<CFRetained<CGImage>, PalError> {
    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            display,
            excluded_windows,
        )
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(phys_w as usize);
        config.setHeight(phys_h as usize);
        config.setShowsCursor(false);
        config.setScalesToFit(true);
    }

    let (tx, rx) = mpsc::channel::<Result<CFRetained<CGImage>, String>>();
    let block = RcBlock::new(move |img: *mut CGImage, err: *mut NSError| {
        if !err.is_null() {
            let err_ref = unsafe { &*err };
            let _ = tx.send(Err(err_ref.localizedDescription().to_string()));
            return;
        }
        let Some(nn) = NonNull::new(img) else {
            let _ = tx.send(Err("SCScreenshotManager returned null CGImage".into()));
            return;
        };
        let retained = unsafe { CFRetained::retain(nn) };
        let _ = tx.send(Ok(retained));
    });

    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&block),
        );
    }

    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| PalError::CaptureFailed("timed out capturing display via SCScreenshotManager".into()))?
        .map_err(PalError::CaptureFailed)
}

/// Converts a `CGImage` into a tightly packed top-left origin RGBA8 `RgbaFrame`.
pub fn cg_image_to_rgba_frame(img: &CGImage, scale_factor: f32) -> Result<RgbaFrame, PalError> {
    let width = CGImage::width(Some(img)) as u32;
    let height = CGImage::height(Some(img)) as u32;
    if width == 0 || height == 0 {
        return Err(PalError::CaptureFailed("captured CGImage is empty".into()));
    }

    let bytes_per_row = (width as usize) * 4;
    let mut data = vec![0u8; bytes_per_row * (height as usize)];

    let color_space = CGColorSpace::new_device_rgb().ok_or_else(|| {
        PalError::CaptureFailed("CGColorSpaceCreateDeviceRGB returned null".into())
    })?;
    let bitmap_info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;

    let ctx = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast::<c_void>(),
            width as usize,
            height as usize,
            8,
            bytes_per_row,
            Some(&color_space),
            bitmap_info,
        )
    }
    .ok_or_else(|| PalError::CaptureFailed("CGBitmapContextCreate returned null".into()))?;

    let rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&ctx), rect, Some(img));
    CGContext::flush(Some(&ctx));
    drop(ctx);

    // Unpremultiply alpha where needed (opaque screen capture normally has alpha=255).
    for px in data.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = f32::from(a) / 255.0;
            px[0] = ((f32::from(px[0]) / af).min(255.0)) as u8;
            px[1] = ((f32::from(px[1]) / af).min(255.0)) as u8;
            px[2] = ((f32::from(px[2]) / af).min(255.0)) as u8;
        }
    }

    RgbaFrame::new(width, height, scale_factor, data)
        .map_err(|e| PalError::CaptureFailed(e.to_string()))
}

fn dict_value<'a>(dict: &'a CFDictionary, key: &CFString) -> Option<*const c_void> {
    let ptr = unsafe { dict.value((key as *const CFString).cast::<c_void>()) };
    if ptr.is_null() {
        None
    } else {
        Some(ptr)
    }
}

fn dict_i32(dict: &CFDictionary, key: &CFString) -> Option<i32> {
    let ptr = dict_value(dict, key)? as *const CFNumber;
    let num = unsafe { &*ptr };
    let mut val: i32 = 0;
    let ok = unsafe { num.value(CFNumberType::SInt32Type, (&mut val as *mut i32).cast()) };
    ok.then_some(val)
}

fn dict_f64(dict: &CFDictionary, key: &CFString) -> Option<f64> {
    let ptr = dict_value(dict, key)? as *const CFNumber;
    let num = unsafe { &*ptr };
    let mut val: f64 = 0.0;
    let ok = unsafe { num.value(CFNumberType::Float64Type, (&mut val as *mut f64).cast()) };
    ok.then_some(val)
}

fn dict_bool(dict: &CFDictionary, key: &CFString) -> Option<bool> {
    dict_i32(dict, key).map(|v| v != 0)
}

fn dict_string(dict: &CFDictionary, key: &CFString) -> Option<String> {
    let ptr = dict_value(dict, key)? as *const CFString;
    let cf_str = unsafe { &*ptr };
    Some(cf_str.to_string())
}

fn dict_cg_rect(dict: &CFDictionary, key: &CFString) -> Option<CGRect> {
    let ptr = dict_value(dict, key)? as *const CFDictionary;
    let sub_dict = unsafe { &*ptr };
    let mut rect = CGRect::default();
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(Some(sub_dict), &mut rect) };
    ok.then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGBitmapContextCreateImage;
    use schim_core::ColorRgba;

    #[test]
    fn cg_display_and_window_enumeration_work() {
        let topo = enumerate_cg_displays().expect("display enumeration should succeed");
        assert!(!topo.monitors.is_empty());
        let primary = topo.primary_monitor().unwrap();
        assert!(primary.physical_size.width >= 1);

        let windows = enumerate_onscreen_windows().expect("window tree enumeration should succeed");
        // Should return a valid list (may be empty only in totally headless CI without loginwindow).
        assert!(windows.len() < 10_000);
    }

    #[test]
    fn cg_image_extraction_preserves_top_origin_and_rgba_channels() {
        // Draw into a 2x2 CGContext (user-space origin is bottom-left):
        // y=[1,2) is top row (red), y=[0,1) is bottom row (blue).
        let mut src = vec![0u8; 2 * 2 * 4];
        let cs = CGColorSpace::new_device_rgb().unwrap();
        let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
        let ctx = unsafe {
            CGBitmapContextCreate(src.as_mut_ptr().cast(), 2, 2, 8, 8, Some(&cs), info)
        }
        .unwrap();
        CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 0.0, 0.0, 1.0);
        CGContext::fill_rect(
            Some(&ctx),
            CGRect::new(CGPoint::new(0.0, 1.0), CGSize::new(2.0, 1.0)),
        );
        CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
        CGContext::fill_rect(
            Some(&ctx),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(2.0, 1.0)),
        );
        CGContext::flush(Some(&ctx));
        let cg_img = CGBitmapContextCreateImage(Some(&ctx)).unwrap();

        let extracted = cg_image_to_rgba_frame(&cg_img, 2.0).unwrap();
        assert_eq!(extracted.width, 2);
        assert_eq!(extracted.height, 2);
        assert_eq!(extracted.get_pixel(0, 0), Some(ColorRgba::rgb(255, 0, 0)));
        assert_eq!(extracted.get_pixel(0, 1), Some(ColorRgba::rgb(0, 0, 255)));
    }
}
