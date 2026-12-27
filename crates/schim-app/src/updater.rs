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
#[cfg(any(windows, test))]
use schim_core::{GITHUB_RELEASES_PAGE_URL, ManualDownload};
use schim_pal::PalError;
use schim_pal::paths::post_update_record_path;
use schim_pal::platform::{
    current_app_bundle_path, current_bundle_short_version, download_file_with_progress,
    fetch_text_url, is_update_target_writable,
    network::{self, Purpose},
    schedule_relaunch_app as pal_schedule_relaunch_app,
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

fn parse_release_response(
    body: &str,
    kind: Purpose,
    locale: Locale,
) -> Result<Vec<schim_core::ReleaseInfo>, String> {
    parse_github_releases_json(body).map_err(|_| {
        tracing::warn!(?kind, stage = "parse", "invalid release response");
        locale.strings().update_err_response.into()
    })
}

fn fetch_notes(
    previous: &AppVersion,
    updated: &AppVersion,
    locale: Locale,
    fetch: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<VersionReleaseNote>, String> {
    let releases = parse_release_response(&fetch()?, Purpose::Notes, locale)?;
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
                fetch_secure_text(Purpose::Notes, &api_url, &user_agent, 25)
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
    let mapped_arch = match arch {
        "x86_64" => Some("x64"),
        "aarch64" => Some("arm64"),
        _ => None,
    };
    let version = rel.version.to_string();
    let setup_name = mapped_arch.map(|a| format!("Schim-{version}-windows-{a}-setup.exe"));
    let zip_name = mapped_arch.map(|a| format!("Schim-{version}-windows-{a}.zip"));
    let setup = setup_name
        .as_deref()
        .is_some_and(|name| rel.assets.iter().any(|a| a.name == name));
    let zip = zip_name
        .as_deref()
        .is_some_and(|name| rel.assets.iter().any(|a| a.name == name));
    let sums = rel.assets.iter().any(|a| a.name == "SHA256SUMS.txt");
    update.dmg_name = None;
    update.dmg_url = None;
    update.dmg_size = 0;
    update.sha256sums_url = None;
    update.asset_digest_sha256 = None;
    let canonical_tag = format!("v{version}");
    update.html_url = if rel.tag_name == canonical_tag {
        format!("{GITHUB_RELEASES_PAGE_URL}/tag/{canonical_tag}")
    } else {
        GITHUB_RELEASES_PAGE_URL.to_string()
    };
    update.manual = Some(ManualDownload {
        arch: mapped_arch,
        setup,
        zip,
        sums,
    });
    update
}

/// Windows unsigned builds always update manually; other platforms retain macOS auto-install.
pub(crate) fn can_auto_install(update: &AvailableUpdate) -> bool {
    !cfg!(windows) && update.has_downloadable_dmg()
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
            let body = match fetch_secure_text(Purpose::Update, &api_url, &user_agent, 25) {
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

            let releases = match parse_release_response(&body, Purpose::Update, i18n::locale()) {
                Ok(list) => list,
                Err(message) => {
                    on_event(UpdateEvent::CheckFailed { silent, message });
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
    if !can_auto_install(update) {
        return Err(if cfg!(windows) || update.manual.is_some() {
            i18n::t().update_err_manual_only.to_string()
        } else {
            i18n::t().update_err_no_dmg.to_string()
        });
    }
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
        Purpose::Package,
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
    let actual_sha = schim_pal::platform::verify_download(&tmp_dmg, &expected_sha)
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
    schim_pal::platform::stage_executable(&tmp_dmg, &target_app, &actual_sha)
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
        match fetch_secure_text(Purpose::Checksum, sums_url, user_agent, 25) {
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

fn fetch_secure_text(
    kind: Purpose,
    url: &str,
    user_agent: &str,
    max_secs: u32,
) -> Result<String, String> {
    validate_download_url(url)?;
    fetch_text_url(kind, url, user_agent, max_secs).map_err(pal_err_message)
}

fn validate_download_url(url: &str) -> Result<(), String> {
    // Allow only an exact loopback authority for the local test override.
    if network::secure_url(url, std::env::var_os("SCHIM_UPDATE_API_URL").is_some()) {
        return Ok(());
    }
    Err("refusing insecure download URL".into())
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
    use std::cell::Cell;

    fn release(
        tag: &str,
        version: &str,
        html_url: &str,
        assets: &[&str],
    ) -> schim_core::ReleaseInfo {
        let parsed = AppVersion::parse(version).unwrap();
        schim_core::ReleaseInfo {
            tag_name: tag.into(),
            version: parsed.clone(),
            name: "Schim".into(),
            html_url: html_url.into(),
            body: String::new(),
            published_at: String::new(),
            draft: false,
            prerelease: parsed.is_prerelease(),
            assets: assets
                .iter()
                .enumerate()
                .map(|(i, name)| schim_core::ReleaseAsset {
                    name: (*name).into(),
                    download_url: format!("https://example.com/{name}?i={i}"),
                    size: 100,
                    digest_sha256: Some("0".repeat(64)),
                })
                .collect(),
        }
    }

    #[test]
    fn windows_update_maps_architectures_and_precise_assets() {
        let assets = [
            "Schim-1.2.3-windows-x64-setup.exe",
            "Schim-1.2.3-windows-x64.zip",
            "Schim-1.2.3-windows-arm64-setup.exe",
            "Schim-1.2.3-windows-arm64.zip",
            "SHA256SUMS.txt",
        ];
        let rel = release("v1.2.3", "1.2.3", "https://evil.example/release", &assets);
        let x64 = windows_update(&rel, "x86_64");
        assert_eq!(
            x64.manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: true,
                sums: true,
            })
        );
        assert_eq!(x64.version, "1.2.3");
        assert_eq!(x64.tag_name, "v1.2.3");
        assert_eq!(
            x64.html_url,
            format!("{GITHUB_RELEASES_PAGE_URL}/tag/v1.2.3")
        );
        assert!(!x64.prerelease);
        assert_eq!(x64.dmg_name, None);
        assert_eq!(x64.dmg_url, None);
        assert_eq!(x64.dmg_size, 0);
        assert_eq!(x64.sha256sums_url, None);
        assert_eq!(x64.asset_digest_sha256, None);
        assert!(!x64.has_downloadable_dmg());
        assert!(!can_auto_install(&x64));

        let arm64 = windows_update(&rel, "aarch64");
        assert_eq!(
            arm64.manual,
            Some(ManualDownload {
                arch: Some("arm64"),
                setup: true,
                zip: true,
                sums: true,
            })
        );

        let prerelease = release(
            "v1.0.0-alpha.1",
            "1.0.0-alpha.1",
            "https://evil.example/pre",
            &[
                "Schim-1.0.0-alpha.1-windows-x64-setup.exe",
                "Schim-1.0.0-alpha.1-windows-arm64.zip",
                "SHA256SUMS.txt",
            ],
        );
        let pre_x64 = windows_update(&prerelease, "x86_64");
        assert!(pre_x64.prerelease);
        assert_eq!(
            pre_x64.manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: false,
                sums: true,
            })
        );
        assert_eq!(
            pre_x64.html_url,
            format!("{GITHUB_RELEASES_PAGE_URL}/tag/v1.0.0-alpha.1")
        );
        let pre_arm64 = windows_update(&prerelease, "aarch64");
        assert_eq!(
            pre_arm64.manual,
            Some(ManualDownload {
                arch: Some("arm64"),
                setup: false,
                zip: true,
                sums: true,
            })
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn macos_update_keeps_auto_install_path() {
        let rel = release(
            "v1.2.3",
            "1.2.3",
            "https://example.com/release",
            &["Schim-1.2.3-macos-universal.dmg", "SHA256SUMS.txt"],
        );
        let update = AvailableUpdate::from_release(&rel, std::env::consts::ARCH);
        assert!(update.manual.is_none());
        assert!(update.has_downloadable_dmg());
        assert!(can_auto_install(&update));
    }

    #[test]
    fn windows_update_ignores_dmg_and_legacy_bare_exe() {
        let rel = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &[
                "Schim-1.2.3-macos-universal.dmg",
                "Schim-windows-x86_64.exe",
            ],
        );
        let update = windows_update(&rel, "x86_64");
        assert_eq!(
            update.manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: false,
                zip: false,
                sums: false,
            })
        );
        assert_eq!(update.dmg_name, None);
        assert_eq!(update.dmg_url, None);
        assert_eq!(update.dmg_size, 0);
        assert_eq!(update.sha256sums_url, None);
        assert_eq!(update.asset_digest_sha256, None);
        assert!(!update.has_downloadable_dmg());
        assert!(!can_auto_install(&update));
    }

    #[test]
    fn windows_update_reports_partial_assets_missing_sums_unknown_arch_and_version_mismatch() {
        let base = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &["Schim-1.2.3-windows-x64.zip", "SHA256SUMS.txt"],
        );
        assert_eq!(
            windows_update(&base, "x86_64").manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: false,
                zip: true,
                sums: true,
            })
        );

        let setup_only = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &["Schim-1.2.3-windows-x64-setup.exe"],
        );
        assert_eq!(
            windows_update(&setup_only, "x86_64").manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: false,
                sums: false,
            })
        );

        let no_sums = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &[
                "Schim-1.2.3-windows-x64-setup.exe",
                "Schim-1.2.3-windows-x64.zip",
            ],
        );
        assert_eq!(
            windows_update(&no_sums, "x86_64").manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: true,
                sums: false,
            })
        );

        let unknown = windows_update(&base, "riscv64");
        assert_eq!(
            unknown.manual,
            Some(ManualDownload {
                arch: None,
                setup: false,
                zip: false,
                sums: true,
            })
        );

        let mismatched = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &[
                "Schim-1.2.4-windows-x64-setup.exe",
                "Schim-1.2.4-windows-x64.zip",
                "SHA256SUMS.txt",
            ],
        );
        assert_eq!(
            windows_update(&mismatched, "x86_64").manual,
            Some(ManualDownload {
                arch: Some("x64"),
                setup: false,
                zip: false,
                sums: true,
            })
        );
    }

    #[test]
    fn windows_update_sanitizes_release_urls() {
        let canonical = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/redirect?url=https://bad.example",
            &[],
        );
        assert_eq!(
            windows_update(&canonical, "x86_64").html_url,
            format!("{GITHUB_RELEASES_PAGE_URL}/tag/v1.2.3")
        );
        for tag in ["1.2.3", "V1.2.3", "v1.2.3?redirect=https://evil.example"] {
            let rel = release(tag, "1.2.3", "javascript:alert(1)", &[]);
            assert_eq!(
                windows_update(&rel, "x86_64").html_url,
                GITHUB_RELEASES_PAGE_URL,
                "tag {tag:?} must not produce an untrusted URL"
            );
        }
    }

    #[test]
    fn windows_manual_update_blocks_auto_install_without_side_effects() {
        let rel = release(
            "v1.2.3",
            "1.2.3",
            "https://evil.example/release",
            &[
                "Schim-1.2.3-windows-x64-setup.exe",
                "Schim-1.2.3-windows-x64.zip",
                "SHA256SUMS.txt",
            ],
        );
        let update = windows_update(&rel, "x86_64");
        assert!(!can_auto_install(&update));
        assert!(!update.has_downloadable_dmg());

        let temp = std::env::temp_dir();
        let prefix = format!("schim-update-{}-", std::process::id());
        let work_dirs = || -> usize {
            fs::read_dir(&temp)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(prefix.as_str())
                })
                .count()
        };
        let before_dirs = work_dirs();
        let record_path = post_update_record_path();
        let before_record = fs::read(&record_path).ok();
        let events = Cell::new(0usize);
        let err = match run_install(&update, &AtomicBool::new(false), &|_| {
            events.set(events.get() + 1);
        }) {
            Ok(_) => panic!("manual Windows update must never auto-install"),
            Err(err) => err,
        };
        assert_eq!(err, i18n::t().update_err_manual_only);
        assert_eq!(events.get(), 0);
        assert_eq!(work_dirs(), before_dirs);
        assert_eq!(fs::read(&record_path).ok(), before_record);
    }

    #[test]
    fn rejects_plain_http_download_urls_by_default() {
        assert!(validate_download_url("https://github.com/JeanAulis/Schim/releases").is_ok());
        assert!(validate_download_url("http://example.com/Schim.dmg").is_err());
    }

    #[test]
    fn untrusted_release_errors_never_reach_the_ui_or_diagnostic_message() {
        for body in [
            r#"{"message":"reflected-body-sentinel"}"#,
            r#"["reflected-body-sentinel"#,
        ] {
            let error = parse_github_releases_json(body).unwrap_err();
            assert!(!format!("{error:?}").contains("reflected-body-sentinel"));
            for kind in [Purpose::Update, Purpose::Notes] {
                for locale in Locale::ALL {
                    assert_eq!(
                        parse_release_response(body, kind, locale).unwrap_err(),
                        locale.strings().update_err_response
                    );
                }
            }
        }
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
