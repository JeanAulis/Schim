//! AppKit regression for the first instant of a capture. Never record the desktop,
//! post input, or access another application's windows. Local use is opt-in.
fn main() {
    #[cfg(target_os = "macos")]
    {
        let hosted = std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
            && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true");
        if hosted || std::env::var("SCHIM_TEST_CAPTURE_FOCUS").as_deref() == Ok("1") {
            mac::check(hosted);
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::{MainThreadOnly, rc::Retained};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEventMask,
        NSTextField, NSView, NSWindow, NSWindowDidResignKeyNotification, NSWindowStyleMask,
    };
    use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
    use objc2_foundation::{
        MainThreadMarker, NSDate, NSDefaultRunLoopMode, NSNotification, NSNotificationCenter,
    };
    use raw_window_handle::{AppKitWindowHandle, HandleError, HasWindowHandle, WindowHandle};
    use schim_pal::{CapturePreview, macos::capture::cg_image_to_rgba_frame, platform};

    struct Surface(Retained<NSView>);

    impl HasWindowHandle for Surface {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let raw = AppKitWindowHandle::new(NonNull::from(&*self.0).cast());
            // The content view is retained by this surface for the lifetime of the borrow.
            Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
        }
    }

    fn window(mtm: MainThreadMarker) -> Retained<NSWindow> {
        // A titled NSWindow accepts key focus like the borderless WinitWindow subclass.
        unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                CGRect::new(CGPoint::new(100., 100.), CGSize::new(160., 96.)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        }
    }

    #[track_caller]
    fn settle(app: &NSApplication, stage: &str, ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "fixture timed out at {stage}, active={}, key={}",
                app.isActive(),
                app.keyWindow().is_some()
            );
            if let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&NSDate::dateWithTimeIntervalSinceNow(0.01)),
                unsafe { NSDefaultRunLoopMode },
                true,
            ) {
                app.sendEvent(&event);
            }
        }
    }

    // Read only our test view's backing store, never the desktop.
    fn snapshot(view: &NSView) -> CapturePreview {
        let rect = view.bounds();
        let bitmap = view.bitmapImageRepForCachingDisplayInRect(rect).unwrap();
        view.cacheDisplayInRect_toBitmapImageRep(rect, &bitmap);
        let image = bitmap.CGImage().unwrap();
        CapturePreview {
            display: schim_core::DisplayId(1),
            callback_us: 0,
            // Retain the CGImage while its owning bitmap is still alive.
            image: unsafe { CFRetained::retain(NonNull::from(&*image)) },
        }
    }

    fn has_card(image: &CapturePreview, scale: f32) -> bool {
        let frame = cg_image_to_rgba_frame(&image.image, scale).unwrap();
        let pixel = frame.sample_clamped(12, 12);
        pixel.b.saturating_sub(pixel.r) > 128
    }

    pub fn check(hosted: bool) {
        let mtm = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.finishLaunching();
        // Only the isolated CI desktop exercises Carbon registration. Never
        // register shortcuts over a developer's running copy of Schim.
        let hotkeys = hosted.then(|| platform::PlatformGlobalHotkeys::register(|_| {}).unwrap());
        let source = window(mtm);
        let surface = source.contentView().unwrap();
        let card = NSTextField::initWithFrame(NSTextField::alloc(mtm), surface.bounds());
        card.setBordered(false);
        card.setEditable(false);
        card.setBackgroundColor(Some(&NSColor::blueColor()));
        card.setDrawsBackground(true);
        surface.addSubview(&card);
        let center = NSNotificationCenter::defaultCenter();
        let hide = card.clone();
        let dismiss = RcBlock::new(move |_: NonNull<NSNotification>| hide.setHidden(true));
        // This window and its key notifications are confined to the AppKit thread.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidResignKeyNotification),
                Some(&source),
                None,
                &dismiss,
            )
        };
        let mut present = [0; 2];
        let scale = source.backingScaleFactor() as f32;
        let owner = Surface(surface.clone());
        const ROUNDS: u64 = 22;
        for id in 1..=ROUNDS {
            for delayed in [id % 2 == 0, id % 2 != 0] {
                platform::focus_regular_window(&owner).unwrap();
                settle(&app, "source", || source.isKeyWindow());
                card.setHidden(false);
                assert!(has_card(&snapshot(&surface), scale));
                let overlay = window(mtm);
                let view = Surface(overlay.contentView().unwrap());
                let started = Instant::now();
                let trace = schim_pal::CaptureTrace { id, started };
                let focus = platform::CaptureFocus::begin(trace);
                let area = schim_core::LogicalRect::new(100., 100., 160., 96.);
                if delayed {
                    platform::show_capture_input_window(&view, area).unwrap();
                    assert!(source.isKeyWindow() && overlay.isVisible());
                } else {
                    platform::configure_capture_overlay_window(&view, Some(area)).unwrap();
                }
                let keys = hotkeys
                    .as_ref()
                    .filter(|_| delayed)
                    .map(|h| h.capture_startup_keys(trace));
                if let Some(keys) = &keys {
                    assert_eq!(
                        keys.registered(),
                        2,
                        "temporary capture shortcuts, pair {id}"
                    );
                }
                let preview = snapshot(&surface);
                let layer = platform::FreezeLayer::show(&view, &preview).unwrap();
                let freeze_us = started.elapsed().as_micros();
                let visible = has_card(&preview, scale);
                present[usize::from(delayed)] += usize::from(visible);
                drop(keys);
                if delayed {
                    assert!(focus.take_keyboard(&view).unwrap());
                }
                settle(&app, "overlay", || overlay.isKeyWindow());
                let key_us = started.elapsed().as_micros();
                assert!(card.isHidden() && !has_card(&snapshot(&surface), scale));
                // After dismissal the live surface has changed. The frozen source
                // must still give the editor exactly the same card state.
                assert_eq!(has_card(&preview, scale), visible);
                println!(
                    "AppKit pair={id} deferred={delayed} scale={scale} card={visible} freeze_us={freeze_us} key_us={key_us}"
                );
                drop(layer);
                focus.restore(overlay.isKeyWindow());
                overlay.orderOut(None);
            }
        }
        unsafe { center.removeObserver(token.as_ref()) };
        source.orderOut(None);
        if hotkeys.is_some() {
            println!("Carbon startup registration and release: {ROUNDS} pairs");
        }
        println!(
            "AppKit card pixel: immediate={}/{ROUNDS} deferred={}/{ROUNDS}",
            present[0], present[1]
        );
        assert_eq!(present, [0, ROUNDS as usize]);
    }
}
