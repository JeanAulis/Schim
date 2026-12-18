//! Background screenshot auto-save writer, safe fallback, and throttled expiry cleanup.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use schim_core::{
    AutoSaveCaptureKind, AutoSaveCleanupMode, AutoSaveCleanupScope, AutoSaveRetention,
    PhysicalRect, RgbaFrame, ScreenshotExportOptions, allocate_unique_auto_save_file,
    compact_stamp_from_local, execute_cleanup, paths_refer_to_same_dir, write_screenshot_bytes,
};
use schim_pal::paths::default_auto_save_dir;
use schim_pal::platform::local_timestamp_now;
use schim_render::encode_screenshot_to_writer;

use crate::config::AutoSaveConfig;

/// Minimum interval between automatic post-save cleanup scans to avoid scanning the directory
/// on every rapid screenshot.
pub const AUTO_CLEANUP_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// Source payload passed to the background auto-save writer.
///
/// Ownership is moved straight into the writer thread and dropped immediately after flushing,
/// so no extra full-image buffer is retained in memory.
pub enum AutoSavePayload {
    /// Already-composited RGBA frame (from clipboard copy or annotated pin handoff).
    Frame(RgbaFrame),
    /// Shared capture frame + crop rectangle (for zero-latency unannotated pin handoff).
    FrameCrop {
        frame: Arc<RgbaFrame>,
        crop: PhysicalRect,
    },
    /// Already-encoded PNG/JPEG bytes reused from a manual save or scroll copy.
    EncodedBytes(Vec<u8>),
    /// Copy of an already-written file (e.g. long screenshot manual save to a separate folder).
    CopyExistingFile(PathBuf),
}

/// Request produced by a capture, pin, or scroll session when auto-save is enabled.
pub struct AutoSaveJob {
    pub kind: AutoSaveCaptureKind,
    pub payload: AutoSavePayload,
    /// When present, skip writing if `auto_save.directory` refers to the same directory.
    pub manual_save_dir: Option<PathBuf>,
    pub export: ScreenshotExportOptions,
}

/// Event sent back to the main thread after a background auto-save or startup cleanup finishes.
#[derive(Debug)]
pub enum AutoSaveEvent {
    Saved {
        path: PathBuf,
        cleaned_files: usize,
    },
    SavedToFallback {
        configured_dir: PathBuf,
        fallback_path: PathBuf,
        reason: String,
    },
    Failed {
        configured_dir: PathBuf,
        reason: String,
    },
    StartupCleanupDone {
        deleted_files: usize,
        freed_bytes: u64,
        failed_files: usize,
    },
}

/// Writes a manual screenshot atomically to `save_dir/filename` and builds the companion
/// `AutoSaveJob` when `auto_save_enabled` is true.
///
/// Only passes `manual_save_dir: Some(save_dir)` when the manual write actually succeeded so a
/// failed manual save never causes same-directory deduplication to skip auto-saving (or fallback).
pub fn save_manual_and_build_auto_save_job(
    save_dir: &Path,
    filename: &str,
    bytes: Vec<u8>,
    auto_save_enabled: bool,
    kind: AutoSaveCaptureKind,
    export: ScreenshotExportOptions,
) -> (io::Result<PathBuf>, Option<AutoSaveJob>) {
    let out_path = save_dir.join(filename);
    let write_res = write_screenshot_bytes(&out_path, &bytes).map(|()| out_path);
    let job = if auto_save_enabled {
        Some(AutoSaveJob {
            kind,
            payload: AutoSavePayload::EncodedBytes(bytes),
            manual_save_dir: if write_res.is_ok() {
                Some(save_dir.to_path_buf())
            } else {
                None
            },
            export,
        })
    } else {
        None
    };
    (write_res, job)
}

/// Writes `payload` to a unique auto-save file in `config.directory`, falling back safely to
/// `fallback_dir` if the configured directory is unavailable or unwritable.
pub fn write_auto_save_sync(
    config: &AutoSaveConfig,
    fallback_dir: &Path,
    job: AutoSaveJob,
    run_cleanup: bool,
) -> Option<AutoSaveEvent> {
    if !config.enabled {
        return None;
    }
    if let Some(manual_dir) = &job.manual_save_dir
        && paths_refer_to_same_dir(manual_dir, &config.directory)
    {
        return None;
    }

    let now = SystemTime::now();
    let stamp = compact_stamp_from_local(&local_timestamp_now(), now);
    let primary_res = write_payload_into_dir(
        &config.directory,
        job.kind,
        &stamp,
        job.export,
        &job.payload,
    );
    match primary_res {
        Ok(path) => {
            let cleaned_files = if run_cleanup
                && config.cleanup_mode == AutoSaveCleanupMode::Auto
                && config.retention != AutoSaveRetention::Forever
            {
                execute_cleanup(
                    &config.directory,
                    AutoSaveCleanupScope::Expired(config.retention),
                    now,
                )
                .map(|r| r.deleted_files)
                .unwrap_or(0)
            } else {
                0
            };
            Some(AutoSaveEvent::Saved {
                path,
                cleaned_files,
            })
        }
        Err(primary_err) => {
            let reason = primary_err.to_string();
            if !paths_refer_to_same_dir(&config.directory, fallback_dir)
                && let Ok(fallback_path) =
                    write_payload_into_dir(fallback_dir, job.kind, &stamp, job.export, &job.payload)
            {
                return Some(AutoSaveEvent::SavedToFallback {
                    configured_dir: config.directory.clone(),
                    fallback_path,
                    reason,
                });
            }
            Some(AutoSaveEvent::Failed {
                configured_dir: config.directory.clone(),
                reason,
            })
        }
    }
}

/// Streams a custom writer closure (e.g. scrolling screenshot JPEG/PNG streaming) into a unique
/// auto-save file with safe fallback to `fallback_dir`.
pub fn stream_auto_save_with_fallback<F>(
    config: &AutoSaveConfig,
    fallback_dir: &Path,
    kind: AutoSaveCaptureKind,
    export: ScreenshotExportOptions,
    run_cleanup: bool,
    mut write_fn: F,
) -> Option<AutoSaveEvent>
where
    F: FnMut(&mut BufWriter<File>) -> Result<(), String>,
{
    if !config.enabled {
        return None;
    }
    let now = SystemTime::now();
    let stamp = compact_stamp_from_local(&local_timestamp_now(), now);
    match stream_into_dir(&config.directory, kind, &stamp, export, &mut write_fn) {
        Ok(path) => {
            let cleaned_files = if run_cleanup
                && config.cleanup_mode == AutoSaveCleanupMode::Auto
                && config.retention != AutoSaveRetention::Forever
            {
                execute_cleanup(
                    &config.directory,
                    AutoSaveCleanupScope::Expired(config.retention),
                    now,
                )
                .map(|r| r.deleted_files)
                .unwrap_or(0)
            } else {
                0
            };
            Some(AutoSaveEvent::Saved {
                path,
                cleaned_files,
            })
        }
        Err(reason) => {
            if !paths_refer_to_same_dir(&config.directory, fallback_dir)
                && let Ok(fallback_path) =
                    stream_into_dir(fallback_dir, kind, &stamp, export, &mut write_fn)
            {
                return Some(AutoSaveEvent::SavedToFallback {
                    configured_dir: config.directory.clone(),
                    fallback_path,
                    reason,
                });
            }
            Some(AutoSaveEvent::Failed {
                configured_dir: config.directory.clone(),
                reason,
            })
        }
    }
}

/// Spawns a single background thread to write `job` without blocking the UI loop.
pub fn spawn_auto_save(
    config: AutoSaveConfig,
    job: AutoSaveJob,
    run_cleanup: bool,
    on_done: impl FnOnce(AutoSaveEvent) + Send + 'static,
) {
    if !config.enabled {
        return;
    }
    if let Some(manual_dir) = &job.manual_save_dir
        && paths_refer_to_same_dir(manual_dir, &config.directory)
    {
        return;
    }
    let fallback_dir = default_auto_save_dir();
    let task = move || {
        if let Some(ev) = write_auto_save_sync(&config, &fallback_dir, job, run_cleanup) {
            on_done(ev);
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("schim-auto-save".into())
        .spawn(task)
    {
        tracing::error!(error = %e, "failed to spawn auto-save writer thread");
    }
}

/// Spawns a single non-blocking startup expiry cleanup when auto-cleanup is active.
pub fn spawn_startup_cleanup(
    config: AutoSaveConfig,
    on_done: impl FnOnce(AutoSaveEvent) + Send + 'static,
) {
    if !config.enabled
        || config.cleanup_mode != AutoSaveCleanupMode::Auto
        || config.retention == AutoSaveRetention::Forever
    {
        return;
    }
    let dir = config.directory;
    let retention = config.retention;
    let task = move || match execute_cleanup(
        &dir,
        AutoSaveCleanupScope::Expired(retention),
        SystemTime::now(),
    ) {
        Ok(report) => {
            on_done(AutoSaveEvent::StartupCleanupDone {
                deleted_files: report.deleted_files,
                freed_bytes: report.freed_bytes,
                failed_files: report.failed_files,
            });
        }
        Err(e) => {
            tracing::warn!(error = %e, dir = %dir.display(), "startup auto-save cleanup skipped");
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("schim-auto-cleanup".into())
        .spawn(task)
    {
        tracing::warn!(error = %e, "failed to spawn startup auto-save cleanup thread");
    }
}

fn stream_into_dir<F>(
    dir: &Path,
    kind: AutoSaveCaptureKind,
    stamp: &str,
    export: ScreenshotExportOptions,
    write_fn: &mut F,
) -> Result<PathBuf, String>
where
    F: FnMut(&mut BufWriter<File>) -> Result<(), String>,
{
    let (path, file) = allocate_unique_auto_save_file(dir, kind, stamp, export.format)
        .map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(file);
    let result = write_fn(&mut writer).and_then(|()| writer.flush().map_err(|e| e.to_string()));
    if let Err(err) = result {
        drop(writer);
        let _ = fs::remove_file(&path);
        return Err(err);
    }
    Ok(path)
}

fn write_payload_into_dir(
    dir: &Path,
    kind: AutoSaveCaptureKind,
    stamp: &str,
    export: ScreenshotExportOptions,
    payload: &AutoSavePayload,
) -> io::Result<PathBuf> {
    let (path, file) = allocate_unique_auto_save_file(dir, kind, stamp, export.format)?;
    let mut writer = BufWriter::new(file);
    let write_res: io::Result<()> = match payload {
        AutoSavePayload::Frame(frame) => {
            encode_screenshot_to_writer(frame, export, &mut writer)
                .map_err(|e| io::Error::other(e.to_string()))?;
            writer.flush()
        }
        AutoSavePayload::FrameCrop { frame, crop } => {
            let cropped = frame
                .crop(*crop)
                .map_err(|e| io::Error::other(e.to_string()))?;
            encode_screenshot_to_writer(&cropped, export, &mut writer)
                .map_err(|e| io::Error::other(e.to_string()))?;
            writer.flush()
        }
        AutoSavePayload::EncodedBytes(bytes) => {
            writer.write_all(bytes)?;
            writer.flush()
        }
        AutoSavePayload::CopyExistingFile(src) => {
            let mut reader = File::open(src)?;
            io::copy(&mut reader, &mut writer)?;
            writer.flush()
        }
    };
    if let Err(err) = write_res {
        drop(writer);
        let _ = fs::remove_file(&path);
        return Err(err);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::{ScreenshotFormat, is_auto_save_filename};
    use std::time::UNIX_EPOCH;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "schim-app-autosave-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn skips_duplicate_write_when_manual_dir_matches_auto_save_dir() {
        let dir = TempDir::new("dedup");
        let cfg = AutoSaveConfig {
            enabled: true,
            directory: dir.0.clone(),
            retention: AutoSaveRetention::SevenDays,
            cleanup_mode: AutoSaveCleanupMode::Auto,
        };
        let job = AutoSaveJob {
            kind: AutoSaveCaptureKind::Capture,
            payload: AutoSavePayload::EncodedBytes(vec![1, 2, 3, 4]),
            manual_save_dir: Some(dir.0.join(".")),
            export: ScreenshotExportOptions::default(),
        };
        assert!(write_auto_save_sync(&cfg, &dir.0, job, false).is_none());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    #[test]
    fn streams_frame_and_falls_back_when_configured_path_is_a_regular_file() {
        let root = TempDir::new("fallback");
        let bad_dir = root.0.join("not_a_dir");
        fs::write(&bad_dir, b"blocker").unwrap();
        let fallback_dir = root.0.join("Fallback");

        let cfg = AutoSaveConfig {
            enabled: true,
            directory: bad_dir.clone(),
            retention: AutoSaveRetention::SevenDays,
            cleanup_mode: AutoSaveCleanupMode::Auto,
        };
        let frame = RgbaFrame::new(4, 4, 2.0, vec![255; 4 * 4 * 4]).unwrap();
        let job = AutoSaveJob {
            kind: AutoSaveCaptureKind::Capture,
            payload: AutoSavePayload::Frame(frame),
            manual_save_dir: None,
            export: ScreenshotExportOptions::new(ScreenshotFormat::Png, 90),
        };
        match write_auto_save_sync(&cfg, &fallback_dir, job, false) {
            Some(AutoSaveEvent::SavedToFallback {
                configured_dir,
                fallback_path,
                ..
            }) => {
                assert_eq!(configured_dir, bad_dir);
                assert!(fallback_path.starts_with(&fallback_dir));
                assert!(is_auto_save_filename(
                    fallback_path.file_name().unwrap().to_str().unwrap()
                ));
                let data = fs::read(&fallback_path).unwrap();
                assert!(data.starts_with(b"\x89PNG"));
            }
            other => panic!("expected SavedToFallback, got {other:?}"),
        }
    }

    #[test]
    fn manual_save_failure_does_not_skip_auto_save_even_when_dirs_match() {
        let root = TempDir::new("manual_fail");
        let bad_dir = root.0.join("unwritable_file");
        fs::write(&bad_dir, b"blocker").unwrap();
        let fallback_dir = root.0.join("Fallback");

        let export = ScreenshotExportOptions::new(ScreenshotFormat::Png, 90);
        let (write_res, job) = save_manual_and_build_auto_save_job(
            &bad_dir,
            "Schim_1.png",
            b"\x89PNG\r\n\x1a\npayload".to_vec(),
            true,
            AutoSaveCaptureKind::Capture,
            export,
        );
        assert!(write_res.is_err());
        let job = job.expect("auto-save job must still be created when manual save fails");
        assert!(
            job.manual_save_dir.is_none(),
            "failed manual save must not set manual_save_dir for same-dir dedup"
        );

        let cfg = AutoSaveConfig {
            enabled: true,
            directory: bad_dir.clone(),
            retention: AutoSaveRetention::SevenDays,
            cleanup_mode: AutoSaveCleanupMode::Auto,
        };
        match write_auto_save_sync(&cfg, &fallback_dir, job, false) {
            Some(AutoSaveEvent::SavedToFallback { fallback_path, .. }) => {
                assert!(fallback_path.starts_with(&fallback_dir));
                assert_eq!(
                    fs::read(&fallback_path).unwrap(),
                    b"\x89PNG\r\n\x1a\npayload"
                );
            }
            other => panic!("expected SavedToFallback after manual save failure, got {other:?}"),
        }
    }
}
