//! Native AppKit window/panel configuration for capture overlays and floating pin windows.

use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSColor, NSModalResponseOK, NSOpenPanel, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowSharingType, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSString, NSURL};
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
    let (_view, ns_win) = appkit_view_and_window(window)?;
    ns_win.setOpaque(false);
    ns_win.setBackgroundColor(Some(&NSColor::clearColor()));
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
    // Under `ActivationPolicy::Accessory` a global hotkey does not activate Schim, so without this
    // the overlay only receives key events (e.g. Esc) after the first mouse click activates it.
    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
    ns_win.makeKeyAndOrderFront(None);
    Ok(())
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
    ns_win.setFrame_display(frame, true);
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
pub fn open_url_in_browser(url: &str) {
    let ns_str = NSString::from_str(url);
    if let Some(ns_url) = NSURL::URLWithString(&ns_str) {
        let ws = NSWorkspace::sharedWorkspace();
        let _ = ws.openURL(&ns_url);
    }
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

/// The user's double-click interval from System Settings (`NSEvent.doubleClickInterval`),
/// in seconds.
pub fn double_click_interval_secs() -> f64 {
    objc2_app_kit::NSEvent::doubleClickInterval()
}
