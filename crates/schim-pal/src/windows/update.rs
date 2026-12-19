//! Windows ships a portable, Authenticode signed Schim-windows-<rust arch>.exe.
//! Signing certificate changes require a manual upgrade. No elevation is requested.
use super::dialogs::powershell;
use crate::PalError;
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

fn fail(e: impl ToString) -> PalError {
    PalError::UpdateFailed(e.to_string())
}

fn curl(url: &str, agent: &str, seconds: u32) -> Result<Command, PalError> {
    if !url.starts_with("https://") {
        return Err(fail("HTTPS required"));
    }
    let root = std::env::var_os("SystemRoot").ok_or_else(|| fail("Missing SystemRoot"))?;
    let mut cmd = Command::new(PathBuf::from(root).join(r"System32\curl.exe"));
    cmd.creation_flags(0x08000000).args([
        "-q",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--retry",
        "2",
        "--connect-timeout",
        "10",
        "--max-time",
        &seconds.to_string(),
        "--user-agent",
        agent,
        "--url",
        url,
    ]);
    Ok(cmd)
}
pub fn fetch_text_url(url: &str, agent: &str, seconds: u32) -> Result<String, PalError> {
    let out = curl(url, agent, seconds)?.output().map_err(fail)?;
    if !out.status.success() {
        return Err(fail(String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(fail)
}
struct Partial(PathBuf, bool);
impl Drop for Partial {
    fn drop(&mut self) {
        if self.1 {
            let _ = fs::remove_file(&self.0);
        }
    }
}
/// Caller owns a fresh destination. Cancellation and failures remove partial bytes.
pub fn download_file_with_progress(
    url: &str,
    dest: &Path,
    agent: &str,
    total: u64,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let mut cmd = curl(url, agent, 600)?;
    let file = fs::File::create_new(dest).map_err(fail)?;
    let mut guard = Partial(dest.to_owned(), true);
    let mut child = cmd.stdout(Stdio::from(file)).spawn().map_err(fail)?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        let status = child.try_wait().map_err(fail)?;
        let size = fs::metadata(dest).map(|m| m.len()).unwrap_or_default();
        progress(size, total);
        if let Some(status) = status {
            drop(cmd);
            if !status.success() || size == 0 || (total != 0 && size != total) {
                return Err(fail(format!("Download failed ({status}, {size}/{total})")));
            }
            guard.1 = false;
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(120))
    }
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

const VERIFY: &str = r#"
$ErrorActionPreference='Stop'
$old=Get-AuthenticodeSignature -LiteralPath $env:S_TARGET
$new=Get-AuthenticodeSignature -LiteralPath $env:S_NEW
if($old.Status -ne 'Valid' -or $new.Status -ne 'Valid' -or $old.SignerCertificate.Thumbprint -ne $new.SignerCertificate.Thumbprint){throw 'Invalid Schim signature'}
if((Get-FileHash -LiteralPath $env:S_NEW -Algorithm SHA256).Hash -ne $env:S_HASH){throw 'Checksum mismatch'}
"#;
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
    let script = format!(
        "{}\n{}\n{}",
        r#"
Wait-Process -Id $env:S_PID -ErrorAction SilentlyContinue
try {
"#,
        VERIFY,
        r#"
$backup=$env:S_NEW+'.bak'
[IO.File]::Replace($env:S_NEW,$env:S_TARGET,$backup)
try {
$p=Start-Process -FilePath $env:S_TARGET -PassThru
if($p.WaitForExit(3000)){throw 'Schim exited at startup'}
} catch {
[IO.File]::Replace($backup,$env:S_TARGET,$env:S_NEW)
Remove-Item -LiteralPath $env:S_NEW -ErrorAction SilentlyContinue
throw
}
Remove-Item -LiteralPath $backup -ErrorAction SilentlyContinue
} catch {
$reason=$_.Exception.Message
Remove-Item -LiteralPath $env:S_NEW -ErrorAction SilentlyContinue
(New-Object -ComObject WScript.Shell).Popup("Schim update failed: $reason",0,"Schim",16)
Start-Process -FilePath $env:S_TARGET
}
"#
    );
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

/// Component callers supply the pinned digest from their trusted manifest.
pub fn download_verified(
    url: &str,
    dest: &Path,
    agent: &str,
    total: u64,
    sha256: &str,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    if !download_file_with_progress(url, dest, agent, total, cancel, progress)? {
        return Ok(false);
    }
    verify_download(dest, sha256)?;
    Ok(true)
}
fn verify_download(dest: &Path, expected: &str) -> Result<(), PalError> {
    let mut guard = Partial(dest.to_owned(), true);
    if !schim_core::sha256_file(dest)
        .map_err(fail)?
        .eq_ignore_ascii_case(expected)
    {
        return Err(fail("Checksum mismatch"));
    }
    guard.1 = false;
    Ok(())
}
#[test]
fn failed_verification_removes_partial_file() {
    let path = std::env::temp_dir().join(format!("schim-test-{}.part", std::process::id()));
    fs::File::create_new(&path).unwrap();
    assert!(verify_download(&path, "invalid").is_err());
    assert!(!path.exists());
    assert!(curl("http://example.com", "test", 5).is_err());
}
