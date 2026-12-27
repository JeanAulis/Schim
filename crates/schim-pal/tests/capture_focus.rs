//! AppKit regression for the first instant of a capture. Never record the desktop,
//! post input, or access another application's windows. Local use is opt-in.
fn main() {
    #[cfg(target_os = "macos")]
    if (std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
        && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"))
        || std::env::var("SCHIM_TEST_CAPTURE_FOCUS").as_deref() == Ok("1")
    {
        mac::check();
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::{MainThreadOnly, rc::Retained};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSColorSpace,
        NSEventMask, NSTextField, NSView, NSWindow, NSWindowDidResignKeyNotification,
        NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{
        MainThreadMarker, NSDate, NSDefaultRunLoopMode, NSNotification, NSNotificationCenter,
    };
    use raw_window_handle::{AppKitWindowHandle, HandleError, HasWindowHandle, WindowHandle};
    use schim_pal::platform;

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

    fn settle(app: &NSApplication, ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "fixture focus timed out"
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

    // Read a single pixel from our test view's backing store, with no screen permission.
    fn has_card(view: &NSView) -> bool {
        let rect = view.bounds();
        let bitmap = view.bitmapImageRepForCachingDisplayInRect(rect).unwrap();
        view.cacheDisplayInRect_toBitmapImageRep(rect, &bitmap);
        let pixel = bitmap
            .colorAtX_y(12, 12)
            .unwrap()
            .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
            .unwrap();
        pixel.blueComponent() > pixel.redComponent() + 0.5
    }

    pub fn check() {
        let mtm = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.finishLaunching();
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
        for id in 1..=5 {
            for delayed in [false, true] {
                app.activate();
                source.makeKeyAndOrderFront(None);
                settle(&app, || source.isKeyWindow());
                card.setHidden(false);
                assert!(has_card(&surface));
                let overlay = window(mtm);
                let view = Surface(overlay.contentView().unwrap());
                let focus = platform::CaptureFocus::begin(schim_pal::CaptureTrace {
                    id,
                    started: Instant::now(),
                });
                if delayed {
                    let area = schim_core::LogicalRect::new(100., 100., 160., 96.);
                    platform::show_capture_input_window(&view, area).unwrap();
                    assert!(source.isKeyWindow() && overlay.isVisible());
                } else {
                    platform::configure_capture_overlay_window(&view, None).unwrap();
                }
                present[usize::from(delayed)] += usize::from(has_card(&surface));
                if delayed {
                    assert!(focus.take_keyboard(&view).unwrap());
                }
                settle(&app, || overlay.isKeyWindow());
                assert!(card.isHidden() && !has_card(&surface));
                focus.restore(overlay.isKeyWindow());
                overlay.orderOut(None);
            }
        }
        unsafe { center.removeObserver(token.as_ref()) };
        source.orderOut(None);
        println!(
            "AppKit card pixel: immediate={}/5 deferred={}/5",
            present[0], present[1]
        );
        assert_eq!(present, [0, 5]);
    }
}
