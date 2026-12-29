//! Windows manages OCR packs. Only application-owned payloads use Schim's installer.
use crate::PalError;
#[cfg(windows)]
use schim_core::{ComponentPrompt, ComponentPromptAction, i18n};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(windows)]
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::*};

/// Shared by the Windows updater and optional component installer after transfer.
pub fn verify_download(path: &Path, expected: &str) -> Result<String, String> {
    let result = schim_core::sha256_file(path)
        .map_err(|e| e.to_string())
        .and_then(|actual| {
            if actual.eq_ignore_ascii_case(expected) {
                Ok(actual)
            } else {
                Err("SHA-256 mismatch".to_owned())
            }
        });
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn fail(error: impl std::fmt::Display) -> PalError {
    PalError::ComponentFailed(error.to_string())
}

#[cfg(windows)]
fn destination(rel: &str) -> Result<std::path::PathBuf, PalError> {
    if rel.contains(':') {
        return Err(fail("Invalid component path"));
    }
    Ok(crate::paths::optional_components_dir()
        .join(schim_core::validate_install_rel_path(rel).map_err(fail)?))
}
#[cfg(windows)]
pub fn probe_optional_component(rel: &str) -> Result<bool, PalError> {
    match destination(rel)?.metadata() {
        Ok(m) => Ok(m.is_file() && m.len() > 0),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(fail(e)),
    }
}
#[cfg(windows)]
pub fn install_optional_component(
    url: &str,
    rel: &str,
    sha: &str,
    size: u64,
    agent: &str,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    if !url.starts_with("https://") {
        return Err(fail("HTTPS required"));
    }
    install(&destination(rel)?, sha, cancel, |stage| {
        // The downloader enforces nonzero totals. Component sizes are estimates.
        crate::platform::download_file_with_progress(
            crate::network::Purpose::Component,
            url,
            stage,
            agent,
            0,
            cancel,
            &|bytes, _| progress(bytes, size),
        )
    })
}

/// The downloader writes to a fresh path, closes it before returning, reports cumulative
/// bytes and returns Ok(false) on cancellation. Size is an estimate. We own cleanup.
fn install(
    dest: &Path,
    sha: &str,
    cancel: &AtomicBool,
    download: impl FnOnce(&Path) -> Result<bool, PalError>,
) -> Result<bool, PalError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let parent = dest
        .parent()
        .ok_or_else(|| fail("Invalid component path"))?;
    fs::create_dir_all(parent).map_err(fail)?;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = parent.join(format!(
        ".install-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).map_err(fail)?;
    let stage = dir.join("payload");
    let result = (|| {
        if !download(&stage)? || cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        verify_download(&stage, sha).map_err(fail)?;
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        fs::rename(&stage, dest).map_err(fail)?;
        Ok(true)
    })();
    let _ = fs::remove_file(stage);
    let _ = fs::remove_dir(dir);
    result
}

#[cfg(windows)]
fn dialog(title: &str, message: &str, flags: u32) -> Result<i32, PalError> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let title = wide(title);
    let message = wide(message);
    // SAFETY: both strings remain terminated and alive for this synchronous call.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            flags | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if answer == 0 {
        Err(fail(std::io::Error::last_os_error()))
    } else {
        Ok(answer)
    }
}
#[cfg(windows)]
pub fn show_optional_component_prompt(
    p: &ComponentPrompt,
) -> Result<ComponentPromptAction, PalError> {
    let labels = if i18n::locale() == i18n::Locale::ZhHans {
        ["是", "否", "取消"]
    } else {
        ["Yes", "No", "Cancel"]
    };
    let message = format!(
        "{}\n\n{} — {}\n{} — {}\n{} — {}",
        p.message,
        labels[0],
        p.download_label,
        labels[1],
        p.open_settings_label,
        labels[2],
        p.later_label
    );
    Ok(
        match dialog(&p.title, &message, MB_YESNOCANCEL | MB_DEFBUTTON3)? {
            IDYES => ComponentPromptAction::Download,
            IDNO => ComponentPromptAction::OpenSettings,
            _ => ComponentPromptAction::Later,
        },
    )
}
#[cfg(windows)]
pub fn prompt_ocr_language() -> Result<(), PalError> {
    let message = if i18n::locale() == i18n::Locale::ZhHans {
        "未找到适用的 Windows OCR 语言包。是否打开语言设置？请在所需语言的语言选项中安装基本键入和文字识别功能，然后重试。"
    } else {
        "No matching Windows OCR language pack is installed. Open Language settings? Install Basic typing and OCR in your language options, then retry."
    };
    if dialog("Schim OCR", message, MB_YESNO | MB_DEFBUTTON2)? == IDYES {
        let uri = windows_sys::w!("ms-settings:regionlanguage");
        // SAFETY: static terminated URI, no parameters or owner.
        let code = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                uri,
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if code <= 32 {
            return Err(fail(format!("Cannot open language settings ({code})")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_corrupt_then_retry() {
        let root =
            std::env::temp_dir().join(format!("schim-component-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dest = root.join("model");
        fs::write(&dest, b"old").unwrap();
        let cancel = AtomicBool::new(false);
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for interrupted in [Ok(false), Err(fail("network"))] {
            let result = install(&dest, digest, &cancel, |stage| {
                fs::write(stage, b"partial").unwrap();
                interrupted
            });
            assert!(!matches!(result, Ok(true)));
            assert_eq!(fs::read(&dest).unwrap(), b"old");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        }
        let run = |bytes: &[u8], stop: bool| {
            install(&dest, digest, &cancel, |stage| {
                fs::write(stage, bytes).unwrap();
                cancel.store(stop, Ordering::Relaxed);
                Ok(true)
            })
        };
        assert!(!run(b"abc", true).unwrap());
        cancel.store(false, Ordering::Relaxed);
        assert!(run(b"bad", false).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert!(run(b"abc", false).unwrap());
        assert_eq!(fs::read(&dest).unwrap(), b"abc");
        fs::remove_file(dest).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
