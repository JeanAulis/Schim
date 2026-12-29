//! Native macOS updater platform operations: `.app` bundle inspection,
//! `hdiutil` DMG mounting, `codesign` verification, atomic `ditto` + `rename` swap, and relaunch.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use schim_core::i18n;

use crate::PalError;

/// Returns the `.app` bundle path when running from `<dir>/Schim.app/Contents/MacOS/<bin>`.
pub fn current_app_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    bundle_path_from_exe(&exe)
}

/// Reads `CFBundleShortVersionString` from the running `.app/Contents/Info.plist`, if bundled.
pub fn current_bundle_short_version() -> Option<String> {
    let bundle = current_app_bundle_path()?;
    let plist_path = bundle.join("Contents").join("Info.plist");
    let xml = fs::read_to_string(plist_path).ok()?;
    parse_plist_short_version(&xml)
}

/// Checks whether the parent directory of `app_bundle` is writable by the current user.
pub fn is_update_target_writable(app_bundle: &Path) -> bool {
    let Some(parent) = app_bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".schim-write-probe-{}", unique_stamp()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Mounts `dmg_path`, verifies the contained `Schim.app` bundle signature, stages a copy
/// alongside `target_app`, and atomically swaps it into place (rolling back on failure).
pub fn install_dmg_into_app_bundle(
    dmg_path: &Path,
    work_dir: &Path,
    target_app: &Path,
) -> Result<(), PalError> {
    let Some(target_parent) = target_app.parent() else {
        return Err(PalError::UpdateFailed(
            i18n::t().update_err_no_write_perm.to_string(),
        ));
    };

    let mount_point = work_dir.join("mnt");
    fs::create_dir_all(&mount_point)
        .map_err(|e| PalError::UpdateFailed(format!("failed to create DMG mount point: {e}")))?;

    let attach = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-quiet", "-mountpoint"])
        .arg(&mount_point)
        .arg(dmg_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| PalError::UpdateFailed(format!("failed to run hdiutil attach: {e}")))?;
    if !attach.status.success() {
        let stderr = String::from_utf8_lossy(&attach.stderr).trim().to_string();
        return Err(PalError::UpdateFailed(format!(
            "hdiutil attach failed: {stderr}"
        )));
    }
    let _mount_guard = MountGuard(mount_point.clone());

    let src_app = find_app_bundle_in_dir(&mount_point).ok_or_else(|| {
        PalError::UpdateFailed("Schim.app not found inside the downloaded DMG".into())
    })?;
    let expected_bin = src_app.join("Contents").join("MacOS").join("schim-app");
    if !expected_bin.is_file() {
        return Err(PalError::UpdateFailed(
            "downloaded app bundle is missing Contents/MacOS/schim-app".into(),
        ));
    }

    let verify_sig = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(&src_app)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| PalError::UpdateFailed(format!("failed to run codesign: {e}")))?;
    if !verify_sig.status.success() {
        let stderr = String::from_utf8_lossy(&verify_sig.stderr)
            .trim()
            .to_string();
        tracing::error!(stderr = %stderr, "codesign verification failed for downloaded app");
        return Err(PalError::UpdateFailed(
            i18n::t().update_err_codesign.to_string(),
        ));
    }

    // Stage into the same parent directory as `target_app` so `fs::rename` is atomic.
    let stamp = unique_stamp();
    let staged_app = target_parent.join(format!(".Schim.app.new.{stamp}"));
    let backup_app = target_parent.join(format!(".Schim.app.old.{stamp}"));

    let ditto = Command::new("/usr/bin/ditto")
        .arg(&src_app)
        .arg(&staged_app)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| PalError::UpdateFailed(format!("failed to copy updated app bundle: {e}")))?;
    if !ditto.status.success() {
        let _ = fs::remove_dir_all(&staged_app);
        let stderr = String::from_utf8_lossy(&ditto.stderr).trim().to_string();
        return Err(PalError::UpdateFailed(format!("ditto failed: {stderr}")));
    }

    // Best-effort clear quarantine xattr on the staged copy so relaunch isn't blocked.
    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&staged_app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    if let Err(err) = atomic_replace_app_bundle(&staged_app, target_app, &backup_app) {
        let _ = fs::remove_dir_all(&staged_app);
        return Err(err);
    }

    // Best-effort cleanup of the old backup bundle after the swap succeeded.
    let _ = fs::remove_dir_all(&backup_app);
    Ok(())
}

/// Launches a detached helper that waits for the current PID to exit and then opens `app_bundle`.
pub fn schedule_relaunch_app(app_bundle: &Path) -> Result<(), PalError> {
    let pid = std::process::id().to_string();
    let script = r#"pid="$1"; app="$2"; i=0; while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 100 ]; do sleep 0.05; i=$((i+1)); done; open -n "$app""#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("schim-relaunch")
        .arg(&pid)
        .arg(app_bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| PalError::UpdateFailed(format!("failed to launch relaunch helper: {e}")))?;
    Ok(())
}

struct MountGuard(PathBuf);

impl Drop for MountGuard {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn bundle_path_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let ext = app_dir.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("app") {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

/// Extracts `<key>CFBundleShortVersionString</key><string>...</string>` from an XML `Info.plist`.
fn parse_plist_short_version(xml: &str) -> Option<String> {
    let key = "<key>CFBundleShortVersionString</key>";
    let idx = xml.find(key)?;
    let after_key = &xml[idx + key.len()..];
    let str_open = after_key.find("<string>")?;
    let rest = &after_key[str_open + "<string>".len()..];
    let str_close = rest.find("</string>")?;
    let val = rest[..str_close].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn find_app_bundle_in_dir(dir: &Path) -> Option<PathBuf> {
    let preferred = dir.join("Schim.app");
    if preferred.is_dir() {
        return Some(preferred);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(path);
        }
    }
    None
}

fn unique_stamp() -> String {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{pid}-{nanos}")
}

/// Atomically swaps `staged_app` into `target_app`, rolling back from `backup_app` if step 2 fails.
fn atomic_replace_app_bundle(
    staged_app: &Path,
    target_app: &Path,
    backup_app: &Path,
) -> Result<(), PalError> {
    if target_app.exists() {
        fs::rename(target_app, backup_app).map_err(|e| {
            PalError::UpdateFailed(format!("failed to back up existing app bundle: {e}"))
        })?;
    }
    if let Err(err) = fs::rename(staged_app, target_app) {
        if backup_app.exists() {
            let _ = fs::rename(backup_app, target_app);
        }
        return Err(PalError::UpdateFailed(format!(
            "failed to replace app bundle: {err}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn detects_app_bundle_from_executable_path() {
        let bundled = Path::new("/Applications/Schim.app/Contents/MacOS/schim-app");
        assert_eq!(
            bundle_path_from_exe(bundled),
            Some(PathBuf::from("/Applications/Schim.app"))
        );
        let cargo_bin = Path::new("/Users/dev/Schim/target/release/schim-app");
        assert_eq!(bundle_path_from_exe(cargo_bin), None);
    }

    #[test]
    fn parses_cf_bundle_short_version_from_plist() {
        for (short, bundle) in [
            ("0.4.0-pre", "0.4.0"),
            ("1.0.0-alpha.1", "1.0.0"),
            ("2.0.0-canary.20261225", "2.0.0"),
            ("0.6.0", "0.6.0"),
        ] {
            let plist = format!(
                r#"
                <dict>
                  <key>CFBundleName</key><string>Schim</string>
                  <key>CFBundleShortVersionString</key><string>{short}</string>
                  <key>CFBundleVersion</key><string>{bundle}</string>
                </dict>
                "#
            );
            assert_eq!(parse_plist_short_version(&plist).as_deref(), Some(short));
        }
    }

    #[test]
    fn atomic_replace_swaps_and_rolls_back_on_error() {
        let root = std::env::temp_dir().join(format!("schim-pal-update-test-{}", unique_stamp()));
        fs::create_dir_all(&root).unwrap();
        let _guard = TempDirGuard(root.clone());

        let target = root.join("Schim.app");
        let staged = root.join(".Schim.app.new");
        let backup = root.join(".Schim.app.old");

        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("ver.txt"), "old").unwrap();
        fs::create_dir_all(&staged).unwrap();
        fs::write(staged.join("ver.txt"), "new").unwrap();

        atomic_replace_app_bundle(&staged, &target, &backup).unwrap();
        assert_eq!(fs::read_to_string(target.join("ver.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(backup.join("ver.txt")).unwrap(), "old");

        let backup2 = root.join(".Schim.app.old2");
        let missing_staged = root.join(".Schim.app.missing");
        assert!(atomic_replace_app_bundle(&missing_staged, &target, &backup2).is_err());
        assert_eq!(fs::read_to_string(target.join("ver.txt")).unwrap(), "new");
        assert!(!backup2.exists());
    }
}
