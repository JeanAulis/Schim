//! Low-memory bounded ring-buffer + rotating file logging layer for `tracing`.

use std::collections::VecDeque;
use std::fmt::{self, Write as FmtWrite};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use schim_core::{LogEntry, LogLevel};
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
                active_file: None,
            }),
        }
    }

    fn apply_config(&self, cfg: &LogConfig) {
        self.level.store(cfg.level as u8, Ordering::Relaxed);
        self.file_enabled.store(cfg.file_enabled, Ordering::Relaxed);
        self.max_file_bytes.store(
            (cfg.max_file_size_kb as usize).max(64) * 1024,
            Ordering::Relaxed,
        );
        if let Ok(mut guard) = self.inner.lock() {
            if guard.log_dir != cfg.directory || !cfg.file_enabled {
                guard.log_dir = cfg.directory.clone();
                guard.active_file = None;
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

    fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.ring.clear();
            guard.active_file = None;
            let path = guard.log_dir.join("schim.log");
            if path.exists() {
                let _ = fs::write(path, b"");
            }
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn write_rotating_line(inner: &mut LogInner, line: &str, max_bytes: u64) {
    let log_path = inner.log_dir.join("schim.log");
    let incoming = line.len() as u64;

    let needs_rotate = match &inner.active_file {
        Some((_, size)) => *size + incoming > max_bytes,
        None => fs::metadata(&log_path)
            .map(|m| m.len() + incoming > max_bytes)
            .unwrap_or(false),
    };

    if needs_rotate {
        inner.active_file = None;
        let backup = inner.log_dir.join("schim.log.1");
        let _ = fs::rename(&log_path, backup);
    }

    if inner.active_file.is_none() {
        if fs::create_dir_all(&inner.log_dir).is_err() {
            return;
        }
        let existing_len = fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);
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
    hub.apply_config(cfg);
    let _ = tracing_subscriber::registry()
        .with(SchimLogLayer)
        .try_init();
}

pub fn apply_config(cfg: &LogConfig) {
    if let Some(hub) = HUB.get() {
        hub.apply_config(cfg);
    }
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

pub fn clear() {
    if let Some(hub) = HUB.get() {
        hub.clear();
    }
}

pub fn format_entries_plain(entries: &[LogEntry]) -> String {
    let mut out = String::with_capacity(entries.len() * 64);
    for e in entries {
        let _ = writeln!(
            out,
            "{} [{}] {}: {}",
            e.timestamp,
            e.level.short_badge(),
            e.target,
            e.message
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_stays_bounded_and_truncates_utf8_safely() {
        let dir = std::env::temp_dir().join(format!("schim-log-test-ring-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            level: LogLevel::Debug,
            file_enabled: false,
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
    fn rotates_log_file_when_exceeding_max_size() {
        let dir = std::env::temp_dir().join(format!("schim-log-test-rot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            level: LogLevel::Info,
            file_enabled: true,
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
