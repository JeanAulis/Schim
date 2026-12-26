use schim_core::{ShortcutConfig, i18n};
use std::{cell::RefCell, mem::size_of, ptr::null_mut, rc::Rc};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

use super::icon::{OwnedIcon, TrayIconKey, tray_icon};
use super::window::HiddenWindow;
use crate::{PalError, SystemAction};

const TRAY_MESSAGE: u32 = WM_APP + 1;

/// The glyph currently in the notification area and what it was built for.
struct TrayIcon {
    key: TrayIconKey,
    icon: Option<OwnedIcon>,
}

impl TrayIcon {
    fn new(hwnd: HWND) -> Self {
        let key = TrayIconKey::current(hwnd);
        Self {
            key,
            icon: tray_icon(key),
        }
    }

    fn handle(&self) -> HICON {
        match &self.icon {
            Some(icon) => icon.handle(),
            None => unsafe { LoadIconW(null_mut(), IDI_APPLICATION) },
        }
    }

    /// Rebuilds the glyph after a taskbar theme or DPI change. Returns whether it changed.
    fn refresh(&mut self, hwnd: HWND) -> bool {
        let key = TrayIconKey::current(hwnd);
        if key == self.key {
            return false;
        }
        self.key = key;
        self.icon = tray_icon(key);
        true
    }
}

/// The shell copies `icon`, so the caller may replace or destroy it afterwards.
fn notify(hwnd: HWND, command: u32, icon: HICON) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MESSAGE,
        hIcon: icon,
        ..Default::default()
    };
    let mut tip = [0; 128];
    for (dst, c) in tip.iter_mut().zip("Schim".encode_utf16()) {
        *dst = c;
    }
    data.szTip = tip;
    unsafe { Shell_NotifyIconW(command, &data) != 0 }
}

use schim_core::settings::MenuBarClick;
#[derive(Default, Clone)]
struct State {
    click: MenuBarClick,
    pins: bool,
    cursor: bool,
    recording: bool,
    version: Option<String>,
}
fn left(click: MenuBarClick) -> Option<SystemAction> {
    Some(match click {
        MenuBarClick::Disabled => return None,
        MenuBarClick::QuickOcr => SystemAction::StartOcrCapture,
        MenuBarClick::Record => SystemAction::StartRecording,
        MenuBarClick::OpenSettings => SystemAction::OpenShortcutSettings,
        MenuBarClick::Capture | MenuBarClick::Unknown => SystemAction::StartCapture,
    })
}
#[test]
fn click_mapping() {
    assert!(matches!(
        left(MenuBarClick::OpenSettings),
        Some(SystemAction::OpenShortcutSettings)
    ));
    assert!(left(MenuBarClick::Disabled).is_none());
    assert!(matches!(
        left(MenuBarClick::QuickOcr),
        Some(SystemAction::StartOcrCapture)
    ));
    assert!(matches!(
        left(MenuBarClick::Record),
        Some(SystemAction::StartRecording)
    ));
}
fn select_action(hwnd: HWND, shortcuts: &ShortcutConfig, state: &State) -> Option<SystemAction> {
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    let t = i18n::t();
    use SystemAction::*;
    let label = |title: &str, key: schim_core::HotkeyBinding| {
        format!("{}\t{}", title, key.display_platform())
    };
    let items = [
        (
            label(t.tray_capture, shortcuts.global_capture),
            StartCapture,
        ),
        (
            label(t.tray_show_capture_cursor, shortcuts.global_toggle_cursor),
            ToggleCaptureCursor,
        ),
        (label(t.tray_ocr, shortcuts.global_ocr), StartOcrCapture),
        if state.recording {
            (
                label(t.tray_stop_recording, shortcuts.global_record),
                StopRecording,
            )
        } else {
            (
                label(t.tray_record, shortcuts.global_record),
                StartRecording,
            )
        },
        (
            label(t.tray_unlock_pins, shortcuts.global_unlock_pins),
            UnlockAllPins,
        ),
        (
            label(t.tray_close_pins, shortcuts.global_close_pins),
            CloseAllPins,
        ),
        (t.tray_shortcut_settings.into(), OpenShortcutSettings),
        (t.tray_reload_config.into(), ReloadConfig),
        (
            state.version.as_deref().map_or_else(
                || t.tray_check_updates.to_string(),
                |v| i18n::fill(t.tray_update_available, &[&v]),
            ),
            CheckForUpdates,
        ),
        (t.tray_quit.into(), Quit),
    ];
    for (i, (title, action)) in items.iter().enumerate() {
        let flags = match action {
            ToggleCaptureCursor if state.cursor => MF_CHECKED,
            UnlockAllPins | CloseAllPins if !state.pins => MF_GRAYED,
            _ => MF_STRING,
        };
        let wide: Vec<_> = title.encode_utf16().chain(Some(0)).collect();
        unsafe { AppendMenuW(menu, flags, i + 1, wide.as_ptr()) };
    }
    let mut cursor = POINT::default();
    let id = unsafe {
        GetCursorPos(&mut cursor);
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        id as usize
    };
    Some(items.get(id.checked_sub(1)?)?.1)
}

pub struct WindowsStatusBar {
    state: Rc<RefCell<State>>,
    window: HiddenWindow,
    shortcuts: Rc<RefCell<ShortcutConfig>>,
    icon: Rc<RefCell<TrayIcon>>,
}

impl WindowsStatusBar {
    pub fn new<F>(shortcuts: &ShortcutConfig, on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + 'static,
    {
        let mut window = HiddenWindow::new()?;
        let shortcuts = Rc::new(RefCell::new(shortcuts.clone()));
        let state = Rc::new(RefCell::new(State::default()));
        let listener = state.clone();
        let current = Rc::clone(&shortcuts);
        let icon = Rc::new(RefCell::new(TrayIcon::new(window.hwnd)));
        let listener_icon = Rc::clone(&icon);
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        window.listen(move |hwnd, msg, _, event| {
            if msg == taskbar_created && msg != 0 {
                // Explorer restarted, possibly with a new DPI or theme.
                let mut icon = listener_icon.borrow_mut();
                icon.refresh(hwnd);
                notify(hwnd, NIM_ADD, icon.handle());
                return Some(0);
            }
            if matches!(msg, WM_SETTINGCHANGE | WM_DPICHANGED | WM_DISPLAYCHANGE) {
                // Light/dark switches arrive as WM_SETTINGCHANGE("ImmersiveColorSet"); the
                // check is cheap, so any of these just re-evaluates. Default handling still runs.
                let mut icon = listener_icon.borrow_mut();
                if icon.refresh(hwnd) {
                    notify(hwnd, NIM_MODIFY, icon.handle());
                }
                return None;
            }
            if msg != TRAY_MESSAGE {
                return None;
            }
            match event as u32 {
                WM_LBUTTONUP => {
                    let click = listener.borrow().click;
                    if let Some(a) = left(click) {
                        on_action(a)
                    }
                }
                WM_RBUTTONUP => {
                    let snapshot = current.borrow().clone();
                    if let Some(action) = select_action(hwnd, &snapshot, &listener.borrow().clone())
                    {
                        on_action(action);
                    }
                }
                _ => {}
            }
            Some(0)
        })?;
        if !notify(window.hwnd, NIM_ADD, icon.borrow().handle()) {
            return Err(PalError::WindowFailed(
                "Shell_NotifyIconW(NIM_ADD) failed".into(),
            ));
        }
        Ok(Self {
            state,
            window,
            shortcuts,
            icon,
        })
    }

    pub fn set_capture_cursor(&self, _enabled: bool) {
        self.state.borrow_mut().cursor = _enabled;
    }
    pub fn set_has_pins(&self, _has_pins: bool) {
        self.state.borrow_mut().pins = _has_pins;
    }
    pub fn set_recording(&self, _recording: bool, _binding: &schim_core::HotkeyBinding) {
        self.state.borrow_mut().recording = _recording;
    }
    pub fn set_menu_bar_click(&self, _click: schim_core::settings::MenuBarClick) {
        self.state.borrow_mut().click = _click;
    }
    pub fn set_update_available(&mut self, _version: Option<&str>) {
        self.state.borrow_mut().version = _version.map(String::from);
    }

    pub fn update_shortcuts(&self, shortcuts: &ShortcutConfig) {
        self.shortcuts.replace(shortcuts.clone());
    }
}

impl Drop for WindowsStatusBar {
    fn drop(&mut self) {
        notify(self.window.hwnd, NIM_DELETE, self.icon.borrow().handle());
    }
}
