//! Low-memory bounded ring-buffer + rotating file logging layer for `tracing`.

use std::collections::VecDeque;
use std::fmt::{self, Write as FmtWrite};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use schim_core::{LogEntry, LogLevel, privacy};
use schim_pal::platform::local_timestamp_now;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;

use crate::config::LogConfig;

const MAX_RING_ENTRIES: usize = 120;
const MAX_MSG_BYTES: usize = 240;

static HUB: OnceLock<LogHub> = OnceLock::new();

struct LogInner {
    ring: VecDeque<LogEntry>,
    log_dir: PathBuf,
    retention_days: u32,
    last_cleanup: Option<Instant>,
    active_file: Option<(File, u64)>,
}

struct LogHub {
    level: AtomicU8,
    file_enabled: AtomicBool,
    max_file_bytes: AtomicUsize,
    generation: AtomicU64,
    inner: Mutex<LogInner>,
}

impl LogHub {
    fn new(cfg: &LogConfig) -> Self {
        Self {
            level: AtomicU8::new(cfg.level as u8),
            file_enabled: AtomicBool::new(cfg.file_enabled),
            max_file_bytes: AtomicUsize::new((cfg.max_file_size_kb as usize).max(64) * 1024),
            generation: AtomicU64::new(1),
            inner: Mutex::new(LogInner {
                ring: VecDeque::with_capacity(MAX_RING_ENTRIES),
                log_dir: cfg.directory.clone(),
                retention_days: cfg.retention_days,
                last_cleanup: None,
                active_file: None,
            }),
        }
    }

    fn apply_config(&self, cfg: &LogConfig, cleanup: bool) {
        // Layer::register_callsite caches Interest::never for previously filtered events.
        if self.level.swap(cfg.level as u8, Ordering::Relaxed) != cfg.level as u8 {
            tracing::callsite::rebuild_interest_cache();
        }
        self.file_enabled.store(cfg.file_enabled, Ordering::Relaxed);
        self.max_file_bytes.store(
            (cfg.max_file_size_kb as usize).max(64) * 1024,
            Ordering::Relaxed,
        );
        if let Ok(mut guard) = self.inner.lock() {
            let changed =
                guard.log_dir != cfg.directory || guard.retention_days != cfg.retention_days;
            if guard.log_dir != cfg.directory || !cfg.file_enabled {
                guard.log_dir.clone_from(&cfg.directory);
                guard.active_file = None;
            }
            guard.retention_days = cfg.retention_days;
            // Restoring preferences must never remove existing log files.
            if changed || guard.last_cleanup.is_none() {
                if cleanup {
                    guard.expire();
                } else {
                    guard.last_cleanup = Some(Instant::now());
                }
            }
        }
    }

    fn allows(&self, target: &str, level: LogLevel) -> bool {
        let threshold = LogLevel::from_u8(self.level.load(Ordering::Relaxed));
        if threshold == LogLevel::Off {
            return false;
        }
        // Keep noisy third-party GPU/font crates capped at Warn so they don't bloat RAM.
        let effective_threshold = if target.starts_with("schim") {
            threshold
        } else {
            threshold.min(LogLevel::Warn)
        };
        level <= effective_threshold
    }

    fn record(&self, level: LogLevel, target: &str, message: String) {
        // Sanitize before truncation, stderr, the UI ring, and disk rotation.
        let message = match privacy::scrub(&message) {
            std::borrow::Cow::Borrowed(_) => message,
            std::borrow::Cow::Owned(clean) => clean,
        };
        let target = privacy::scrub(target);
        let message = truncate_utf8(message, MAX_MSG_BYTES);
        let timestamp = local_timestamp_now();
        let line = format!(
            "{timestamp} [{}] {target}: {message}\n",
            level.short_badge()
        );
        let _ = std::io::stderr().write_all(line.as_bytes());

        let write_file = self.file_enabled.load(Ordering::Relaxed);
        let max_bytes = self.max_file_bytes.load(Ordering::Relaxed) as u64;

        if let Ok(mut guard) = self.inner.lock() {
            if guard.ring.len() >= MAX_RING_ENTRIES {
                guard.ring.pop_front();
            }
            guard.ring.push_back(LogEntry {
                timestamp,
                level,
                target: target.to_string(),
                message,
            });
            self.generation.fetch_add(1, Ordering::Relaxed);

            if write_file {
                write_rotating_line(&mut guard, &line, max_bytes);
            }
        }
    }

    fn clear(&self) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        guard.ring.clear();
        guard.active_file = None;
        self.generation.fetch_add(1, Ordering::Relaxed);
        guard.remove_logs(None)
    }
}

// Rotation owns exactly two paths. Never enumerate a potentially large shared directory.
const ACTIVE: &str = "schim.log";
const BACKUP: &str = "schim.log.1";
const LOG_NAMES: [&str; 2] = [ACTIVE, BACKUP];

fn regular_file(path: &Path) -> std::io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(Some(m)),
        Ok(_) => Err(std::io::ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn safe_dir(dir: &Path) -> bool {
    match fs::symlink_metadata(dir) {
        Ok(m) => m.is_dir(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

impl LogInner {
    fn expire(&mut self) {
        self.last_cleanup = Some(Instant::now());
        self.remove_logs(Some(Duration::from_secs(
            u64::from(self.retention_days) * 86400,
        )));
    }

    fn remove_logs(&self, retention: Option<Duration>) -> bool {
        let mut success = safe_dir(&self.log_dir);
        if success {
            for name in LOG_NAMES {
                if name == ACTIVE && self.active_file.is_some() {
                    continue;
                }
                let path = self.log_dir.join(name);
                match regular_file(&path) {
                    Ok(Some(meta)) => {
                        if let Some(limit) = retention
                            && meta
                                .modified()
                                .ok()
                                .and_then(|t| t.elapsed().ok())
                                .is_none_or(|age| age <= limit)
                        {
                            continue;
                        }
                        if let Err(e) = fs::remove_file(path)
                            && e.kind() != std::io::ErrorKind::NotFound
                        {
                            success = false;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => success = false,
                }
            }
        }
        if !success {
            // Tracing would re-enter the hub while its mutex is held.
            let _ = writeln!(
                std::io::stderr(),
                "[WARN] Schim could not clean all log files"
            );
        }
        success
    }
}

pub fn disk_usage(dir: &Path) -> u64 {
    if !safe_dir(dir) {
        return 0;
    }
    LOG_NAMES
        .into_iter()
        .filter_map(|name| regular_file(&dir.join(name)).ok().flatten())
        .fold(0u64, |sum, m| sum.saturating_add(m.len()))
}

fn write_rotating_line(inner: &mut LogInner, line: &str, max_bytes: u64) {
    if inner
        .last_cleanup
        .is_none_or(|last| last.elapsed() >= Duration::from_secs(3600))
    {
        inner.expire();
    }
    let log_path = inner.log_dir.join(ACTIVE);
    let incoming = line.len() as u64;

    let needs_rotate = match &inner.active_file {
        Some((_, size)) => *size + incoming > max_bytes,
        None => {
            if !safe_dir(&inner.log_dir) {
                return;
            }
            let Ok(meta) = regular_file(&log_path) else {
                return;
            };
            meta.is_some_and(|m| m.len() + incoming > max_bytes)
        }
    };

    if needs_rotate {
        inner.active_file = None;
        let backup = inner.log_dir.join(BACKUP);
        if !safe_dir(&inner.log_dir)
            || regular_file(&log_path).is_err()
            || regular_file(&backup).is_err()
            || fs::rename(&log_path, backup).is_err()
        {
            return;
        }
    }

    if inner.active_file.is_none() {
        if fs::create_dir_all(&inner.log_dir).is_err() {
            return;
        }
        let Ok(meta) = regular_file(&log_path) else {
            return;
        };
        let existing_len = meta.map_or(0, |m| m.len());
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_path) {
            inner.active_file = Some((file, existing_len));
        }
    }

    if let Some((file, size)) = &mut inner.active_file {
        if file.write_all(line.as_bytes()).is_ok() {
            *size += incoming;
        } else {
            inner.active_file = None;
        }
    }
}

struct MessageVisitor {
    message: String,
    fields: String,
}

impl MessageVisitor {
    fn new() -> Self {
        Self {
            message: String::new(),
            fields: String::new(),
        }
    }

    fn skip_private(&mut self, field: &Field) -> bool {
        if !privacy::private_field(field.name()) {
            return false;
        }
        if !self.fields.is_empty() {
            self.fields.push_str(", ");
        }
        let _ = write!(self.fields, "{}=[redacted]", field.name());
        true
    }

    fn into_formatted(mut self) -> String {
        if self.message.is_empty() {
            self.fields
        } else if self.fields.is_empty() {
            self.message
        } else {
            self.message.push_str(" (");
            self.message.push_str(&self.fields);
            self.message.push(')');
            self.message
        }
    }
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if self.skip_private(field) {
            return;
        }
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            if !self.fields.is_empty() {
                self.fields.push_str(", ");
            }
            let _ = write!(self.fields, "{}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if self.skip_private(field) {
            return;
        }
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            if !self.fields.is_empty() {
                self.fields.push_str(", ");
            }
            let _ = write!(self.fields, "{}={value}", field.name());
        }
    }
}

struct SchimLogLayer;

impl<S: Subscriber> Layer<S> for SchimLogLayer {
    fn enabled(&self, metadata: &Metadata<'_>, _ctx: Context<'_, S>) -> bool {
        let Some(hub) = HUB.get() else {
            return false;
        };
        hub.allows(metadata.target(), tracing_to_log_level(*metadata.level()))
    }

    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let Some(hub) = HUB.get() else {
            return;
        };
        let meta = event.metadata();
        let level = tracing_to_log_level(*meta.level());
        if !hub.allows(meta.target(), level) {
            return;
        }
        let mut visitor = MessageVisitor::new();
        event.record(&mut visitor);
        hub.record(level, meta.target(), visitor.into_formatted());
    }
}

fn tracing_to_log_level(level: Level) -> LogLevel {
    match level {
        Level::ERROR => LogLevel::Error,
        Level::WARN => LogLevel::Warn,
        Level::INFO => LogLevel::Info,
        Level::DEBUG | Level::TRACE => LogLevel::Debug,
    }
}

fn truncate_utf8(mut s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes.saturating_sub(1);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s.push('…');
    s.shrink_to_fit();
    s
}

/// Initializes the global bounded ring-buffer + rotating-file `tracing` subscriber once.
pub fn init(cfg: &LogConfig) {
    let hub = HUB.get_or_init(|| LogHub::new(cfg));
    hub.apply_config(cfg, true);
    let _ = tracing_subscriber::registry()
        .with(SchimLogLayer)
        .try_init();
}

pub fn apply_config(cfg: &LogConfig, cleanup: bool) {
    if let Some(hub) = HUB.get() {
        hub.apply_config(cfg, cleanup);
    }
}

pub fn capture_memory(capture: u64, stage: &str) {
    #[cfg(target_os = "macos")]
    if tracing::enabled!(tracing::Level::DEBUG)
        && let Some((current, peak)) = crate::large_alloc::process_footprint()
    {
        tracing::debug!(
            capture,
            stage,
            footprint_kib = current / 1024,
            lifetime_peak_kib = peak / 1024,
            "capture memory"
        );
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (capture, stage);
}

pub fn log_file_path() -> PathBuf {
    if let Some(hub) = HUB.get()
        && let Ok(guard) = hub.inner.lock()
    {
        return guard.log_dir.join("schim.log");
    }
    schim_pal::paths::default_log_dir().join("schim.log")
}

pub fn generation() -> u64 {
    HUB.get()
        .map(|h| h.generation.load(Ordering::Relaxed))
        .unwrap_or(0)
}

pub fn snapshot_entries() -> Vec<LogEntry> {
    let Some(hub) = HUB.get() else {
        return Vec::new();
    };
    hub.inner
        .lock()
        .map(|g| g.ring.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear() -> bool {
    HUB.get().is_some_and(LogHub::clear)
}

pub fn format_entries_plain(entries: &[LogEntry]) -> String {
    let mut out = String::with_capacity(entries.len() * 64);
    for e in entries {
        let _ = writeln!(
            out,
            "{} [{}] {}: {}",
            e.timestamp,
            e.level.short_badge(),
            privacy::scrub(&e.target),
            privacy::scrub(&e.message)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_to_debug_reenables_a_previously_filtered_callsite() {
        let mut cfg = LogConfig {
            level: LogLevel::Warn,
            file_enabled: false,
            ..Default::default()
        };
        let hub = HUB.get_or_init(|| LogHub::new(&cfg));
        let subscriber = tracing_subscriber::registry().with(SchimLogLayer);
        tracing::subscriber::with_default(subscriber, || {
            let emit = || tracing::debug!(capture = 42, "capture timing probe");
            let before = generation();
            emit();
            assert_eq!(generation(), before);
            cfg.level = LogLevel::Debug;
            hub.apply_config(&cfg, false);
            emit();
            assert_eq!(generation(), before + 1);
            assert!(
                snapshot_entries()
                    .last()
                    .unwrap()
                    .message
                    .contains("capture=42")
            );
            cfg.level = LogLevel::Warn;
            hub.apply_config(&cfg, false);
            emit();
            assert_eq!(generation(), before + 1);
            // An untrusted Debug implementation must never run for secret fields.
            struct Private;
            impl fmt::Debug for Private {
                fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                    panic!("private field was formatted")
                }
            }
            tracing::warn!(request_id = 7, password = ?Private, username = "never-write", "diagnostic");
            let entry = snapshot_entries().pop().unwrap();
            assert!(entry.message.contains("request_id=7"));
            assert!(!entry.message.contains("never-write"));
            // Verify the real PAL log travels through the settings-page layer,
            // including a URL rejected before launching curl.
            use schim_pal::platform::network::{Purpose, ServiceRequest};
            let request = ServiceRequest {
                kind: Purpose::Models,
                url: "https://never-write:never-write@invalid.example/?key=never-write",
                headers: &[],
                body: None,
                proxy: None,
                password: None,
                basic: None,
            };
            assert!(
                request
                    .send(&std::sync::atomic::AtomicBool::new(false))
                    .is_err()
            );
            let entry = snapshot_entries().pop().unwrap();
            assert_eq!(entry.level, LogLevel::Warn);
            for field in ["kind=Models", "stage=Config", "used=not_started", "id="] {
                assert!(entry.message.contains(field));
            }
            assert!(!entry.message.contains("never-write"));
            cfg.level = LogLevel::Off;
            hub.apply_config(&cfg, false);
            let before = generation();
            tracing::error!("disabled");
            assert_eq!(generation(), before);
        });
    }

    #[test]
    fn diagnostics_filter_before_disk_ring_truncation_and_export() {
        let dir = std::env::temp_dir().join(format!("schim-log-privacy-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = LogConfig {
            level: LogLevel::Info,
            file_enabled: true,
            directory: dir.clone(),
            ..Default::default()
        };
        let hub = LogHub::new(&cfg);
        assert!(!hub.allows("schim_pal::network", LogLevel::Debug));
        assert!(hub.allows("schim_pal::network", LogLevel::Info));
        assert!(!hub.allows("external", LogLevel::Info));
        hub.record(
            LogLevel::Warn,
            "schim_pal::network",
            format!(
                "request_id=91 http=407 X-Api-Key: {}-private",
                "secret".repeat(60)
            ),
        );
        let entries: Vec<_> = hub.inner.lock().unwrap().ring.iter().cloned().collect();
        drop(hub);
        for output in [
            fs::read_to_string(dir.join(ACTIVE)).unwrap(),
            format_entries_plain(&entries),
            entries[0].message.clone(),
        ] {
            assert!(output.contains("request_id=91 http=407"));
            assert!(!output.contains("secret"));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ring_buffer_stays_bounded_and_truncates_utf8_safely() {
        let dir = std::env::temp_dir().join(format!("schim-log-test-ring-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            level: LogLevel::Debug,
            file_enabled: false,
            retention_days: 7,
            max_file_size_kb: 256,
            directory: dir,
        };
        let hub = LogHub::new(&cfg);
        let long_cjk = "中文日志测试".repeat(30);
        for i in 0..(MAX_RING_ENTRIES + 35) {
            hub.record(LogLevel::Info, "schim_app", format!("{i}:{long_cjk}"));
        }
        let guard = hub.inner.lock().unwrap();
        assert_eq!(guard.ring.len(), MAX_RING_ENTRIES);
        assert!(guard.ring.front().unwrap().message.starts_with("35:"));
        assert!(guard.ring.back().unwrap().message.len() <= MAX_MSG_BYTES + 3);
    }

    #[test]
    fn retention_and_clear_only_manage_owned_files() {
        let dir = std::env::temp_dir().join(format!("schim-clean-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut cfg = LogConfig {
            directory: dir.clone(),
            file_enabled: true,
            ..Default::default()
        };
        let hub = LogHub::new(&cfg);
        let old = std::time::SystemTime::now() - Duration::from_secs(2 * 86400);
        for name in [ACTIVE, BACKUP, "schim.log.old"] {
            let file = File::create(dir.join(name)).unwrap();
            file.set_len(128).unwrap();
            file.set_modified(old).unwrap();
        }
        hub.apply_config(&cfg, true);
        assert_eq!(disk_usage(&dir), 256);
        hub.record(LogLevel::Info, "schim", "live".into());
        File::options()
            .write(true)
            .open(dir.join(ACTIVE))
            .unwrap()
            .set_modified(old)
            .unwrap();
        cfg.retention_days = 1;
        hub.apply_config(&cfg, false);
        assert!(dir.join(BACKUP).exists());
        cfg.retention_days = 7;
        hub.apply_config(&cfg, true);
        cfg.retention_days = 1;
        hub.apply_config(&cfg, true);
        assert!(dir.join(ACTIVE).exists());
        assert!(!dir.join(BACKUP).exists());
        fs::write(dir.join(BACKUP), b"backup").unwrap();
        assert!(hub.clear());
        assert_eq!(disk_usage(&dir), 0);
        assert!(dir.join("schim.log.old").exists());
        hub.record(LogLevel::Info, "schim", "again".into());
        assert!(disk_usage(&dir) > 0);
        drop(hub);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rotates_log_file_when_exceeding_max_size() {
        let dir = std::env::temp_dir().join(format!("schim-log-test-rot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            level: LogLevel::Info,
            file_enabled: true,
            retention_days: 7,
            max_file_size_kb: 1, // test exercises tiny threshold directly via hub
            directory: dir.clone(),
        };
        let hub = LogHub::new(&cfg);
        hub.max_file_bytes.store(180, Ordering::Relaxed);

        for i in 0..8 {
            hub.record(
                LogLevel::Info,
                "schim_app",
                format!("rotation entry #{i} payload padding"),
            );
        }

        let main_log = dir.join("schim.log");
        let backup_log = dir.join("schim.log.1");
        assert!(main_log.exists(), "expected active schim.log");
        assert!(backup_log.exists(), "expected rotated schim.log.1");
        let _ = fs::remove_dir_all(&dir);
    }
}
