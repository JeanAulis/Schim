//! The system Unicode EDIT control owns its caret and native IME candidate UI.
use raw_window_handle::HasWindowHandle;
use schim_core::{RectF, TextStyle};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::EM_SETSEL,
            HiDpi::GetDpiForWindow,
            Input::{
                Ime::*,
                KeyboardAndMouse::{GetFocus, SetFocus},
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use super::window::hwnd;
use crate::PalError;

pub struct WindowsImeSession {
    parent: HWND,
    edit: HWND,
    font: HFONT,
}

impl WindowsImeSession {
    pub fn attach(
        window: &impl HasWindowHandle,
        rect: RectF,
        initial_text: &str,
        style: &TextStyle,
    ) -> Result<Self, PalError> {
        let parent = hwnd(window)?;
        let scale = unsafe { GetDpiForWindow(parent) }.max(96) as f32 / 96.;
        let text: Vec<u16> = initial_text
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let edit = unsafe {
            CreateWindowExW(
                0,
                w!("EDIT"),
                text.as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | ES_MULTILINE as u32
                    | ES_AUTOVSCROLL as u32
                    | ES_WANTRETURN as u32,
                (rect.x * scale).round() as i32,
                (rect.y * scale).round() as i32,
                (rect.width.max(120.) * scale).round() as i32,
                (rect.height.max(36.) * scale).round() as i32,
                parent,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if edit.is_null() {
            return Err(PalError::WindowFailed(format!(
                "CreateWindowExW(EDIT): {}",
                io::Error::last_os_error()
            )));
        }
        let family: Vec<u16> = style
            .font_family
            .as_deref()
            .unwrap_or("Segoe UI")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let font = unsafe {
            CreateFontW(
                -(style.font_size.max(10.) * scale).round() as i32,
                0,
                0,
                0,
                if style.bold { FW_BOLD } else { FW_NORMAL } as i32,
                style.italic.into(),
                0,
                0,
                DEFAULT_CHARSET.into(),
                OUT_DEFAULT_PRECIS.into(),
                CLIP_DEFAULT_PRECIS.into(),
                DEFAULT_QUALITY.into(),
                DEFAULT_PITCH.into(),
                family.as_ptr(),
            )
        };
        unsafe {
            SendMessageW(edit, WM_SETFONT, font as usize, 1);
            SetFocus(edit);
            SendMessageW(edit, EM_SETSEL, text.len() - 1, (text.len() - 1) as isize);
        }
        Ok(Self { parent, edit, font })
    }

    pub fn finish_and_detach(self) -> String {
        unsafe {
            let context = ImmGetContext(self.edit);
            if !context.is_null() {
                ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
                ImmReleaseContext(self.edit, context);
            }
            let len = GetWindowTextLengthW(self.edit).saturating_add(1);
            let mut text = vec![0u16; len as usize];
            let copied = GetWindowTextW(self.edit, text.as_mut_ptr(), len);
            String::from_utf16_lossy(&text[..copied as usize]).replace("\r\n", "\n")
        }
    }
}

impl Drop for WindowsImeSession {
    fn drop(&mut self) {
        unsafe {
            if GetParent(self.edit) == self.parent {
                if GetFocus() == self.edit {
                    SetFocus(self.parent);
                }
                DestroyWindow(self.edit);
            }
            if !self.font.is_null() {
                DeleteObject(self.font);
            }
        }
    }
}
