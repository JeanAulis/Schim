//! Native AppKit window/panel configuration for capture overlays and floating pin windows.

use std::path::{Path, PathBuf};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSApplication, NSBackingStoreType, NSColor, NSFont, NSModalResponseOK,
    NSOpenPanel, NSRunningApplication, NSSavePanel, NSTextView, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use schim_core::LogicalRect;

use crate::PalError;

/// Extracts retained AppKit `(NSView, NSWindow)` from a `raw-window-handle` window on the main thread.
pub fn appkit_view_and_window(
    window: &impl HasWindowHandle,
) -> Result<(Retained<NSView>, Retained<NSWindow>), PalError> {
    if MainThreadMarker::new().is_none() {
        return Err(PalError::WindowFailed(
            "AppKit window manipulation must run on main thread".into(),
        ));
    }
    let handle = window
        .window_handle()
        .map_err(|e| PalError::WindowFailed(e.to_string()))?;
    match handle.as_raw() {
        RawWindowHandle::AppKit(appkit) => {
            let view: Retained<NSView> =
                unsafe { Retained::retain(appkit.ns_view.as_ptr().cast()) }
                    .ok_or_else(|| PalError::WindowFailed("failed to retain NSView".into()))?;
            let ns_win = view.window().ok_or_else(|| {
                PalError::WindowFailed("NSView is not attached to NSWindow".into())
            })?;
            Ok((view, ns_win))
        }
        _ => Err(PalError::WindowFailed(
            "expected AppKit window handle".into(),
        )),
    }
}

/// Configures a window as an above-menubar, all-Spaces capture overlay hidden from OS capture/recording.
pub fn configure_capture_overlay_window(
    window: &impl HasWindowHandle,
    logical_rect: Option<LogicalRect>,
) -> Result<(), PalError> {
    let overlay = prepare_overlay(window, logical_rect, &NSColor::clearColor())?;
    focus_overlay(&overlay);
    Ok(())
}

/// Give WindowServer a nonzero hit-test surface before Metal has presented a frame.
/// The opaque screenshot will cover this background. Exclude this window by ID in SCK.
pub fn show_capture_input_window(
    window: &impl HasWindowHandle,
    rect: LogicalRect,
) -> Result<u32, PalError> {
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.02);
    let overlay = prepare_overlay(window, Some(rect), &tint)?;
    // The source may have a transient menu which closes on resigning key.
    // Keep early drags on our own window without activating Schim to do so.
    overlay.orderFrontRegardless();
    Ok(overlay.windowNumber() as u32)
}

fn prepare_overlay(
    window: &impl HasWindowHandle,
    logical_rect: Option<LogicalRect>,
    background: &NSColor,
) -> Result<Retained<NSWindow>, PalError> {
    let (_view, ns_win) = appkit_view_and_window(window)?;
    ns_win.setOpaque(false);
    ns_win.setBackgroundColor(Some(background));
    ns_win.setHasShadow(false);
    // Above menubar, Dock, and fullscreen Space transitions (kCGScreenSaverWindowLevel = 1000).
    ns_win.setLevel(1000);
    ns_win.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary,
    );
    // Exclude Schim's own overlay from OS screen capture & recordings.
    ns_win.setSharingType(NSWindowSharingType::None);

    if let Some(rect) = logical_rect {
        set_window_top_left_frame(&ns_win, rect);
    }
    Ok(ns_win)
}

fn focus_overlay(ns_win: &NSWindow) {
    // Under `ActivationPolicy::Accessory` a global hotkey does not activate Schim, so without this
    // the overlay only receives key events (e.g. Esc) after the first mouse click activates it.
    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
    ns_win.makeKeyAndOrderFront(None);
}

/// One foreground handoff per snapshot, independent of the number of displays.
/// Keep an application reference, never a title, a PID to reactivate, or pixels.
pub struct CaptureFocus {
    previous: Option<Retained<NSRunningApplication>>,
    trace: crate::CaptureTrace,
}

impl CaptureFocus {
    pub fn begin(trace: crate::CaptureTrace) -> Self {
        let previous = NSWorkspace::sharedWorkspace().frontmostApplication();
        tracing::debug!(
            capture = trace.id,
            elapsed_us = trace.elapsed_us(),
            external = previous
                .as_ref()
                .is_some_and(|app| *app != NSRunningApplication::currentApplication()),
            "capture focus deferred"
        );
        Self { previous, trace }
    }

    pub fn source_is_frontmost(&self) -> bool {
        self.previous == NSWorkspace::sharedWorkspace().frontmostApplication()
    }

    /// Call only after the worker has finished the entire snapshot, including
    /// any retries. A preview from one display is not a safe handoff point.
    pub fn take_keyboard(&self, window: &impl HasWindowHandle) -> Result<bool, PalError> {
        let (_, overlay) = appkit_view_and_window(window)?;
        let already_key =
            overlay.isKeyWindow() && NSRunningApplication::currentApplication().isActive();
        let can_focus = already_key || self.source_is_frontmost();
        if can_focus && !already_key {
            focus_overlay(&overlay);
        }
        tracing::debug!(
            capture = self.trace.id,
            elapsed_us = self.trace.elapsed_us(),
            already_key,
            can_focus,
            "capture keyboard handoff"
        );
        Ok(can_focus)
    }

    /// Only the still-focused selection may return focus. A user who has
    /// switched apps, opened another window or hidden the source wins.
    pub fn restore(self, selection_has_focus: bool) {
        let Some(previous) = self.previous else {
            return;
        };
        let current = NSRunningApplication::currentApplication();
        let eligible = selection_has_focus
            && previous != current
            && current.isActive()
            && !previous.isHidden()
            && !previous.isTerminated();
        let requested = eligible
            && previous.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        tracing::debug!(
            capture = self.trace.id,
            selection_has_focus,
            eligible,
            requested,
            "capture focus released"
        );
    }
}

/// Configures a floating borderless pin window (prepared for Phase 2 pin windows).
pub fn configure_pin_window(
    window: &impl HasWindowHandle,
    has_shadow: bool,
    mouse_passthrough: bool,
    opacity: f64,
) -> Result<(), PalError> {
    let (_view, ns_win) = appkit_view_and_window(window)?;
    ns_win.setOpaque(false);
    ns_win.setBackgroundColor(Some(&NSColor::clearColor()));
    ns_win.setHasShadow(has_shadow);
    ns_win.setLevel(25); // NSStatusWindowLevel
    ns_win.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    ns_win.setIgnoresMouseEvents(mouse_passthrough);
    ns_win.setAlphaValue(opacity.clamp(0.1, 1.0));
    Ok(())
}

pub fn configure_recording_done_hud(
    window: &impl HasWindowHandle,
    rect: LogicalRect,
) -> Result<(), PalError> {
    let (_view, ns_win) = appkit_view_and_window(window)?;
    ns_win.setSharingType(NSWindowSharingType::None);
    place_and_configure_pin_window(window, Some(rect), true, false, 1.0)
}

/// Positions a floating Pin window (when `initial_rect` is supplied) and applies its AppKit flags.
pub fn place_and_configure_pin_window(
    window: &impl HasWindowHandle,
    initial_rect: Option<LogicalRect>,
    has_shadow: bool,
    mouse_passthrough: bool,
    opacity: f64,
) -> Result<(), PalError> {
    if let Some(rect) = initial_rect {
        let (_view, ns_win) = appkit_view_and_window(window)?;
        set_window_top_left_frame(&ns_win, rect);
    }
    configure_pin_window(window, has_shadow, mouse_passthrough, opacity)
}

/// Positions an `NSWindow` using global top-left logical coordinates (matching CoreGraphics / winit).
pub fn set_window_top_left_frame(ns_win: &NSWindow, rect: LogicalRect) {
    use objc2_app_kit::NSScreen;
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::MainThreadMarker;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let primary_h = NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(1080.0);
    let ns_y = primary_h - (rect.y + rect.height);
    let frame = CGRect::new(
        CGPoint::new(rect.x, ns_y),
        CGSize::new(rect.width.max(1.0), rect.height.max(1.0)),
    );
    if ns_win.frame() != frame {
        ns_win.setFrame_display(frame, true);
    }
}

/// Brings a standard titled window (such as Shortcut Settings) to the foreground and focuses it,
/// even while `SchimApp` runs under `ActivationPolicy::Accessory`.
pub fn focus_regular_window(window: &impl HasWindowHandle) -> Result<(), PalError> {
    let mtm = MainThreadMarker::new().ok_or_else(|| {
        PalError::WindowFailed("focus_regular_window must run on main thread".into())
    })?;
    let (_view, ns_win) = appkit_view_and_window(window)?;
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    ns_win.setLevel(3); // NSFloatingWindowLevel
    ns_win.makeKeyAndOrderFront(None);
    Ok(())
}

/// Opens a local file (such as `config.toml`) with the system default editor/application.
pub fn open_file_in_default_app(path: &Path) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let ws = NSWorkspace::sharedWorkspace();
    let _ = ws.openURL(&url);
}

/// Opens an `https://` URL in the user's default browser.
pub fn open_url_in_browser(url: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(url))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

/// Displays a native macOS folder selection dialog and returns the chosen path.
pub fn choose_directory_dialog(initial_dir: Option<&Path>) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);

    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setCanCreateDirectories(true);
    // Above NSFloatingWindowLevel (3) used by the Settings window.
    panel.setLevel(8);
    if let Some(dir) = initial_dir
        && dir.exists()
    {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
        panel.setDirectoryURL(Some(&url));
    }

    if panel.runModal() == NSModalResponseOK {
        panel
            .URL()
            .and_then(|url| url.path().map(|p| PathBuf::from(p.to_string())))
    } else {
        None
    }
}

/// Displays a native macOS Save panel (`NSSavePanel`) pre-filled with `default_name` and
/// optional `initial_dir` / `allowed_extensions`, returning the chosen destination path.
pub fn choose_save_file_dialog(
    initial_dir: Option<&Path>,
    default_name: &str,
    allowed_extensions: &[&str],
) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);

    let panel = NSSavePanel::savePanel(mtm);
    panel.setCanCreateDirectories(true);
    panel.setExtensionHidden(false);
    panel.setCanSelectHiddenExtension(true);
    panel.setNameFieldStringValue(&NSString::from_str(default_name));
    // Above NSFloatingWindowLevel (3) used by the Settings window.
    panel.setLevel(8);
    if !allowed_extensions.is_empty() {
        let exts: Vec<Retained<NSString>> = allowed_extensions
            .iter()
            .map(|ext| NSString::from_str(ext))
            .collect();
        let arr = NSArray::from_retained_slice(&exts);
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&arr));
    }
    if let Some(dir) = initial_dir
        && dir.exists()
    {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
        panel.setDirectoryURL(Some(&url));
    }

    if panel.runModal() == NSModalResponseOK {
        panel
            .URL()
            .and_then(|url| url.path().map(|p| PathBuf::from(p.to_string())))
    } else {
        None
    }
}

/// Shows a native macOS warning alert on the main thread when a background operation fails
/// and no Settings window is open to display the status banner.
pub fn show_warning_alert(title: &str, message: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    let _ = alert.runModal();
}

/// Lightweight, zero-GPU-swapchain native status pill matching Schim's green (success) and
/// red (error) status feedback palette. Click-through and excluded from screen capture.
pub struct MacStatusToast {
    window: Retained<NSWindow>,
}

/// Computes wrapped pill dimensions and bounded display text for `MacStatusToast` so long paths
/// or error messages expand cleanly up to 3 lines (with ellipsis beyond) instead of clipping.
fn toast_layout_for_message(message: &str) -> (String, f64, f64) {
    const MIN_WIDTH: f64 = 200.0;
    const MAX_WIDTH: f64 = 560.0;
    const HORIZ_CHROME: f64 = 48.0;
    const MAX_TEXT_W: f64 = MAX_WIDTH - HORIZ_CHROME;
    const MAX_LINES: usize = 3;
    const LINE_H: f64 = 18.0;
    const VERT_PAD: f64 = 18.0;

    let char_w = |c: char| -> f64 { if c.is_ascii() { 7.8 } else { 13.8 } };
    let est_w: f64 = message.chars().map(char_w).sum();
    let max_budget = MAX_TEXT_W * (MAX_LINES as f64) * 0.92;
    let display = if est_w <= max_budget {
        message.to_string()
    } else {
        let mut out = String::new();
        let mut used = 0.0;
        let cap = (max_budget - 14.0).max(40.0);
        for c in message.chars() {
            let cw = char_w(c);
            if used + cw > cap {
                break;
            }
            out.push(c);
            used += cw;
        }
        out.push('…');
        out
    };

    let display_w: f64 = display.chars().map(char_w).sum();
    let width = (display_w + HORIZ_CHROME).clamp(MIN_WIDTH, MAX_WIDTH);
    let inner_w = (width - HORIZ_CHROME).max(80.0);
    let explicit_lines = display.lines().count().max(1);
    let wrapped_lines = display
        .lines()
        .map(|line| {
            let lw: f64 = line.chars().map(char_w).sum();
            ((lw / inner_w).ceil() as usize).max(1)
        })
        .sum::<usize>()
        .max(explicit_lines)
        .min(MAX_LINES);
    let height = (VERT_PAD + LINE_H * (wrapped_lines as f64)).clamp(36.0, 72.0);
    (display, width, height)
}

impl MacStatusToast {
    pub fn show(message: &str, is_error: bool) -> Result<Self, PalError> {
        use objc2_app_kit::{NSEvent, NSScreen};
        use objc2_quartz_core::CALayer;

        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PalError::WindowFailed("status toast must be created on main thread".into())
        })?;

        let (display_msg, width, height) = toast_layout_for_message(message);

        let mouse = NSEvent::mouseLocation();
        let screens = NSScreen::screens(mtm);
        let target_screen = (0..screens.count())
            .map(|i| screens.objectAtIndex(i))
            .find(|s| {
                let f = s.frame();
                mouse.x >= f.origin.x
                    && mouse.x <= f.origin.x + f.size.width
                    && mouse.y >= f.origin.y
                    && mouse.y <= f.origin.y + f.size.height
            })
            .or_else(|| NSScreen::mainScreen(mtm))
            .or_else(|| screens.firstObject());

        let (x, ns_y) = target_screen
            .map(|s| {
                let vf = s.visibleFrame();
                (
                    vf.origin.x + (vf.size.width - width) * 0.5,
                    vf.origin.y + 48.0,
                )
            })
            .unwrap_or((120.0, 64.0));

        let frame = CGRect::new(CGPoint::new(x, ns_y), CGSize::new(width, height));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        window.setIgnoresMouseEvents(true);
        // One level above capture overlay (1000) so non-blocking error toasts remain visible
        // even during an active capture session without blocking input or appearing in captures.
        window.setLevel(1001);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        window.setSharingType(NSWindowSharingType::None);

        let (accent_r, accent_g, accent_b) = if is_error {
            (224.0 / 255.0, 108.0 / 255.0, 108.0 / 255.0)
        } else {
            (83.0 / 255.0, 208.0 / 255.0, 133.0 / 255.0)
        };

        if let Some(view) = window.contentView() {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                layer.setCornerRadius(10.0);
                layer.setMasksToBounds(true);
                let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
                    24.0 / 255.0,
                    24.0 / 255.0,
                    27.0 / 255.0,
                    0.94,
                );
                layer.setBackgroundColor(Some(&bg.CGColor()));
                layer.setBorderWidth(1.0);
                let border =
                    NSColor::colorWithSRGBRed_green_blue_alpha(accent_r, accent_g, accent_b, 0.55);
                layer.setBorderColor(Some(&border.CGColor()));

                let dot = CALayer::layer();
                dot.setFrame(CGRect::new(
                    CGPoint::new(14.0, (height - 8.0) * 0.5),
                    CGSize::new(8.0, 8.0),
                ));
                dot.setCornerRadius(4.0);
                let dot_color =
                    NSColor::colorWithSRGBRed_green_blue_alpha(accent_r, accent_g, accent_b, 1.0);
                dot.setBackgroundColor(Some(&dot_color.CGColor()));
                layer.addSublayer(&dot);
            }

            let text_rect = CGRect::new(
                CGPoint::new(28.0, 6.0),
                CGSize::new((width - 38.0).max(80.0), height - 12.0),
            );
            let tv = NSTextView::initWithFrame(NSTextView::alloc(mtm), text_rect);
            tv.setEditable(false);
            tv.setSelectable(false);
            tv.setDrawsBackground(false);
            tv.setBackgroundColor(&NSColor::clearColor());
            tv.setRichText(false);
            let fg = NSColor::colorWithSRGBRed_green_blue_alpha(accent_r, accent_g, accent_b, 1.0);
            tv.setTextColor(Some(&fg));
            let font = NSFont::systemFontOfSize(12.5);
            tv.setFont(Some(&font));
            tv.setString(&NSString::from_str(&display_msg));
            view.addSubview(&tv);
        }

        window.orderFrontRegardless();
        Ok(Self { window })
    }
}

impl Drop for MacStatusToast {
    fn drop(&mut self) {
        self.window.orderOut(None);
        self.window.close();
    }
}

pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// The user's double-click interval from System Settings (`NSEvent.doubleClickInterval`),
/// in seconds.
pub fn double_click_interval_secs() -> f64 {
    objc2_app_kit::NSEvent::doubleClickInterval()
}

/// Zero-GPU-swapchain, transparent, click-through native `NSWindow` border showing the
/// active scrolling-capture region without stealing focus or appearing in captured frames.
pub struct MacScrollFrameOverlay {
    window: Retained<NSWindow>,
}

impl MacScrollFrameOverlay {
    pub fn open(global_rect: LogicalRect) -> Result<Self, PalError> {
        // Pad outward by border thickness so the stroke frames the region cleanly from outside.
        let pad = 2.5;
        let padded = LogicalRect::new(
            global_rect.x - pad,
            global_rect.y - pad,
            global_rect.width + pad * 2.0,
            global_rect.height + pad * 2.0,
        );

        let overlay = Self::create(padded)?;
        let window = &overlay.window;
        if let Some(view) = window.contentView() {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                layer.setBorderWidth(2.5);
                layer.setCornerRadius(3.0);
                let color = NSColor::colorWithSRGBRed_green_blue_alpha(0.133, 0.773, 0.369, 0.95);
                layer.setBorderColor(Some(&color.CGColor()));
            }
        }

        window.orderFrontRegardless();
        Ok(overlay)
    }

    fn create(padded: LogicalRect) -> Result<Self, PalError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PalError::WindowFailed("capture frame overlay must be created on main thread".into())
        })?;
        let initial_frame = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(padded.width.max(16.0), padded.height.max(16.0)),
        );
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                initial_frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        // One level above capture overlay (1000) so non-blocking error toasts remain visible
        // even during an active capture session without blocking input or appearing in captures.
        window.setLevel(1001);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        window.setSharingType(NSWindowSharingType::None);
        set_window_top_left_frame(&window, padded);

        Ok(Self { window })
    }

    /// Switches the border color between healthy green and warning amber (e.g. scrolled too fast).
    pub fn set_warning(&self, warning: bool) {
        if let Some(view) = self.window.contentView()
            && let Some(layer) = view.layer()
        {
            let color = if warning {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.961, 0.620, 0.043, 0.98)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.133, 0.773, 0.369, 0.95)
            };
            layer.setBorderColor(Some(&color.CGColor()));
        }
    }
}

impl Drop for MacScrollFrameOverlay {
    fn drop(&mut self) {
        self.window.orderOut(None);
        self.window.close();
    }
}

/// Uses the same click-through window and teardown as scrolling capture.
pub struct RecordingFrame {
    overlay: MacScrollFrameOverlay,
    stroke: Retained<objc2_quartz_core::CALayer>,
    display: schim_core::DisplayId,
    region: Option<LogicalRect>,
}

fn recording_bounds(
    display: schim_core::DisplayId,
    region: Option<LogicalRect>,
) -> Option<LogicalRect> {
    let bounds = objc2_core_graphics::CGDisplayBounds(display.0);
    let screen = LogicalRect::new(
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    );
    recording_frame_rect(screen, region)
}

fn recording_frame_rect(screen: LogicalRect, region: Option<LogicalRect>) -> Option<LogicalRect> {
    // Match SCStream's display-local source rect and minimum size. Only the
    // intersection with the recorded display is actually captured.
    let source = match region {
        Some(r) => LogicalRect::new(
            screen.x + r.x.max(0.),
            screen.y + r.y.max(0.),
            r.width.max(16.),
            r.height.max(16.),
        ),
        None => screen,
    };
    let r = source.intersect(&screen)?;
    // Keep the stroke outside except at physical screen edges where it would disappear.
    let left = (r.x.floor() - 3.).max(screen.x);
    let top = (r.y.floor() - 3.).max(screen.y);
    let right = (r.right().ceil() + 3.).min(screen.right());
    let bottom = (r.bottom().ceil() + 3.).min(screen.bottom());
    Some(LogicalRect::new(left, top, right - left, bottom - top))
}

impl RecordingFrame {
    pub fn open(
        display: schim_core::DisplayId,
        region: Option<LogicalRect>,
    ) -> Result<Self, PalError> {
        use objc2_quartz_core::{CAAutoresizingMask, CALayer};
        let rect = recording_bounds(display, region)
            .ok_or_else(|| PalError::WindowFailed("recording region outside display".into()))?;
        let overlay = MacScrollFrameOverlay::create(rect)?;
        let view = overlay
            .window
            .contentView()
            .ok_or_else(|| PalError::WindowFailed("missing recording frame view".into()))?;
        view.setWantsLayer(true);
        let layer = view
            .layer()
            .ok_or_else(|| PalError::WindowFailed("missing recording frame layer".into()))?;
        layer.setBorderWidth(1.);
        layer.setBorderColor(Some(&NSColor::blackColor().CGColor()));
        // A dark outer keyline preserves contrast on light backgrounds.
        let outline = CALayer::layer();
        outline.setFrame(layer.bounds());
        outline.setAutoresizingMask(
            CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
        );
        outline.setBorderWidth(3.);
        layer.addSublayer(&outline);
        let frame = Self {
            overlay,
            stroke: outline,
            display,
            region,
        };
        frame.set_paused(false);
        frame.overlay.window.orderFrontRegardless();
        Ok(frame)
    }

    pub fn set_paused(&self, paused: bool) {
        let color = if paused {
            NSColor::colorWithSRGBRed_green_blue_alpha(1., 0.76, 0.12, 1.)
        } else {
            NSColor::colorWithSRGBRed_green_blue_alpha(1., 0.22, 0.25, 1.)
        };
        self.stroke.setBorderColor(Some(&color.CGColor()));
    }

    pub fn refresh(&self) {
        let window = &self.overlay.window;
        if let Some(rect) = recording_bounds(self.display, self.region) {
            set_window_top_left_frame(window, rect);
            if !window.isVisible() {
                window.orderFrontRegardless();
            }
        } else if window.isVisible() {
            window.orderOut(None);
        }
    }
}

/// Translate AppKit's bottom-left coordinates to the CG desktop coordinate space.
pub fn pointer_location(
    topology: &schim_core::MonitorTopology,
) -> Option<(schim_core::DisplayId, schim_core::PointF)> {
    let point = objc2_app_kit::NSEvent::mouseLocation();
    let y = topology.primary_monitor()?.logical_rect.height - point.y;
    let monitor = topology.monitors.iter().find(|m| {
        let r = m.logical_rect;
        point.x >= r.x && point.x < r.right() && y >= r.y && y < r.bottom()
    })?;
    let rect = monitor.logical_rect;
    Some((
        monitor.id,
        schim_core::PointF::new((point.x - rect.x) as f32, (y - rect.y) as f32),
    ))
}

/// Main-thread only. The original tagged CGImage is retained by Core Animation
/// until Metal takes over, without allocating a second CPU RGBA buffer.
pub struct FreezeLayer(Retained<objc2_quartz_core::CALayer>, MainThreadMarker);

impl FreezeLayer {
    pub fn show(
        window: &impl HasWindowHandle,
        preview: &crate::CapturePreview,
    ) -> Result<Self, PalError> {
        use objc2_quartz_core::{CALayer, CATransaction};
        let (view, win) = appkit_view_and_window(window)?;
        let marker = MainThreadMarker::new().unwrap();
        view.setWantsLayer(true);
        let parent = view
            .layer()
            .ok_or_else(|| PalError::WindowFailed("missing overlay layer".into()))?;
        let layer = CALayer::new();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setFrame(parent.bounds());
        layer.setContentsScale(win.backingScaleFactor());
        layer.setZPosition(1.0);
        // CALayer.contents explicitly accepts CGImageRef. The layer retains it.
        unsafe {
            layer.setContents(Some(
                &*std::ptr::from_ref(&*preview.image).cast::<objc2::runtime::AnyObject>(),
            ));
        }
        parent.addSublayer(&layer);
        CATransaction::commit();
        CATransaction::flush();
        Ok(Self(layer, marker))
    }
}
impl Drop for FreezeLayer {
    fn drop(&mut self) {
        use objc2_quartz_core::CATransaction;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.0.removeFromSuperlayer();
        CATransaction::commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_frame_tracks_display_and_clips_at_edges() {
        let local = Some(LogicalRect::new(20., 40., 100., 60.));
        let display = LogicalRect::new(-800., -100., 800., 600.);
        assert_eq!(
            recording_frame_rect(display, local),
            Some(LogicalRect::new(-783., -63., 106., 66.))
        );
        let resized = LogicalRect::new(-100., 0., 100., 100.);
        assert_eq!(
            recording_frame_rect(resized, local),
            Some(LogicalRect::new(-83., 37., 83., 63.))
        );
        assert_eq!(recording_frame_rect(display, None), Some(display));
    }

    #[test]
    fn toast_layout_expands_for_long_messages_and_ellipsizes_overflow() {
        let (short, sw, sh) = toast_layout_for_message("Saved");
        assert_eq!(short, "Saved");
        assert!((200.0..=560.0).contains(&sw));
        assert!((sh - 36.0).abs() < f64::EPSILON);

        let two_line = format!(
            "Saved to /Users/example/Documents/Projects/{}",
            "a".repeat(60)
        );
        let (mid, mw, mh) = toast_layout_for_message(&two_line);
        assert_eq!(mid, two_line);
        assert!((mw - 560.0).abs() < f64::EPSILON);
        assert!((54.0..=72.0).contains(&mh));

        let huge = "很长的自动保存错误路径提示信息".repeat(30);
        let (clamped, cw, ch) = toast_layout_for_message(&huge);
        assert!(clamped.ends_with('…'));
        assert!(clamped.len() < huge.len());
        assert!((cw - 560.0).abs() < f64::EPSILON);
        assert!((ch - 72.0).abs() < f64::EPSILON);
    }
}
