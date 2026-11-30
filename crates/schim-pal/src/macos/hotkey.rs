//! macOS global hotkeys using Carbon RegisterEventHotKey (no Accessibility TCC prompt needed).

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use crate::{PalError, SystemAction};

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOTKEY_PRESSED: u32 = 6;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOTKEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const SCHIM_HOTKEY_SIG: u32 = u32::from_be_bytes(*b"SCHM");

const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;

// ANSI virtual keycodes from HIToolbox/Events.h
const K_VK_ANSI_A: u32 = 0x00;
const K_VK_ANSI_O: u32 = 0x1F;
const K_VK_ANSI_R: u32 = 0x0F;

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

type EventHandlerProcPtr =
    extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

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

struct HotkeyContext {
    callback: Box<dyn Fn(SystemAction) + Send + Sync>,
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
    if status == 0 && hk_id.signature == SCHIM_HOTKEY_SIG {
        let action = match hk_id.id {
            1 => Some(SystemAction::StartCapture),
            2 => Some(SystemAction::StartOcrCapture),
            3 => Some(SystemAction::StartRecording),
            _ => None,
        };
        if let Some(act) = action {
            let ctx = unsafe { &*(user_data as *const HotkeyContext) };
            (ctx.callback)(act);
        }
    }
    0
}

/// Manages active Carbon global hotkeys (`Cmd+Shift+A`, `Cmd+Shift+O`, `Cmd+Shift+R`).
pub struct MacGlobalHotkeys {
    handler_ref: EventHandlerRef,
    hotkey_refs: Vec<EventHotKeyRef>,
    ctx_ptr: *mut HotkeyContext,
}

impl MacGlobalHotkeys {
    pub fn register<F>(on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + Send + Sync + 'static,
    {
        let ctx = Box::new(HotkeyContext {
            callback: Box::new(on_action),
        });
        let ctx_ptr = Box::into_raw(ctx);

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
                ctx_ptr.cast::<c_void>(),
                &mut handler_ref,
            )
        };
        if status != 0 {
            unsafe { drop(Box::from_raw(ctx_ptr)) };
            return Err(PalError::HotkeyFailed(format!(
                "InstallEventHandler failed with OSStatus {status}"
            )));
        }

        let bindings = [
            (1u32, K_VK_ANSI_A, CMD_KEY | SHIFT_KEY),
            (2u32, K_VK_ANSI_O, CMD_KEY | SHIFT_KEY),
            (3u32, K_VK_ANSI_R, CMD_KEY | SHIFT_KEY),
        ];

        let mut hotkey_refs = Vec::new();
        for (id, vk, mods) in bindings {
            let mut hk_ref: EventHotKeyRef = ptr::null_mut();
            let hk_id = EventHotKeyID {
                signature: SCHIM_HOTKEY_SIG,
                id,
            };
            let st = unsafe { RegisterEventHotKey(vk, mods, hk_id, target, 0, &mut hk_ref) };
            if st == 0 && !hk_ref.is_null() {
                hotkey_refs.push(hk_ref);
            } else {
                tracing::warn!(
                    hotkey_id = id,
                    status = st,
                    "failed to register macOS global hotkey (may already be bound)"
                );
            }
        }

        Ok(Self {
            handler_ref,
            hotkey_refs,
            ctx_ptr,
        })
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
        if !self.ctx_ptr.is_null() {
            unsafe {
                drop(Box::from_raw(self.ctx_ptr));
            }
            self.ctx_ptr = ptr::null_mut();
        }
    }
}
