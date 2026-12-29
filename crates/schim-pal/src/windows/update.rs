//! Windows ships a portable, Authenticode signed Schim-windows-<rust arch>.exe.
//! Signing certificate changes require a manual upgrade. No elevation is requested.
use super::dialogs::powershell;
use crate::PalError;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fail(e: impl ToString) -> PalError {
    PalError::UpdateFailed(e.to_string())
}

pub fn current_app_bundle_path() -> Option<PathBuf> {
    std::env::current_exe().ok()
}
pub fn is_update_target_writable(target: &Path) -> bool {
    let probe = target.with_extension(format!("{}.probe", std::process::id()));
    if let Ok(file) = fs::File::create_new(&probe) {
        drop(file);
        fs::remove_file(probe).is_ok()
    } else {
        false
    }
}

use super::update_script::{VERIFY, relaunch_script};
// Preserve the digest approved by the update coordinator across the UI handoff.
static APPROVED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
fn staged(target: &Path) -> PathBuf {
    target.with_extension(format!("{}.next.exe", std::process::id()))
}
pub fn stage_executable(src: &Path, target: &Path, hash: &str) -> Result<(), PalError> {
    let next = staged(target);
    let mut output = fs::File::create_new(&next).map_err(fail)?;
    let result = (|| {
        std::io::copy(&mut fs::File::open(src).map_err(fail)?, &mut output).map_err(fail)?;
        drop(output);
        let out = powershell(VERIFY)
            .env("S_TARGET", target)
            .env("S_NEW", &next)
            .env("S_HASH", hash)
            .output()
            .map_err(fail)?;
        if !out.status.success() {
            return Err(fail(String::from_utf8_lossy(&out.stderr)));
        }
        *APPROVED
            .lock()
            .map_err(|_| fail("Update lock unavailable"))? = Some(hash.to_owned());
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(next);
    }
    result
}
pub fn schedule_relaunch_app(target: &Path) -> Result<(), PalError> {
    let next = staged(target);
    let mut approved = APPROVED
        .lock()
        .map_err(|_| fail("Update lock unavailable"))?;
    let hash = approved
        .as_ref()
        .ok_or_else(|| fail("No verified update"))?;
    let script = relaunch_script();
    let launched = powershell(&script)
        .env("S_PID", std::process::id().to_string())
        .env("S_TARGET", target)
        .env("S_NEW", &next)
        .env("S_HASH", hash)
        .spawn();
    approved.take();
    complete_launch(&next, launched.map(|_| ()))
}

fn complete_launch(next: &Path, result: std::io::Result<()>) -> Result<(), PalError> {
    if let Err(e) = result {
        fs::remove_file(next).map_err(fail)?;
        return Err(fail(e));
    }
    Ok(())
}
#[test]
fn failed_launch_allows_restage() {
    let path = std::env::temp_dir().join(format!("schim-{}.next.exe", std::process::id()));
    fs::File::create_new(&path).unwrap();
    assert!(complete_launch(&path, Err(std::io::Error::other("spawn"))).is_err());
    fs::File::create_new(&path).unwrap();
    complete_launch(&path, Ok(())).unwrap();
    fs::remove_file(path).unwrap();
}

#[test]
fn failed_verification_removes_partial_file() {
    let path = std::env::temp_dir().join(format!("schim-test-{}.part", std::process::id()));
    fs::File::create_new(&path).unwrap();
    assert!(super::verify_download(&path, "invalid").is_err());
    assert!(!path.exists());
    assert!(!crate::network::secure_url("http://example.com", false));
}
