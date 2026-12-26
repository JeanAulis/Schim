use schim_core::{HotkeyBinding, ShortcutConfig, ShortcutKey, ShortcutSlot};
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::WM_HOTKEY};

use super::window::HiddenWindow;
use crate::{PalError, SystemAction};

const ACTIONS: [(ShortcutSlot, SystemAction); 7] = [
    (ShortcutSlot::GlobalCapture, SystemAction::StartCapture),
    (ShortcutSlot::GlobalOcr, SystemAction::StartOcrCapture),
    (
        ShortcutSlot::GlobalTranslate,
        SystemAction::StartTranslation,
    ),
    (ShortcutSlot::GlobalRecord, SystemAction::StartRecording),
    (
        ShortcutSlot::GlobalToggleCursor,
        SystemAction::ToggleCaptureCursor,
    ),
    (ShortcutSlot::GlobalClosePins, SystemAction::CloseAllPins),
    (ShortcutSlot::GlobalUnlockPins, SystemAction::UnlockAllPins),
];

fn native_binding(binding: HotkeyBinding) -> Option<(u32, u32)> {
    if !binding.is_valid_global() {
        return None;
    }
    let m = binding.modifiers;
    let mut mods = MOD_NOREPEAT;
    if m.cmd {
        mods |= MOD_WIN;
    }
    if m.ctrl {
        mods |= MOD_CONTROL;
    }
    if m.shift {
        mods |= MOD_SHIFT;
    }
    if m.alt {
        mods |= MOD_ALT;
    }
    let key = match binding.key {
        ShortcutKey::F(n @ 1..=12) => VK_F1 + u16::from(n - 1),
        ShortcutKey::Space => VK_SPACE,
        ShortcutKey::Tab => VK_TAB,
        ShortcutKey::Char(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as u16,
        ShortcutKey::Char(c) => {
            // Include modifiers needed for the character on the current keyboard layout.
            let vk = unsafe { VkKeyScanW(c as u16) };
            if vk == -1 {
                return None;
            }
            if vk & 0x100 != 0 {
                mods |= MOD_SHIFT;
            }
            if vk & 0x200 != 0 {
                mods |= MOD_CONTROL;
            }
            if vk & 0x400 != 0 {
                mods |= MOD_ALT;
            }
            (vk & 0xff) as u16
        }
        _ => return None,
    };
    Some((mods, u32::from(key)))
}

pub struct WindowsGlobalHotkeys {
    window: HiddenWindow,
    registered: [bool; ACTIONS.len()],
}

impl WindowsGlobalHotkeys {
    pub fn register_with_config<F>(
        config: &ShortcutConfig,
        on_action: F,
    ) -> Result<(Self, Vec<ShortcutSlot>), PalError>
    where
        F: Fn(SystemAction) + Send + Sync + 'static,
    {
        let mut window = HiddenWindow::new()?;
        window.listen(move |_, msg, id, _| {
            if msg != WM_HOTKEY {
                return None;
            }
            if let Some((_, action)) = id.checked_sub(1).and_then(|i| ACTIONS.get(i)) {
                on_action(*action);
            }
            Some(0)
        })?;
        let mut hotkeys = Self {
            window,
            registered: [false; ACTIONS.len()],
        };
        let conflicts = hotkeys.reload(config);
        Ok((hotkeys, conflicts))
    }

    fn unregister(&mut self) {
        for (i, active) in self.registered.iter_mut().enumerate() {
            if *active {
                unsafe { UnregisterHotKey(self.window.hwnd, i as i32 + 1) };
                *active = false;
            }
        }
    }

    pub fn reload(&mut self, config: &ShortcutConfig) -> Vec<ShortcutSlot> {
        self.unregister();
        let mut conflicts = Vec::new();
        for (i, (slot, _)) in ACTIONS.iter().enumerate() {
            let active = native_binding(config.get(*slot)).is_some_and(|(mods, key)| unsafe {
                RegisterHotKey(self.window.hwnd, i as i32 + 1, mods, key) != 0
            });
            self.registered[i] = active;
            if !active {
                conflicts.push(*slot);
            }
        }
        conflicts
    }
}

impl Drop for WindowsGlobalHotkeys {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[test]
fn case_aliases_conflict() {
    let mut a = ShortcutConfig::default().global_capture;
    a.key = ShortcutKey::Char('a');
    let mut b = a;
    b.key = ShortcutKey::Char('A');
    assert!(native_binding(a).is_some());
    assert_eq!(native_binding(a), native_binding(b));
}
