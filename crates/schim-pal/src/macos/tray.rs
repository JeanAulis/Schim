//! Native macOS NSStatusBar menubar item and dropdown menu.

use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSString};

use crate::{PalError, SystemAction};

struct TrayTargetIvars {
    on_action: Rc<dyn Fn(SystemAction)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayTargetIvars]
    struct SchimTrayTarget;

    unsafe impl NSObjectProtocol for SchimTrayTarget {}

    impl SchimTrayTarget {
        #[unsafe(method(onStartCapture:))]
        fn on_start_capture(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::StartCapture);
        }

        #[unsafe(method(onStartOcr:))]
        fn on_start_ocr(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::StartOcrCapture);
        }

        #[unsafe(method(onStartRecording:))]
        fn on_start_recording(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::StartRecording);
        }

        #[unsafe(method(onPreferencesHint:))]
        fn on_preferences_hint(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::OpenPreferencesHint);
        }

        #[unsafe(method(onQuit:))]
        fn on_quit(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::Quit);
        }
    }
);

impl SchimTrayTarget {
    fn new(mtm: MainThreadMarker, on_action: Rc<dyn Fn(SystemAction)>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TrayTargetIvars { on_action });
        unsafe { msg_send![super(this), init] }
    }
}

/// Owns the persistent `NSStatusItem` and Objective-C action target.
pub struct MacStatusBar {
    status_item: Retained<NSStatusItem>,
    _target: Retained<SchimTrayTarget>,
    _menu: Retained<NSMenu>,
}

impl MacStatusBar {
    pub fn new<F>(on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + 'static,
    {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PalError::WindowFailed("MacStatusBar must be created on the main thread".into())
        })?;

        let target = SchimTrayTarget::new(mtm, Rc::new(on_action));
        let bar = NSStatusBar::systemStatusBar();
        let status_item = bar.statusItemWithLength(NSVariableStatusItemLength);

        if let Some(button) = status_item.button(mtm) {
            button.setTitle(&NSString::from_str("✂ Schim"));
            button.setToolTip(Some(&NSString::from_str("Schim 截图工具 (⌘⇧A)")));
        }

        let menu = NSMenu::new(mtm);
        let add_item = |title: &str, action_sel: objc2::runtime::Sel| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &NSString::from_str(title),
                    Some(action_sel),
                    &NSString::from_str(""),
                )
            };
            unsafe { item.setTarget(Some(&target)) };
            menu.addItem(&item);
        };

        add_item("区域截图  ⌘⇧A", sel!(onStartCapture:));
        add_item("OCR 识字 (Phase 3)  ⌘⇧O", sel!(onStartOcr:));
        add_item("录屏 (Phase 4)  ⌘⇧R", sel!(onStartRecording:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add_item("检查屏幕录制权限", sel!(onPreferencesHint:));
        add_item("退出 Schim", sel!(onQuit:));

        status_item.setMenu(Some(&menu));

        Ok(Self {
            status_item,
            _target: target,
            _menu: menu,
        })
    }
}

impl Drop for MacStatusBar {
    fn drop(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        bar.removeStatusItem(&self.status_item);
    }
}
