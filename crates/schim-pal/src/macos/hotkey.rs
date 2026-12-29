//! macOS global hotkeys using Carbon RegisterEventHotKey (no Accessibility TCC prompt needed).

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;

use block2::RcBlock;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidActivateApplicationNotification};
use objc2_foundation::{NSNotification, NSObjectProtocol};
use schim_core::{HotkeyBinding, ShortcutConfig, ShortcutKey, ShortcutModifiers, ShortcutSlot};

use crate::{CaptureStartup, CaptureTrace, PalError, SystemAction};

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOTKEY_PRESSED: u32 = 6;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOTKEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const SCHIM_HOTKEY_SIG: u32 = u32::from_be_bytes(*b"SCHM");
const CAPTURE_CANCEL: u32 = u32::from_be_bytes(*b"SCES");
const CAPTURE_CONFIRM: u32 = u32::from_be_bytes(*b"SCEN");

// HIToolbox/Events.h modifier masks
const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type OSStatus = i32;

type EventHandlerProcPtr = extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerProcPtr,
        num_types: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RemoveEventHandler(handler_ref: EventHandlerRef) -> OSStatus;
    fn RegisterEventHotKey(
        hot_key_code: u32,
        hot_key_modifiers: u32,
        hot_key_id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hot_key: EventHotKeyRef) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: u32,
        actual_size: *mut u32,
        data: *mut c_void,
    ) -> OSStatus;
}

fn modifiers_to_carbon(mods: ShortcutModifiers) -> u32 {
    let mut mask = 0u32;
    if mods.cmd {
        mask |= CMD_KEY;
    }
    if mods.shift {
        mask |= SHIFT_KEY;
    }
    if mods.alt {
        mask |= OPTION_KEY;
    }
    if mods.ctrl {
        mask |= CONTROL_KEY;
    }
    mask
}

/// Maps `ShortcutKey` to macOS HIToolbox virtual keycodes (`Events.h`).
pub fn shortcut_key_to_carbon_vk(key: ShortcutKey) -> Option<u32> {
    match key {
        ShortcutKey::Char(ch) => match ch.to_ascii_uppercase() {
            'A' => Some(0x00),
            'S' => Some(0x01),
            'D' => Some(0x02),
            'F' => Some(0x03),
            'H' => Some(0x04),
            'G' => Some(0x05),
            'Z' => Some(0x06),
            'X' => Some(0x07),
            'C' => Some(0x08),
            'V' => Some(0x09),
            'B' => Some(0x0B),
            'Q' => Some(0x0C),
            'W' => Some(0x0D),
            'E' => Some(0x0E),
            'R' => Some(0x0F),
            'Y' => Some(0x10),
            'T' => Some(0x11),
            '1' => Some(0x12),
            '2' => Some(0x13),
            '3' => Some(0x14),
            '4' => Some(0x15),
            '6' => Some(0x16),
            '5' => Some(0x17),
            '=' => Some(0x18),
            '9' => Some(0x19),
            '7' => Some(0x1A),
            '-' => Some(0x1B),
            '8' => Some(0x1C),
            '0' => Some(0x1D),
            ']' => Some(0x1E),
            'O' => Some(0x1F),
            'U' => Some(0x20),
            '[' => Some(0x21),
            'I' => Some(0x22),
            'P' => Some(0x23),
            'L' => Some(0x25),
            'J' => Some(0x26),
            '\'' => Some(0x27),
            'K' => Some(0x28),
            ';' => Some(0x29),
            '\\' => Some(0x2A),
            ',' => Some(0x2B),
            '/' => Some(0x2C),
            'N' => Some(0x2D),
            'M' => Some(0x2E),
            '.' => Some(0x2F),
            '`' => Some(0x32),
            _ => None,
        },
        ShortcutKey::Tab => Some(0x30),
        ShortcutKey::Space => Some(0x31),
        ShortcutKey::Enter => Some(0x24),
        ShortcutKey::Escape => Some(0x35),
        // Mouse gestures are recognised in-app only, never registered system-wide.
        ShortcutKey::Mouse(_) => None,
        ShortcutKey::F(n) => match n {
            1 => Some(0x7A),
            2 => Some(0x78),
            3 => Some(0x63),
            4 => Some(0x76),
            5 => Some(0x60),
            6 => Some(0x61),
            7 => Some(0x62),
            8 => Some(0x64),
            9 => Some(0x65),
            10 => Some(0x6D),
            11 => Some(0x67),
            12 => Some(0x6F),
            _ => None,
        },
    }
}

struct HotkeyContext {
    callback: Box<dyn Fn(SystemAction) + Send + Sync>,
}

impl EventHotKeyID {
    fn action(self) -> Option<SystemAction> {
        match self.signature {
            CAPTURE_CANCEL => Some(SystemAction::CaptureStartup(
                self.id,
                CaptureStartup::Cancel,
            )),
            CAPTURE_CONFIRM => Some(SystemAction::CaptureStartup(
                self.id,
                CaptureStartup::Confirm,
            )),
            SCHIM_HOTKEY_SIG => match self.id {
                1 => Some(SystemAction::StartCapture),
                2 => Some(SystemAction::StartOcrCapture),
                6 => Some(SystemAction::StartTranslation),
                3 => Some(SystemAction::StartRecording),
                7 => Some(SystemAction::CloseAllPins),
                4 => Some(SystemAction::UnlockAllPins),
                5 => Some(SystemAction::ToggleCaptureCursor),
                _ => None,
            },
            _ => None,
        }
    }
}

extern "C" fn hotkey_handler(
    _next: EventHandlerCallRef,
    event: EventRef,
    user_data: *mut c_void,
) -> OSStatus {
    if user_data.is_null() || event.is_null() {
        return -1;
    }
    let mut hk_id = EventHotKeyID {
        signature: 0,
        id: 0,
    };
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOTKEY_ID,
            ptr::null_mut(),
            size_of::<EventHotKeyID>() as u32,
            ptr::null_mut(),
            (&mut hk_id as *mut EventHotKeyID).cast::<c_void>(),
        )
    };
    if status == 0
        && let Some(act) = hk_id.action()
    {
        let ctx = unsafe { &*(user_data as *const HotkeyContext) };
        (ctx.callback)(act);
    }
    0
}

/// Manages active Carbon global hotkeys with in-place live reload support.
pub struct MacGlobalHotkeys {
    handler_ref: EventHandlerRef,
    hotkey_refs: Vec<EventHotKeyRef>,
    ctx: Arc<HotkeyContext>,
}

impl MacGlobalHotkeys {
    pub fn register<F>(on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + Send + Sync + 'static,
    {
        Self::register_with_config(&ShortcutConfig::default(), on_action).map(|(hk, _)| hk)
    }

    pub fn register_with_config<F>(
        config: &ShortcutConfig,
        on_action: F,
    ) -> Result<(Self, Vec<ShortcutSlot>), PalError>
    where
        F: Fn(SystemAction) + Send + Sync + 'static,
    {
        let ctx = Arc::new(HotkeyContext {
            callback: Box::new(on_action),
        });

        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOTKEY_PRESSED,
        };
        let target = unsafe { GetApplicationEventTarget() };
        let mut handler_ref: EventHandlerRef = ptr::null_mut();
        let status = unsafe {
            InstallEventHandler(
                target,
                hotkey_handler,
                1,
                &spec,
                // The allocation lives until after RemoveEventHandler in Drop.
                Arc::as_ptr(&ctx).cast_mut().cast::<c_void>(),
                &mut handler_ref,
            )
        };
        if status != 0 {
            return Err(PalError::HotkeyFailed(format!(
                "InstallEventHandler failed with OSStatus {status}"
            )));
        }

        let mut hotkeys = Self {
            handler_ref,
            hotkey_refs: Vec::new(),
            ctx,
        };
        let failed = hotkeys.reload(config);
        Ok((hotkeys, failed))
    }

    /// Only while the passive selection windows are up. This avoids forwarding
    /// Escape or Return to the source app without monitoring its keyboard.
    pub fn capture_startup_keys(&self, trace: CaptureTrace) -> CaptureStartupKeys {
        let id = trace.id as u32;
        let ctx = Arc::clone(&self.ctx);
        let changed = RcBlock::new(move |_: ptr::NonNull<NSNotification>| {
            (ctx.callback)(SystemAction::CaptureStartup(
                id,
                CaptureStartup::ForegroundChanged,
            ));
        });
        // No AppKit work on the notification thread. The Send + Sync callback
        // only queues an event for the main thread, tagged with this capture.
        let observer = unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceDidActivateApplicationNotification),
                    None,
                    None,
                    &changed,
                )
        };
        let mut keys = CaptureStartupKeys {
            observer,
            refs: Vec::with_capacity(2),
            trace,
        };
        let target = unsafe { GetApplicationEventTarget() };
        for (key, signature) in [
            (ShortcutKey::Escape, CAPTURE_CANCEL),
            (ShortcutKey::Enter, CAPTURE_CONFIRM),
        ] {
            let Some(code) = shortcut_key_to_carbon_vk(key) else {
                continue;
            };
            let mut handle = ptr::null_mut();
            let event = EventHotKeyID { signature, id };
            // kEventHotKeyExclusive fails if another app already owns the shortcut.
            let status = unsafe { RegisterEventHotKey(code, 0, event, target, 1, &mut handle) };
            if status == 0 && !handle.is_null() {
                keys.refs.push(handle);
            } else {
                tracing::warn!(capture = trace.id, status, action = ?event.action(), "capture startup shortcut unavailable");
            }
        }
        tracing::debug!(
            capture = trace.id,
            registered = keys.registered(),
            elapsed_us = trace.elapsed_us(),
            "capture startup shortcuts ready"
        );
        keys
    }

    /// Unregisters existing global hotkeys and immediately registers all bindings in `config`.
    /// Returns any slots whose OS registration failed (e.g., already bound by macOS or another app).
    pub fn reload(&mut self, config: &ShortcutConfig) -> Vec<ShortcutSlot> {
        for hk in self.hotkey_refs.drain(..) {
            unsafe {
                let _ = UnregisterEventHotKey(hk);
            }
        }

        let target = unsafe { GetApplicationEventTarget() };
        let entries: [(u32, ShortcutSlot, HotkeyBinding); 7] = [
            (1, ShortcutSlot::GlobalCapture, config.global_capture),
            (2, ShortcutSlot::GlobalOcr, config.global_ocr),
            (6, ShortcutSlot::GlobalTranslate, config.global_translate),
            (3, ShortcutSlot::GlobalRecord, config.global_record),
            (7, ShortcutSlot::GlobalClosePins, config.global_close_pins),
            (4, ShortcutSlot::GlobalUnlockPins, config.global_unlock_pins),
            (
                5,
                ShortcutSlot::GlobalToggleCursor,
                config.global_toggle_cursor,
            ),
        ];

        let mut failed_slots = Vec::new();
        for (id, slot, binding) in entries {
            let Some(vk) = shortcut_key_to_carbon_vk(binding.key) else {
                tracing::warn!(?slot, binding = %binding, "unsupported Carbon virtual keycode");
                failed_slots.push(slot);
                continue;
            };
            let mods = modifiers_to_carbon(binding.modifiers);
            let mut hk_ref: EventHotKeyRef = ptr::null_mut();
            let hk_id = EventHotKeyID {
                signature: SCHIM_HOTKEY_SIG,
                id,
            };
            let st = unsafe { RegisterEventHotKey(vk, mods, hk_id, target, 0, &mut hk_ref) };
            if st == 0 && !hk_ref.is_null() {
                self.hotkey_refs.push(hk_ref);
            } else {
                tracing::warn!(
                    ?slot,
                    binding = %binding,
                    status = st,
                    "failed to register macOS global hotkey (may conflict with system/other app)"
                );
                failed_slots.push(slot);
            }
        }
        failed_slots
    }
}

impl Drop for MacGlobalHotkeys {
    fn drop(&mut self) {
        for hk in self.hotkey_refs.drain(..) {
            unsafe {
                let _ = UnregisterEventHotKey(hk);
            }
        }
        if !self.handler_ref.is_null() {
            unsafe {
                let _ = RemoveEventHandler(self.handler_ref);
            }
            self.handler_ref = ptr::null_mut();
        }
    }
}

/// Main-thread guard. No changes to the saved shortcuts or the normal Carbon
/// registrations, even on cancellation, worker failure or application exit.
pub struct CaptureStartupKeys {
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    refs: Vec<EventHotKeyRef>,
    trace: CaptureTrace,
}

impl CaptureStartupKeys {
    pub fn registered(&self) -> usize {
        self.refs.len()
    }
}

impl Drop for CaptureStartupKeys {
    fn drop(&mut self) {
        unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .removeObserver(self.observer.as_ref());
        }
        for handle in self.refs.drain(..) {
            let status = unsafe { UnregisterEventHotKey(handle) };
            if status != 0 {
                tracing::warn!(
                    capture = self.trace.id,
                    status,
                    "capture startup shortcut release failed"
                );
            }
        }
        tracing::debug!(
            capture = self.trace.id,
            elapsed_us = self.trace.elapsed_us(),
            "capture startup shortcuts released"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_commands_do_not_alias_configured_shortcuts() {
        let action = |signature| EventHotKeyID { signature, id: 1 }.action();
        assert_eq!(action(SCHIM_HOTKEY_SIG), Some(SystemAction::StartCapture));
        assert_eq!(
            action(CAPTURE_CANCEL),
            Some(SystemAction::CaptureStartup(1, CaptureStartup::Cancel))
        );
        assert_eq!(
            action(CAPTURE_CONFIRM),
            Some(SystemAction::CaptureStartup(1, CaptureStartup::Confirm))
        );
        assert_eq!(action(0), None);
    }
}
