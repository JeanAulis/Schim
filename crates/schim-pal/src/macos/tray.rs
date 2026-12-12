//! Native macOS NSStatusBar menubar item and dropdown menu.

use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    MainThreadMarker, NSData, NSLocale, NSObject, NSObjectProtocol, NSSize, NSString,
};
use schim_core::{HotkeyBinding, ShortcutConfig, i18n};

use crate::{PalError, SystemAction};

/// Menu bar glyph (S2 · ghost frame), vector PDF exported from `assets/icons/src/menubar-template.svg`.
const MENUBAR_ICON_PDF: &[u8] = include_bytes!("../../../../assets/icons/MenubarTemplate.pdf");

/// Loads the menu bar glyph as an 18pt template image so AppKit tints it for light/dark/highlighted bars.
fn menubar_icon() -> Option<Retained<NSImage>> {
    let data = NSData::with_bytes(MENUBAR_ICON_PDF);
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(18.0, 18.0));
    image.setTemplate(true);
    Some(image)
}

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

        #[unsafe(method(onStopRecording:))]
        fn on_stop_recording(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::StopRecording);
        }

        #[unsafe(method(onUnlockPins:))]
        fn on_unlock_pins(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::UnlockAllPins);
        }

        #[unsafe(method(onClosePins:))]
        fn on_close_pins(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::CloseAllPins);
        }

        #[unsafe(method(onOpenShortcutSettings:))]
        fn on_open_shortcut_settings(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::OpenShortcutSettings);
        }

        #[unsafe(method(onReloadConfig:))]
        fn on_reload_config(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::ReloadConfig);
        }

        #[unsafe(method(onPreferencesHint:))]
        fn on_preferences_hint(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::OpenPreferencesHint);
        }

        #[unsafe(method(onCheckForUpdates:))]
        fn on_check_for_updates(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::CheckForUpdates);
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
    capture_item: Retained<NSMenuItem>,
    ocr_item: Retained<NSMenuItem>,
    record_item: Retained<NSMenuItem>,
    stop_recording_item: Retained<NSMenuItem>,
    unlock_pins_item: Retained<NSMenuItem>,
    close_pins_item: Retained<NSMenuItem>,
    shortcut_settings_item: Retained<NSMenuItem>,
    reload_config_item: Retained<NSMenuItem>,
    check_permission_item: Retained<NSMenuItem>,
    check_updates_item: Retained<NSMenuItem>,
    available_update: Option<String>,
    quit_item: Retained<NSMenuItem>,
}

impl MacStatusBar {
    pub fn new<F>(shortcuts: &ShortcutConfig, on_action: F) -> Result<Self, PalError>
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
            match menubar_icon() {
                Some(icon) => {
                    button.setImage(Some(&icon));
                    button.setTitle(&NSString::from_str(""));
                }
                None => button.setTitle(&NSString::from_str("✂ Schim")),
            }
        }

        let menu = NSMenu::new(mtm);
        let add_item = |title: &str, action_sel: objc2::runtime::Sel| -> Retained<NSMenuItem> {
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
            item
        };

        let capture_item = add_item("", sel!(onStartCapture:));
        let ocr_item = add_item("", sel!(onStartOcr:));
        let record_item = add_item("", sel!(onStartRecording:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let stop_recording_item = add_item("", sel!(onStopRecording:));
        let unlock_pins_item = add_item("", sel!(onUnlockPins:));
        let close_pins_item = add_item("", sel!(onClosePins:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let shortcut_settings_item = add_item("", sel!(onOpenShortcutSettings:));
        let reload_config_item = add_item("", sel!(onReloadConfig:));
        let check_permission_item = add_item("", sel!(onPreferencesHint:));
        let check_updates_item = add_item("", sel!(onCheckForUpdates:));
        let quit_item = add_item("", sel!(onQuit:));

        status_item.setMenu(Some(&menu));

        let tray = Self {
            status_item,
            _target: target,
            _menu: menu,
            capture_item,
            ocr_item,
            record_item,
            stop_recording_item,
            unlock_pins_item,
            close_pins_item,
            shortcut_settings_item,
            reload_config_item,
            check_permission_item,
            check_updates_item,
            available_update: None,
            quit_item,
        };
        tray.update_shortcuts(shortcuts);
        Ok(tray)
    }

    /// Relabels every menu item and the tooltip in the active UI language
    /// (`schim_core::i18n`) with the current shortcut hints. Call after shortcuts
    /// or the language change.
    pub fn update_shortcuts(&self, shortcuts: &ShortcutConfig) {
        let t = i18n::t();
        let set = |item: &NSMenuItem, text: &str| item.setTitle(&NSString::from_str(text));
        let with_key = |template: &str, binding: &HotkeyBinding| {
            i18n::fill(template, &[&binding.display_macos()])
        };

        if let Some(mtm) = MainThreadMarker::new()
            && let Some(button) = self.status_item.button(mtm)
        {
            let tip = with_key(t.tray_tooltip, &shortcuts.global_capture);
            button.setToolTip(Some(&NSString::from_str(&tip)));
        }
        set(
            &self.capture_item,
            &with_key(t.tray_capture, &shortcuts.global_capture),
        );
        set(&self.ocr_item, &with_key(t.tray_ocr, &shortcuts.global_ocr));
        set(
            &self.record_item,
            &with_key(t.tray_record, &shortcuts.global_record),
        );
        set(&self.stop_recording_item, t.tray_stop_recording);
        set(
            &self.unlock_pins_item,
            &with_key(t.tray_unlock_pins, &shortcuts.global_unlock_pins),
        );
        set(&self.close_pins_item, t.tray_close_pins);
        set(&self.shortcut_settings_item, t.tray_shortcut_settings);
        set(&self.reload_config_item, t.tray_reload_config);
        set(&self.check_permission_item, t.tray_check_permission);
        self.refresh_update_label();
        set(&self.quit_item, t.tray_quit);
    }

    /// Updates the menu item label to highlight an available update (or reset to "Check for Updates…").
    pub fn set_update_available(&mut self, version: Option<&str>) {
        self.available_update = version.map(str::to_string);
        self.refresh_update_label();
    }

    fn refresh_update_label(&self) {
        let t = i18n::t();
        let label = match &self.available_update {
            Some(ver) => i18n::fill(t.tray_update_available, &[ver]),
            None => t.tray_check_updates.to_string(),
        };
        self.check_updates_item
            .setTitle(&NSString::from_str(&label));
    }
}

/// The user's preferred UI languages, most preferred first (e.g. `["zh-Hans-CN", "en-US"]`).
pub fn preferred_languages() -> Vec<String> {
    NSLocale::preferredLanguages()
        .to_vec()
        .iter()
        .map(|tag| tag.to_string())
        .collect()
}

impl Drop for MacStatusBar {
    fn drop(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        bar.removeStatusItem(&self.status_item);
    }
}
