//! Native transparent NSTextView overlay for seamless macOS CJK IME candidate positioning.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSFont, NSTextView, NSView, NSWindow};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSString};
use raw_window_handle::HasWindowHandle;
use schim_core::{RectF, TextStyle};

use crate::PalError;
use crate::macos::window::appkit_view_and_window;

/// Active native `NSTextView` IME session attached over a `wgpu`/AppKit window.
pub struct NativeImeSession {
    text_view: Retained<NSTextView>,
    parent_view: Retained<NSView>,
    ns_window: Retained<NSWindow>,
}

impl NativeImeSession {
    /// Attaches a borderless transparent `NSTextView` at `view_rect` (top-left view logical points)
    /// and promotes it to `firstResponder` so macOS Pinyin/Wubi IME tracks the caret accurately.
    pub fn attach(
        window: &impl HasWindowHandle,
        view_rect: RectF,
        initial_text: &str,
        style: &TextStyle,
    ) -> Result<Self, PalError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PalError::WindowFailed("NativeImeSession must be created on the main thread".into())
        })?;
        let (parent_view, ns_window) = appkit_view_and_window(window)?;

        let ns_rect = to_ns_view_rect(&parent_view, view_rect);
        let text_view = NSTextView::initWithFrame(NSTextView::alloc(mtm), ns_rect);
        text_view.setDrawsBackground(false);
        text_view.setBackgroundColor(&NSColor::clearColor());
        text_view.setRichText(false);
        text_view.setAutomaticQuoteSubstitutionEnabled(false);

        let rgba = style.color.to_f32_array();
        let ns_color = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(rgba[0]),
            f64::from(rgba[1]),
            f64::from(rgba[2]),
            f64::from(rgba[3]),
        );
        text_view.setTextColor(Some(&ns_color));
        let font = NSFont::systemFontOfSize(f64::from(style.font_size.max(10.0)));
        text_view.setFont(Some(&font));

        let initial_ns = NSString::from_str(initial_text);
        text_view.setString(&initial_ns);

        parent_view.addSubview(&text_view);
        ns_window.makeKeyWindow();
        let _ = ns_window.makeFirstResponder(Some(&text_view));

        Ok(Self {
            text_view,
            parent_view,
            ns_window,
        })
    }

    pub fn current_text(&self) -> String {
        self.text_view.string().to_string()
    }

    pub fn update_rect(&self, view_rect: RectF) {
        let frame = to_ns_view_rect(&self.parent_view, view_rect);
        self.text_view.setFrame(frame);
    }

    /// Extracts final committed UTF-8 text and removes the native overlay view.
    pub fn finish_and_detach(self) -> String {
        let text = self.current_text();
        self.text_view.removeFromSuperview();
        let _ = self.ns_window.makeFirstResponder(Some(&self.parent_view));
        text
    }
}

fn to_ns_view_rect(parent: &NSView, view_rect: RectF) -> CGRect {
    let bounds = parent.bounds();
    let w = f64::from(view_rect.width.max(120.0));
    let h = f64::from(view_rect.height.max(36.0));
    let x = f64::from(view_rect.x);
    let y = if parent.isFlipped() {
        f64::from(view_rect.y)
    } else {
        bounds.size.height - (f64::from(view_rect.y) + h)
    };
    CGRect::new(CGPoint::new(x, y), CGSize::new(w, h))
}
