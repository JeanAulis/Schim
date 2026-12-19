use crate::PalError;
use schim_core::{ComponentPrompt, ComponentPromptAction};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    w,
};

pub(super) fn powershell(script: &str) -> Command {
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    cmd.creation_flags(0x08000000).args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        script,
    ]);
    cmd
}

// WinForms wraps the native common dialogs. Keep user paths out of script text.
fn choose(kind: &str, dir: Option<&Path>, name: &str, extensions: &[&str]) -> Option<PathBuf> {
    let filter = extensions
        .iter()
        .map(|e| format!("*.{}", e.trim_start_matches('.')))
        .collect::<Vec<_>>()
        .join(";");
    let output=powershell(r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
if ($env:S_KIND -eq 'folder'){
$d=New-Object Windows.Forms.FolderBrowserDialog
$d.SelectedPath=$env:S_DIR
}else{
if ($env:S_KIND -eq 'save'){$d=New-Object Windows.Forms.SaveFileDialog}else{$d=New-Object Windows.Forms.OpenFileDialog}
$d.InitialDirectory=$env:S_DIR
$d.FileName=$env:S_NAME
if($env:S_FILTER){$d.Filter="$env:S_FILTER|$env:S_FILTER"}
}
if($d.ShowDialog() -eq 'OK'){
if($env:S_KIND -eq 'folder'){[Console]::Write($d.SelectedPath)}else{[Console]::Write($d.FileName)}
}
"#).env("S_KIND",kind).env("S_DIR",dir.unwrap_or(Path::new(""))).env("S_NAME",name).env("S_FILTER",filter).output().ok()?;
    (output.status.success() && !output.stdout.is_empty())
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).as_ref()))
}
pub fn choose_directory_dialog(dir: Option<&Path>) -> Option<PathBuf> {
    choose("folder", dir, "", &[])
}
pub fn choose_save_file_dialog(
    dir: Option<&Path>,
    name: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    choose("save", dir, name, extensions)
}
pub fn choose_open_file_dialog(dir: Option<&Path>, extensions: &[&str]) -> Option<PathBuf> {
    choose("open", dir, "", extensions)
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
pub fn open_url_in_browser(url: &str) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains('\0') {
        return false;
    }
    (unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize)
        > 32
}
pub fn show_warning_alert(title: &str, message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide(title).as_ptr(),
            MB_ICONWARNING,
        )
    };
}
pub fn show_optional_component_prompt(
    p: &ComponentPrompt,
) -> Result<ComponentPromptAction, PalError> {
    let msg = format!(
        "{}\n\nYes — {}\nNo — {}\nCancel — {}",
        p.message, p.download_label, p.open_settings_label, p.later_label
    );
    Ok(
        match unsafe {
            MessageBoxW(
                null_mut(),
                wide(&msg).as_ptr(),
                wide(&p.title).as_ptr(),
                MB_YESNOCANCEL | MB_DEFBUTTON3,
            )
        } {
            IDYES => ComponentPromptAction::Download,
            IDNO => ComponentPromptAction::OpenSettings,
            _ => ComponentPromptAction::Later,
        },
    )
}
pub struct PlatformStatusToast(windows_sys::Win32::Foundation::HWND);
impl PlatformStatusToast {
    pub fn show(message: &str, error: bool) -> Result<Self, PalError> {
        let text = if error {
            format!("! {message}")
        } else {
            message.to_owned()
        };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("STATIC"),
                wide(&text).as_ptr(),
                WS_POPUP | WS_VISIBLE | WS_BORDER | 1 | 0x200,
                (GetSystemMetrics(SM_CXSCREEN) - 480) / 2,
                80,
                480,
                52,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            Err(PalError::WindowFailed(
                std::io::Error::last_os_error().to_string(),
            ))
        } else {
            Ok(Self(hwnd))
        }
    }
}
impl Drop for PlatformStatusToast {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}
