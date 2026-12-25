//! Platform-independent background update coordinator.
//!
//! Orchestrates release polling, download progress, SHA-256 verification, and restart handoff
//! off the UI thread. All OS-specific transfer, package mounting, bundle replacement, and
//! relaunch operations live behind [`schim_pal::platform`].

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use schim_core::i18n::{self, Locale};
#[cfg(not(windows))]
use schim_core::sha256_file;
use schim_core::{
    AppVersion, AvailableUpdate, GITHUB_RELEASES_API_URL, PostUpdateRecord, ReleaseCheckResult,
    VersionReleaseNote, collect_release_notes, evaluate_releases, parse_github_releases_json,
    parse_sha256sums,
};
use schim_pal::PalError;
use schim_pal::paths::post_update_record_path;
use schim_pal::platform::{
    current_app_bundle_path, current_bundle_short_version, download_file_with_progress,
    fetch_text_url, is_update_target_writable, schedule_relaunch_app as pal_schedule_relaunch_app,
};

/// Message sent from background update threads back to `SchimApp`.
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    CheckUpToDate {
        silent: bool,
        latest_version: Option<String>,
    },
    CheckAvailable {
        silent: bool,
        update: AvailableUpdate,
    },
    CheckFailed {
        silent: bool,
        message: String,
    },
    DownloadProgress {
        version: String,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Verifying {
        version: String,
    },
    Installing {
        version: String,
    },
    Cancelled {
        update: AvailableUpdate,
    },
    InstalledReadyToRestart {
        version: String,
        app_bundle: PathBuf,
    },
    InstallFailed {
        message: String,
        release_url: Option<String>,
    },
    ReleaseNotes {
        request_id: u64,
        result: Result<Vec<VersionReleaseNote>, String>,
    },
}

/// Loads the persisted post-update record (`last_update.toml`) if present and valid.
pub fn load_post_update_record() -> Option<PostUpdateRecord> {
    load_post_update_record_from(&post_update_record_path())
}

fn load_post_update_record_from(path: &Path) -> Option<PostUpdateRecord> {
    let raw = fs::read_to_string(path).ok()?;
    let record: PostUpdateRecord = toml::from_str(&raw).ok()?;
    record.parsed_range()?;
    Some(record)
}

/// Saves the compact post-update record (version numbers + read flag only) to disk.
pub fn save_post_update_record(record: &PostUpdateRecord) -> Result<(), String> {
    save_post_update_record_to(&post_update_record_path(), record)
}

/// Called immediately after window creation, before the first network request.
pub fn mark_notes_shown(record: &mut PostUpdateRecord, path: &Path) -> Result<(), String> {
    if record.shown {
        return Ok(());
    }
    record.mark_shown();
    save_post_update_record_to(path, record)
}

fn save_post_update_record_to(path: &Path, record: &PostUpdateRecord) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create update state dir: {e}"))?;
    }
    let serialized =
        toml::to_string_pretty(record).map_err(|e| format!("failed to serialize record: {e}"))?;
    fs::write(path, serialized).map_err(|e| format!("failed to write update record: {e}"))
}

fn fetch_notes(
    previous: &AppVersion,
    updated: &AppVersion,
    locale: Locale,
    fetch: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<VersionReleaseNote>, String> {
    let releases = parse_github_releases_json(&fetch()?).map_err(|err| err.to_string())?;
    Ok(collect_release_notes(&releases, previous, updated, locale))
}

/// Spawns a single background thread to fetch GitHub Releases and collect localized release notes
/// for every non-draft version in `(previous, updated]`. Never retries in a loop.
pub fn spawn_fetch_release_notes<F>(
    request_id: u64,
    previous: AppVersion,
    updated: AppVersion,
    locale: Locale,
    on_event: F,
) -> std::io::Result<()>
where
    F: Fn(UpdateEvent) + Send + 'static,
{
    thread::Builder::new()
        .name("schim-release-notes".into())
        .spawn(move || {
            let api_url = std::env::var("SCHIM_UPDATE_API_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| GITHUB_RELEASES_API_URL.to_string());
            let user_agent = format!("Schim/{}", current_runtime_version());
            let result = fetch_notes(&previous, &updated, locale, || {
                fetch_secure_text(&api_url, &user_agent, 25)
            });
            on_event(UpdateEvent::ReleaseNotes { request_id, result });
        })
        .map(|_| ())
}

/// Reads the running application version (preferring OS bundle metadata when packaged,
/// falling back to `CARGO_PKG_VERSION`).
pub fn current_runtime_version() -> AppVersion {
    if let Some(raw) = current_bundle_short_version()
        && let Ok(ver) = AppVersion::parse(&raw)
    {
        return ver;
    }
    AppVersion::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION must be valid SemVer")
}

#[cfg(any(windows, test))]
fn windows_update(rel: &schim_core::ReleaseInfo, arch: &str) -> AvailableUpdate {
    let mut update = AvailableUpdate::from_release(rel, arch);
    let name = format!("Schim-windows-{arch}.exe");
    let asset = rel.assets.iter().find(|a| a.name == name);
    update.dmg_name = asset.map(|a| a.name.clone());
    update.dmg_url = asset.map(|a| a.download_url.clone());
    update.dmg_size = asset.map_or(0, |a| a.size);
    update.asset_digest_sha256 = asset.and_then(|a| a.digest_sha256.clone());
    update
}

/// Spawns a background thread that checks GitHub Releases for a newer version.
pub fn spawn_check<F>(
    include_prereleases: bool,
    silent: bool,
    initial_delay: Option<Duration>,
    on_event: F,
) -> std::io::Result<()>
where
    F: Fn(UpdateEvent) + Send + 'static,
{
    thread::Builder::new()
        .name("schim-update-check".into())
        .spawn(move || {
            if let Some(delay) = initial_delay {
                thread::sleep(delay);
            }
            let current = current_runtime_version();
            let api_url = std::env::var("SCHIM_UPDATE_API_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| GITHUB_RELEASES_API_URL.to_string());

            tracing::info!(
                current = %current,
                include_prereleases,
                silent,
                "checking for Schim updates"
            );

            let user_agent = format!("Schim/{current}");
            let body = match fetch_secure_text(&api_url, &user_agent, 25) {
                Ok(text) => text,
                Err(err) => {
                    tracing::warn!(error = %err, silent, "update check request failed");
                    on_event(UpdateEvent::CheckFailed {
                        silent,
                        message: err,
                    });
                    return;
                }
            };

            let releases = match parse_github_releases_json(&body) {
                Ok(list) => list,
                Err(err) => {
                    tracing::warn!(error = %err, silent, "failed to parse releases JSON");
                    on_event(UpdateEvent::CheckFailed {
                        silent,
                        message: err.to_string(),
                    });
                    return;
                }
            };

            match evaluate_releases(&releases, &current, include_prereleases) {
                ReleaseCheckResult::UpdateAvailable(rel) => {
                    #[cfg(windows)]
                    let update = windows_update(rel, std::env::consts::ARCH);
                    #[cfg(not(windows))]
                    let update = AvailableUpdate::from_release(rel, std::env::consts::ARCH);
                    tracing::info!(
                        latest = %update.version,
                        dmg = ?update.dmg_name,
                        "new Schim version available"
                    );
                    on_event(UpdateEvent::CheckAvailable { silent, update });
                }
                ReleaseCheckResult::UpToDate { latest } => {
                    let latest_version = latest.map(|r| r.version.to_string());
                    tracing::info!(?latest_version, "Schim is up to date");
                    on_event(UpdateEvent::CheckUpToDate {
                        silent,
                        latest_version,
                    });
                }
            }
        })
        .map(|_| ())
}

/// Spawns a background thread that downloads the package, verifies SHA-256, delegates OS-level
/// bundle replacement to `schim-pal`, and notifies the main loop when ready to restart.
pub fn spawn_install<F>(
    update: AvailableUpdate,
    cancel: Arc<AtomicBool>,
    on_event: F,
) -> std::io::Result<()>
where
    F: Fn(UpdateEvent) + Send + 'static,
{
    thread::Builder::new()
        .name("schim-update-install".into())
        .spawn(move || {
            let release_url = Some(update.html_url.clone());
            match run_install(&update, &cancel, &on_event) {
                Ok(InstallOutcome::Cancelled) => {
                    tracing::info!(version = %update.version, "update download cancelled by user");
                    on_event(UpdateEvent::Cancelled { update });
                }
                Ok(InstallOutcome::Installed(app_bundle)) => {
                    tracing::info!(
                        version = %update.version,
                        app = %app_bundle.display(),
                        "update installed; ready to restart"
                    );
                    on_event(UpdateEvent::InstalledReadyToRestart {
                        version: update.version,
                        app_bundle,
                    });
                }
                Err(message) => {
                    tracing::error!(version = %update.version, error = %message, "update installation failed");
                    on_event(UpdateEvent::InstallFailed {
                        message,
                        release_url,
                    });
                }
            }
        })
        .map(|_| ())
}

/// Schedules relaunching `app_bundle` after the current process exits.
pub fn schedule_relaunch_app(app_bundle: &Path) -> Result<(), String> {
    pal_schedule_relaunch_app(app_bundle).map_err(pal_err_message)
}

enum InstallOutcome {
    Installed(PathBuf),
    Cancelled,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_install<F>(
    update: &AvailableUpdate,
    cancel: &AtomicBool,
    on_event: &F,
) -> Result<InstallOutcome, String>
where
    F: Fn(UpdateEvent),
{
    let t = i18n::t();

    let Some(target_app) = current_app_bundle_path() else {
        #[cfg(windows)]
        return Err(std::io::Error::last_os_error().to_string());
        #[cfg(not(windows))]
        return Err(t.update_err_not_app_bundle.to_string());
    };
    if !is_update_target_writable(&target_app) {
        return Err(t.update_err_no_write_perm.to_string());
    }

    let (Some(dmg_name), Some(dmg_url)) = (&update.dmg_name, &update.dmg_url) else {
        #[cfg(windows)]
        let asset = format!("Schim-windows-{}.exe", std::env::consts::ARCH);
        #[cfg(windows)]
        return Err(match i18n::locale() {
            Locale::ZhHans => format!("未找到 {asset}"),
            Locale::En => format!("Missing {asset}"),
        });
        #[cfg(not(windows))]
        return Err(t.update_err_no_dmg.to_string());
    };
    validate_download_url(dmg_url)?;

    let work_dir = create_unique_work_dir()?;
    let _work_guard = TempDirGuard(work_dir.clone());
    let tmp_dmg = work_dir.join(dmg_name);

    // Capture the running version BEFORE replacing the `.app` bundle on disk.
    let previous_version = current_runtime_version();

    // 1. Download package with periodic progress reporting and cancellation.
    let user_agent = format!("Schim/{previous_version}");
    on_event(UpdateEvent::DownloadProgress {
        version: update.version.clone(),
        downloaded_bytes: 0,
        total_bytes: update.dmg_size,
    });
    let completed = download_file_with_progress(
        dmg_url,
        &tmp_dmg,
        &user_agent,
        update.dmg_size,
        cancel,
        &|downloaded, total| {
            on_event(UpdateEvent::DownloadProgress {
                version: update.version.clone(),
                downloaded_bytes: downloaded,
                total_bytes: total,
            });
        },
    )
    .map_err(pal_err_message)?;
    if !completed || cancel.load(Ordering::Relaxed) {
        return Ok(InstallOutcome::Cancelled);
    }

    // 2. Verify SHA-256 checksum (prefer SHA256SUMS.txt, fallback to GitHub asset digest).
    on_event(UpdateEvent::Verifying {
        version: update.version.clone(),
    });
    let expected_sha = resolve_expected_sha256(update, dmg_name, &user_agent)?;
    #[cfg(windows)]
    let actual_sha = schim_pal::windows::verify_download(&tmp_dmg, &expected_sha)
        .map_err(|_| t.update_err_checksum_mismatch.to_string())?;
    #[cfg(not(windows))]
    {
        let actual_sha =
            sha256_file(&tmp_dmg).map_err(|e| format!("failed to read downloaded DMG: {e}"))?;
        if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
            tracing::error!(
                expected = %expected_sha,
                actual = %actual_sha,
                "SHA-256 mismatch for downloaded DMG"
            );
            return Err(t.update_err_checksum_mismatch.to_string());
        }
        tracing::info!(sha256 = %actual_sha, "verified downloaded DMG SHA-256");
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(InstallOutcome::Cancelled);
    }

    // 3. Delegate OS-specific package mount, signature verification, and atomic swap to PAL.
    on_event(UpdateEvent::Installing {
        version: update.version.clone(),
    });
    #[cfg(windows)]
    schim_pal::windows::update::stage_executable(&tmp_dmg, &target_app, &actual_sha)
        .map_err(pal_err_message)?;
    #[cfg(not(windows))]
    schim_pal::platform::install_dmg_into_app_bundle(&tmp_dmg, &work_dir, &target_app)
        .map_err(pal_err_message)?;

    // Record the old -> new version range so the relaunched build shows What's New once.
    if let Ok(target_ver) = AppVersion::parse(&update.version) {
        let record = PostUpdateRecord::new_pending(&previous_version, &target_ver);
        if let Err(err) = save_post_update_record(&record) {
            tracing::warn!(error = %err, "failed to write post-update record");
        }
    }

    Ok(InstallOutcome::Installed(target_app))
}

fn resolve_expected_sha256(
    update: &AvailableUpdate,
    dmg_name: &str,
    user_agent: &str,
) -> Result<String, String> {
    if let Some(sums_url) = &update.sha256sums_url {
        validate_download_url(sums_url)?;
        match fetch_secure_text(sums_url, user_agent, 25) {
            Ok(text) => {
                if let Some(hash) = parse_sha256sums(&text, dmg_name) {
                    return Ok(hash);
                }
                tracing::warn!(dmg_name, "SHA256SUMS.txt did not contain entry for DMG");
            }
            Err(err) => {
                if update.asset_digest_sha256.is_none() {
                    return Err(err);
                }
                tracing::warn!(error = %err, "failed to download SHA256SUMS.txt");
            }
        }
    }
    if let Some(digest) = &update.asset_digest_sha256 {
        return Ok(digest.clone());
    }
    Err(i18n::t().update_err_no_checksum.to_string())
}

fn fetch_secure_text(url: &str, user_agent: &str, max_secs: u32) -> Result<String, String> {
    validate_download_url(url)?;
    fetch_text_url(url, user_agent, max_secs).map_err(pal_err_message)
}

fn validate_download_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    // Allow local loopback override only when `SCHIM_UPDATE_API_URL` is explicitly set for testing.
    if std::env::var_os("SCHIM_UPDATE_API_URL").is_some()
        && (url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost"))
    {
        return Ok(());
    }
    Err(format!("refusing insecure download URL: {url}"))
}

fn pal_err_message(err: PalError) -> String {
    match err {
        PalError::UpdateFailed(msg) => msg,
        other => other.to_string(),
    }
}

fn create_unique_work_dir() -> Result<PathBuf, String> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("schim-update-{pid}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create temp update dir: {e}"))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_asset_requires_matching_architecture() {
        let releases=parse_github_releases_json(r#"[{"tag_name":"v1.2.3","html_url":"https://example.com","assets":[{"name":"Schim.dmg","browser_download_url":"https://example.com/mac"},{"name":"Schim-windows-x86_64.exe","browser_download_url":"https://example.com/win"}]}]"#).unwrap();
        assert_eq!(
            windows_update(&releases[0], "x86_64").dmg_url.as_deref(),
            Some("https://example.com/win")
        );
        assert!(windows_update(&releases[0], "aarch64").dmg_url.is_none());
    }

    #[test]
    fn rejects_plain_http_download_urls_by_default() {
        assert!(validate_download_url("https://github.com/JeanAulis/Schim/releases").is_ok());
        assert!(validate_download_url("http://example.com/Schim.dmg").is_err());
    }

    #[test]
    fn reopening_notes_fetches_edited_body_in_current_language() {
        let prev = AppVersion::parse("0.5.3-rc.2").unwrap();
        let target = AppVersion::parse("0.5.3-rc.3").unwrap();
        let mut replies = [
            r#"[{"tag_name":"v0.5.3-rc.3","body":"old"}]"#,
            r###"[{"tag_name":"v0.5.3-rc.3","body":"## 中文\r\n修复\r\n## English\r\nFixed"}]"###,
        ]
        .into_iter();
        let mut open = || {
            fetch_notes(&prev, &target, Locale::ZhHans, || {
                replies.next().map(String::from).ok_or("offline".into())
            })
        };
        assert_eq!(open().unwrap()[0].notes, "old");
        assert_eq!(open().unwrap()[0].notes, "修复");
        assert_eq!(open().unwrap_err(), "offline");
    }

    #[test]
    fn post_update_record_file_roundtrip_and_read_flag() {
        let dir = std::env::temp_dir().join(format!(
            "schim-post-update-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("last_update.toml");

        let prev = AppVersion::parse("0.5.1").unwrap();
        let target = AppVersion::parse("0.5.3-rc.1").unwrap();
        let record = PostUpdateRecord::new_pending(&prev, &target);
        save_post_update_record_to(&path, &record).unwrap();

        let mut loaded = load_post_update_record_from(&path).expect("should load pending record");
        assert!(loaded.should_auto_show(&target));
        assert!(!loaded.shown);

        mark_notes_shown(&mut loaded, &path).unwrap();
        assert!(!loaded.should_auto_show(&target));
        // Restart without closing the window first.
        let loaded_after = load_post_update_record_from(&path).expect("should load read record");
        assert!(loaded_after.shown);
        assert!(!loaded_after.should_auto_show(&target));
        assert!(loaded_after.parsed_range().is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
