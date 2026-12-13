//! Native macOS optional component probing, download/verification/install, and alert prompt.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSApplication,
};
use objc2_foundation::{MainThreadMarker, NSString};
use schim_core::{
    ComponentPrompt, ComponentPromptAction, i18n, is_valid_sha256_hex, sha256_file,
    validate_install_rel_path,
};

use crate::PalError;
use crate::macos::updater::download_file_with_progress;
use crate::paths::optional_components_dir;

/// Checks on demand whether an optional component payload is already installed under
/// [`optional_components_dir`].
pub fn probe_optional_component(install_rel_path: &str) -> Result<bool, PalError> {
    probe_optional_component_in(&optional_components_dir(), install_rel_path)
}

fn probe_optional_component_in(base_dir: &Path, install_rel_path: &str) -> Result<bool, PalError> {
    let rel = validate_install_rel_path(install_rel_path).map_err(PalError::ComponentFailed)?;
    let full = base_dir.join(rel);
    Ok(fs::metadata(&full).is_ok_and(|meta| meta.is_file() && meta.len() > 0))
}

/// Downloads an optional component over HTTPS, verifies its SHA-256 digest, and atomically
/// moves it into [`optional_components_dir`]. Returns `Ok(false)` if cancelled.
pub fn install_optional_component(
    url: &str,
    install_rel_path: &str,
    expected_sha256: &str,
    expected_bytes: u64,
    user_agent: &str,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    install_optional_component_into(
        &optional_components_dir(),
        url,
        install_rel_path,
        expected_sha256,
        expected_bytes,
        user_agent,
        cancel,
        on_progress,
    )
}

fn install_optional_component_into(
    base_dir: &Path,
    url: &str,
    install_rel_path: &str,
    expected_sha256: &str,
    expected_bytes: u64,
    user_agent: &str,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    validate_component_url(url)?;
    let rel = validate_install_rel_path(install_rel_path).map_err(PalError::ComponentFailed)?;
    if !is_valid_sha256_hex(expected_sha256) {
        return Err(PalError::ComponentFailed(
            "invalid expected SHA-256 checksum".into(),
        ));
    }

    let final_path = base_dir.join(rel);
    let Some(parent_dir) = final_path.parent() else {
        return Err(PalError::ComponentFailed(
            "invalid component target directory".into(),
        ));
    };
    fs::create_dir_all(parent_dir)
        .map_err(|e| PalError::ComponentFailed(format!("failed to create component dir: {e}")))?;

    let tmp_path = parent_dir.join(format!(".schim-component-{}.part", unique_stamp()));
    let _cleanup = TempFileGuard(tmp_path.clone());

    let completed = download_file_with_progress(
        url,
        &tmp_path,
        user_agent,
        expected_bytes,
        cancel,
        on_progress,
    )
    .map_err(|e| match e {
        PalError::UpdateFailed(msg) => PalError::ComponentFailed(msg),
        other => other,
    })?;

    if !completed || cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }

    verify_and_commit_component(&tmp_path, &final_path, expected_sha256)?;
    Ok(true)
}

fn verify_and_commit_component(
    staged_file: &Path,
    final_path: &Path,
    expected_sha256: &str,
) -> Result<(), PalError> {
    let actual_sha = sha256_file(staged_file)
        .map_err(|e| PalError::ComponentFailed(format!("failed to hash component: {e}")))?;
    if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
        tracing::error!(
            expected = %expected_sha256,
            actual = %actual_sha,
            "SHA-256 mismatch for optional component"
        );
        return Err(PalError::ComponentFailed(
            i18n::t().comp_err_checksum.to_string(),
        ));
    }
    fs::rename(staged_file, final_path)
        .map_err(|e| PalError::ComponentFailed(format!("failed to install component: {e}")))?;
    Ok(())
}

/// Presents the unified macOS confirmation alert when a feature requires a missing component.
pub fn show_optional_component_prompt(
    prompt: &ComponentPrompt,
) -> Result<ComponentPromptAction, PalError> {
    let mtm = MainThreadMarker::new().ok_or_else(|| {
        PalError::ComponentFailed("component prompt must run on the main thread".into())
    })?;
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&prompt.title));
    alert.setInformativeText(&NSString::from_str(&prompt.message));
    alert.addButtonWithTitle(&NSString::from_str(&prompt.download_label));
    alert.addButtonWithTitle(&NSString::from_str(&prompt.later_label));
    alert.addButtonWithTitle(&NSString::from_str(&prompt.open_settings_label));

    let response = alert.runModal();
    if response == NSAlertFirstButtonReturn {
        Ok(ComponentPromptAction::Download)
    } else if response == NSAlertSecondButtonReturn {
        Ok(ComponentPromptAction::Later)
    } else {
        Ok(ComponentPromptAction::OpenSettings)
    }
}

fn validate_component_url(url: &str) -> Result<(), PalError> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if std::env::var_os("SCHIM_COMPONENT_ALLOW_LOCALHOST").is_some()
        && (url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost"))
    {
        return Ok(());
    }
    Err(PalError::ComponentFailed(format!(
        "refusing insecure component download URL: {url}"
    )))
}

fn unique_stamp() -> String {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{pid}-{nanos}")
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::Sha256;

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn verify_commit_and_probe_optional_component_roundtrip() {
        let root = std::env::temp_dir().join(format!("schim-comp-test-{}", unique_stamp()));
        fs::create_dir_all(&root).unwrap();
        let _guard = TempDirGuard(root.clone());

        assert!(!probe_optional_component_in(&root, "rapidocr/model.onnx").unwrap());

        let payload = b"sample-optional-component-payload";
        let mut hasher = Sha256::new();
        hasher.update(payload);
        let digest = hasher.finalize_hex();

        let target = root.join("rapidocr").join("model.onnx");
        fs::create_dir_all(target.parent().unwrap()).unwrap();

        // Wrong checksum fails and leaves target absent.
        let bad_part = target.with_extension("bad.part");
        fs::write(&bad_part, payload).unwrap();
        assert!(verify_and_commit_component(&bad_part, &target, &"0".repeat(64)).is_err());
        let _ = fs::remove_file(&bad_part);
        assert!(!probe_optional_component_in(&root, "rapidocr/model.onnx").unwrap());

        // Matching checksum commits atomically and probe reports installed.
        let good_part = target.with_extension("good.part");
        fs::write(&good_part, payload).unwrap();
        verify_and_commit_component(&good_part, &target, &digest).unwrap();
        assert!(!good_part.exists());
        assert!(probe_optional_component_in(&root, "rapidocr/model.onnx").unwrap());
        assert_eq!(fs::read(&target).unwrap(), payload);
    }

    #[test]
    fn rejects_plain_http_component_urls() {
        assert!(validate_component_url("https://example.com/model.bin").is_ok());
        assert!(validate_component_url("http://example.com/model.bin").is_err());
    }
}
