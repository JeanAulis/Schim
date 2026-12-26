//! Native macOS NSStatusBar menubar item and dropdown menu.

use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEventMask, NSEventModifierFlags, NSEventType, NSF1FunctionKey, NSImage,
    NSMenu, NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    MainThreadMarker, NSData, NSLocale, NSObject, NSObjectProtocol, NSPoint, NSSize, NSString,
};
use schim_core::settings::MenuBarClick;
use schim_core::{HotkeyBinding, ShortcutConfig, ShortcutKey, i18n};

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

fn opens_menu(event: NSEventType, flags: NSEventModifierFlags) -> bool {
    event == NSEventType::RightMouseDown
        || (event == NSEventType::LeftMouseUp && flags.contains(NSEventModifierFlags::Control))
}

fn left_click_action(click: MenuBarClick) -> Option<SystemAction> {
    Some(match click {
        MenuBarClick::Capture | MenuBarClick::Unknown => SystemAction::StartCapture,
        MenuBarClick::QuickOcr => SystemAction::StartOcrCapture,
        MenuBarClick::Record => SystemAction::StartRecording,
        MenuBarClick::OpenSettings => SystemAction::OpenShortcutSettings,
        MenuBarClick::Disabled => return None,
    })
}

fn key_equivalent(key: ShortcutKey) -> Option<char> {
    match key {
        ShortcutKey::Char(c) => Some(c.to_ascii_lowercase()),
        ShortcutKey::F(n @ 1..=35) => char::from_u32(NSF1FunctionKey + u32::from(n) - 1),
        ShortcutKey::Space => Some(' '),
        ShortcutKey::Tab => Some('\t'),
        ShortcutKey::Enter => Some('\r'),
        ShortcutKey::Escape => Some('\x1b'),
        ShortcutKey::Mouse(_) | ShortcutKey::F(_) => None,
    }
}

fn set_shortcut(item: &NSMenuItem, binding: &HotkeyBinding) {
    let key = key_equivalent(binding.key)
        .map(|c| c.to_string())
        .unwrap_or_default();
    let m = binding.modifiers;
    let mut flags = NSEventModifierFlags::empty();
    flags.set(NSEventModifierFlags::Control, m.ctrl);
    flags.set(NSEventModifierFlags::Option, m.alt);
    flags.set(NSEventModifierFlags::Shift, m.shift);
    flags.set(NSEventModifierFlags::Command, m.cmd);
    item.setKeyEquivalent(&NSString::from_str(&key));
    item.setKeyEquivalentModifierMask(flags);
}

struct TrayTargetIvars {
    click: std::cell::Cell<MenuBarClick>,
    menu: Retained<NSMenu>,
    on_action: Rc<dyn Fn(SystemAction)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayTargetIvars]
    struct SchimTrayTarget;

    unsafe impl NSObjectProtocol for SchimTrayTarget {}

    impl SchimTrayTarget {
        #[unsafe(method(onStatusClick:))]
        fn on_status_click(&self, button: &NSStatusBarButton) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            if event.is_some_and(|e| opens_menu(e.r#type(), e.modifierFlags())) {
                let bottom = if button.isFlipped() { button.bounds().size.height } else { 0.0 };
                button.highlight(true);
                self.ivars().menu.popUpMenuPositioningItem_atLocation_inView(
                    None, NSPoint::new(0.0, bottom), Some(button),
                );
                button.highlight(false);
            } else if let Some(action) = left_click_action(self.ivars().click.get()) {
                (self.ivars().on_action)(action);
            }
        }

        #[unsafe(method(onStartCapture:))]
        fn on_start_capture(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::StartCapture);
        }

        #[unsafe(method(onToggleCaptureCursor:))]
        fn on_toggle_capture_cursor(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_action)(SystemAction::ToggleCaptureCursor);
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
    fn new(
        mtm: MainThreadMarker,
        menu: Retained<NSMenu>,
        on_action: Rc<dyn Fn(SystemAction)>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TrayTargetIvars {
            menu,
            on_action,
            click: Default::default(),
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// Owns the persistent `NSStatusItem` and Objective-C action target.
pub struct MacStatusBar {
    status_item: Retained<NSStatusItem>,
    target: Retained<SchimTrayTarget>,
    capture_item: Retained<NSMenuItem>,
    capture_cursor_item: Retained<NSMenuItem>,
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

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let target = SchimTrayTarget::new(mtm, menu.clone(), Rc::new(on_action));
        let bar = NSStatusBar::systemStatusBar();
        let status_item = bar.statusItemWithLength(NSVariableStatusItemLength);

        if let Some(button) = status_item.button(mtm) {
            // Leave the native tooltip unset. On macOS 27 it can remain visible
            // after dismissing the menu: https://developer.apple.com/forums/thread/856187
            // Attaching a menu directly would consume ordinary left clicks.
            // The bar retains the target for the lifetime of the button.
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(onStatusClick:)));
            }
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseDown);
            match menubar_icon() {
                Some(icon) => {
                    button.setImage(Some(&icon));
                    button.setTitle(&NSString::from_str(""));
                }
                None => button.setTitle(&NSString::from_str("✂ Schim")),
            }
        }

        let add_item = |symbol: &str, action_sel: objc2::runtime::Sel| -> Retained<NSMenuItem> {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &NSString::from_str(""),
                    Some(action_sel),
                    &NSString::from_str(""),
                )
            };
            unsafe { item.setTarget(Some(&target)) };
            if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                None,
            ) {
                icon.setTemplate(true);
                item.setImage(Some(&icon));
            }
            menu.addItem(&item);
            item
        };

        let capture_item = add_item("viewfinder", sel!(onStartCapture:));
        let capture_cursor_item = add_item("cursorarrow", sel!(onToggleCaptureCursor:));
        let ocr_item = add_item("text.viewfinder", sel!(onStartOcr:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let record_item = add_item("record.circle", sel!(onStartRecording:));
        let stop_recording_item = add_item("stop.circle", sel!(onStopRecording:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let unlock_pins_item = add_item("lock.open", sel!(onUnlockPins:));
        let close_pins_item = add_item("pin.slash", sel!(onClosePins:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let shortcut_settings_item = add_item("gearshape", sel!(onOpenShortcutSettings:));
        let reload_config_item = add_item("arrow.clockwise", sel!(onReloadConfig:));
        let check_permission_item = add_item("hand.raised", sel!(onPreferencesHint:));
        let check_updates_item = add_item("arrow.down.circle", sel!(onCheckForUpdates:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let quit_item = add_item("power", sel!(onQuit:));
        shortcut_settings_item.setKeyEquivalent(&NSString::from_str(","));
        quit_item.setKeyEquivalent(&NSString::from_str("q"));
        stop_recording_item.setEnabled(false);
        let tray = Self {
            status_item,
            target,
            capture_item,
            capture_cursor_item,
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
        tray.set_has_pins(false);
        tray.update_shortcuts(shortcuts);
        Ok(tray)
    }

    pub fn set_menu_bar_click(&self, click: MenuBarClick) {
        self.target.ivars().click.set(click);
    }

    /// Relabels every menu item in the active UI language
    /// (`schim_core::i18n`) with the current shortcut hints. Call after shortcuts
    /// or the language change.
    pub fn update_shortcuts(&self, shortcuts: &ShortcutConfig) {
        let t = i18n::t();
        let set = |item: &NSMenuItem, text: &str| item.setTitle(&NSString::from_str(text));
        set(&self.capture_item, t.tray_capture);
        set_shortcut(&self.capture_item, &shortcuts.global_capture);
        set(&self.capture_cursor_item, t.tray_show_capture_cursor);
        set_shortcut(&self.capture_cursor_item, &shortcuts.global_toggle_cursor);
        set(&self.ocr_item, t.tray_ocr);
        set_shortcut(&self.ocr_item, &shortcuts.global_ocr);
        set(&self.record_item, t.tray_record);
        set(&self.stop_recording_item, t.tray_stop_recording);
        self.set_recording(
            self.stop_recording_item.isEnabled(),
            &shortcuts.global_record,
        );
        set(&self.unlock_pins_item, t.tray_unlock_pins);
        set_shortcut(&self.unlock_pins_item, &shortcuts.global_unlock_pins);
        set(&self.close_pins_item, t.tray_close_pins);
        set_shortcut(&self.close_pins_item, &shortcuts.global_close_pins);
        set(&self.shortcut_settings_item, t.tray_shortcut_settings);
        set(&self.reload_config_item, t.tray_reload_config);
        set(&self.check_permission_item, t.tray_check_permission);
        self.refresh_update_label();
        set(&self.quit_item, t.tray_quit);
    }

    pub fn set_capture_cursor(&self, enabled: bool) {
        let state: isize = isize::from(enabled);
        // `-[NSMenuItem setState:]` takes `NSControlStateValue` (NSInteger: 0 = Off, 1 = On).
        unsafe {
            let _: () = msg_send![&self.capture_cursor_item, setState: state];
        }
    }

    pub fn set_has_pins(&self, has_pins: bool) {
        self.unlock_pins_item.setEnabled(has_pins);
        self.close_pins_item.setEnabled(has_pins);
    }

    // The global recording shortcut toggles between start and stop.
    pub fn set_recording(&self, recording: bool, binding: &HotkeyBinding) {
        self.record_item.setEnabled(!recording);
        self.stop_recording_item.setEnabled(recording);
        let (active, inactive) = if recording {
            (&self.stop_recording_item, &self.record_item)
        } else {
            (&self.record_item, &self.stop_recording_item)
        };
        inactive.setKeyEquivalent(&NSString::from_str(""));
        set_shortcut(active, binding);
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

#[test]
fn menu_key_equivalents_use_appkit_characters() {
    assert_eq!(key_equivalent(ShortcutKey::Char('A')), Some('a'));
    assert_eq!(key_equivalent(ShortcutKey::F(12)), Some('\u{f70f}'));
    assert_eq!(key_equivalent(ShortcutKey::Enter), Some('\r'));
}

#[test]
fn status_item_avoids_native_tooltips() {
    assert!(!include_str!("tray.rs").contains(concat!("set", "ToolTip")));
}

#[test]
fn status_click_routing() {
    assert!(matches!(
        left_click_action(MenuBarClick::OpenSettings),
        Some(SystemAction::OpenShortcutSettings)
    ));
    assert!(!opens_menu(
        NSEventType::LeftMouseUp,
        NSEventModifierFlags::empty()
    ));
    assert!(opens_menu(
        NSEventType::RightMouseDown,
        NSEventModifierFlags::empty()
    ));
    assert!(opens_menu(
        NSEventType::LeftMouseUp,
        NSEventModifierFlags::Control
    ));
}
