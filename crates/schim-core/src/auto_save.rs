//! Platform-independent auto-save settings, file naming, retention cutoff,
//! directory conflict detection, and safe cleanup logic.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::settings::ScreenshotFormat;

/// Filename prefix shared by every file created by Schim's auto-save feature.
///
/// Cleanup only ever removes regular files matching this prefix plus a valid
/// capture kind, timestamp, optional sequence suffix, and screenshot extension,
/// so manual saves (`Schim_<ts>.png`) and arbitrary user files are never touched.
pub const AUTO_SAVE_PREFIX: &str = "Schim_auto_";

/// Maximum retention period for automatically saved screenshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoSaveRetention {
    OneDay,
    #[default]
    SevenDays,
    ThirtyDays,
    Forever,
    #[serde(other)]
    Unknown,
}

impl AutoSaveRetention {
    pub const ALL: [Self; 4] = [
        Self::OneDay,
        Self::SevenDays,
        Self::ThirtyDays,
        Self::Forever,
    ];

    /// Normalizes an unknown future variant to the safe default.
    pub const fn sanitized(self) -> Self {
        match self {
            Self::Unknown => Self::SevenDays,
            other => other,
        }
    }

    /// Retention duration, or `None` for [`Self::Forever`].
    pub const fn duration(self) -> Option<Duration> {
        match self.sanitized() {
            Self::OneDay => Some(Duration::from_secs(86_400)),
            Self::SevenDays => Some(Duration::from_secs(7 * 86_400)),
            Self::ThirtyDays => Some(Duration::from_secs(30 * 86_400)),
            Self::Forever => None,
            Self::Unknown => unreachable!(),
        }
    }

    /// Comparable rank in days (`u32::MAX` for [`Self::Forever`]).
    const fn rank_days(self) -> u32 {
        match self.sanitized() {
            Self::OneDay => 1,
            Self::SevenDays => 7,
            Self::ThirtyDays => 30,
            Self::Forever => u32::MAX,
            Self::Unknown => unreachable!(),
        }
    }

    /// Returns `true` when `self` retains files for strictly less time than `previous`.
    pub const fn is_shorter_than(self, previous: Self) -> bool {
        self.rank_days() < previous.rank_days()
    }
}

/// Controls whether expired auto-saved screenshots are cleaned automatically or only manually.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoSaveCleanupMode {
    /// Prune expired auto-saved files on startup and periodically after auto-saves.
    #[default]
    Auto,
    /// Never auto-delete; only delete when the user confirms a cleanup in Settings.
    ManualOnly,
    #[serde(other)]
    Unknown,
}

impl AutoSaveCleanupMode {
    pub const ALL: [Self; 2] = [Self::Auto, Self::ManualOnly];

    pub const fn sanitized(self) -> Self {
        match self {
            Self::Unknown => Self::Auto,
            other => other,
        }
    }
}

/// Kind of screenshot recorded into the auto-save filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutoSaveCaptureKind {
    /// Area, window-snap, or fullscreen capture.
    Capture,
    /// Scrolling ("long") screenshot.
    Long,
    /// Pinned screenshot.
    Pin,
}

impl AutoSaveCaptureKind {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Long => "long",
            Self::Pin => "pin",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "capture" => Some(Self::Capture),
            "long" => Some(Self::Long),
            "pin" => Some(Self::Pin),
            _ => None,
        }
    }
}

/// Scope of an auto-save cleanup operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoSaveCleanupScope {
    /// Remove only auto-saved files whose modification time is older than `retention`.
    Expired(AutoSaveRetention),
    /// Remove all Schim auto-saved files in the directory.
    All,
}

/// One verified Schim auto-saved regular file discovered on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoSaveEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified: Option<SystemTime>,
}

/// Summary of verified auto-saved files inside the configured auto-save directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoSaveDirSummary {
    pub total_files: usize,
    pub total_bytes: u64,
    pub expired_files: usize,
    pub expired_bytes: u64,
}

/// Result of executing a safe cleanup pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoSaveCleanupReport {
    pub deleted_files: usize,
    pub freed_bytes: u64,
    pub failed_files: usize,
}

/// Computes the cutoff timestamp before which files are considered expired.
/// Returns `None` for [`AutoSaveRetention::Forever`].
pub fn retention_cutoff(now: SystemTime, retention: AutoSaveRetention) -> Option<SystemTime> {
    let dur = retention.duration()?;
    now.checked_sub(dur)
}

/// Returns `true` if a file modified at `modified` is strictly older than `retention` relative
/// to `now`. Future timestamps (clock skew) are never treated as expired.
pub fn is_expired(modified: SystemTime, now: SystemTime, retention: AutoSaveRetention) -> bool {
    match retention_cutoff(now, retention) {
        Some(cutoff) => modified < cutoff,
        None => false,
    }
}

/// Converts a `"YYYY-MM-DD HH:MM:SS"` timestamp (e.g. from `local_timestamp_now`) into the
/// compact filename stamp `"YYYYMMDD_HHMMSS"`. Falls back to unix seconds when unparseable.
pub fn compact_stamp_from_local(local_timestamp: &str, now: SystemTime) -> String {
    let mut parts = local_timestamp.split_whitespace();
    if let (Some(date), Some(time)) = (parts.next(), parts.next()) {
        let d: String = date.chars().filter(|c| c.is_ascii_digit()).collect();
        let t: String = time.chars().filter(|c| c.is_ascii_digit()).collect();
        if d.len() == 8 && t.len() == 6 {
            return format!("{d}_{t}");
        }
    }
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Fallback preserves valid 8+6 digit structure so filename recognition still works.
    let days = (secs / 86_400) % 100_000_000;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem / 60) % 60;
    let ss = rem % 60;
    format!("{days:08}_{hh:02}{mm:02}{ss:02}")
}

/// Formats an auto-save filename (`Schim_auto_<kind>_<YYYYMMDD_HHMMSS>[_<seq>].<ext>`).
pub fn format_auto_save_filename(
    kind: AutoSaveCaptureKind,
    stamp: &str,
    seq: Option<u32>,
    format: ScreenshotFormat,
) -> String {
    let ext = format.extension();
    match seq {
        None => format!("{AUTO_SAVE_PREFIX}{}_{stamp}.{ext}", kind.tag()),
        Some(n) => format!("{AUTO_SAVE_PREFIX}{}_{stamp}_{n:02}.{ext}", kind.tag()),
    }
}

/// Strictly validates whether `file_name` was generated by Schim's auto-save feature.
///
/// Matches ONLY `Schim_auto_{capture|long|pin}_{8 digits}_{6 digits}[_{1..20 digits}].{png|jpg|jpeg}`.
/// Manual saves (`Schim_<ts>.png`, `Schim_long_<ts>.png`, `Schim_Pin_<ts>.png`) and any
/// user-created files return `false`.
pub fn is_auto_save_filename(file_name: &str) -> bool {
    if file_name.is_empty()
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains('\0')
    {
        return false;
    }
    let Some(rest) = file_name.strip_prefix(AUTO_SAVE_PREFIX) else {
        return false;
    };
    let Some((stem, ext)) = rest.rsplit_once('.') else {
        return false;
    };
    if !(ext.eq_ignore_ascii_case("png")
        || ext.eq_ignore_ascii_case("jpg")
        || ext.eq_ignore_ascii_case("jpeg"))
    {
        return false;
    }
    let mut parts = stem.split('_');
    let Some(kind) = parts.next() else {
        return false;
    };
    if AutoSaveCaptureKind::from_tag(kind).is_none() {
        return false;
    }
    let Some(date) = parts.next() else {
        return false;
    };
    let Some(time) = parts.next() else {
        return false;
    };
    if date.len() != 8
        || !date.bytes().all(|b| b.is_ascii_digit())
        || time.len() != 6
        || !time.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    match parts.next() {
        None => true,
        Some(seq) => {
            !seq.is_empty()
                && seq.len() <= 20
                && seq.bytes().all(|b| b.is_ascii_digit())
                && parts.next().is_none()
        }
    }
}

/// Atomically creates a brand-new unique auto-save file inside `dir` using `create_new(true)`.
///
/// Ensures `dir` exists and resolves filename collisions with `_01`, `_02`, ... suffixes.
pub fn allocate_unique_auto_save_file(
    dir: &Path,
    kind: AutoSaveCaptureKind,
    stamp: &str,
    format: ScreenshotFormat,
) -> io::Result<(PathBuf, File)> {
    fs::create_dir_all(dir)?;
    for attempt in 0u32..1000 {
        let seq = if attempt == 0 { None } else { Some(attempt) };
        let name = format_auto_save_filename(kind, stamp, seq, format);
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let name = format!(
        "{AUTO_SAVE_PREFIX}{}_{stamp}_{nanos}.{}",
        kind.tag(),
        format.extension()
    );
    let path = dir.join(name);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

/// Validates that `dir` is (or can be created as) a writable directory by creating and
/// immediately deleting a tiny temporary probe file.
pub fn validate_writable_directory(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory path is empty",
        ));
    }
    match fs::metadata(dir) {
        Ok(meta) if !meta.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "target path is not a directory",
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(dir)?;
        }
        Err(e) => return Err(e),
    }

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(".schim-write-probe-{pid}-{nanos}"));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    drop(file);
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// Normalizes a path by canonicalizing its deepest existing ancestor and lexically resolving
/// any remaining components (`.`, `..`, trailing separators).
fn normalize_path_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let normalized = lexical_normalize(path);
    if let Ok(canon) = fs::canonicalize(&normalized) {
        return canon;
    }
    let mut existing = normalized;
    let mut tail = Vec::new();
    while !existing.as_os_str().is_empty() && !existing.exists() {
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
            existing.pop();
        } else {
            break;
        }
    }
    let base = if existing.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        fs::canonicalize(&existing).unwrap_or(existing)
    };
    let mut combined = base;
    for part in tail.into_iter().rev() {
        combined.push(part);
    }
    lexical_normalize(&combined)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Returns `true` when `a` and `b` refer to the same directory (even if one or both have not
/// been created yet, or differ by trailing slashes / `.` / `..` / ancestor symlinks).
pub fn paths_refer_to_same_dir(a: &Path, b: &Path) -> bool {
    if a.as_os_str().is_empty() || b.as_os_str().is_empty() {
        return false;
    }
    let na = normalize_path_best_effort(a);
    let nb = normalize_path_best_effort(b);
    if na == nb {
        return true;
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        if let (Some(sa), Some(sb)) = (na.to_str(), nb.to_str()) {
            return sa.eq_ignore_ascii_case(sb);
        }
    }
    false
}

/// Lists all verified Schim auto-saved regular files directly inside `dir` (non-recursive).
///
/// - If `dir` does not exist, returns `Ok(Vec::new())`.
/// - If `dir` is not a directory or cannot be read (e.g. permission denied), returns `Err`.
/// - Always skips subdirectories, symlinks, special files, and any file not matching
///   [`is_auto_save_filename`].
pub fn scan_auto_save_dir(dir: &Path) -> io::Result<Vec<AutoSaveEntry>> {
    match fs::metadata(dir) {
        Ok(meta) if !meta.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "auto-save path is not a directory",
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    }

    let mut entries = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(entry) = item else {
            continue;
        };
        let os_name = entry.file_name();
        let Some(file_name) = os_name.to_str() else {
            continue;
        };
        if !is_auto_save_filename(file_name) {
            continue;
        }
        let path = entry.path();
        // Use symlink_metadata (lstat) so symlinks are never followed or deleted.
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        entries.push(AutoSaveEntry {
            path,
            file_name: file_name.to_owned(),
            size_bytes: meta.len(),
            modified: meta.modified().ok(),
        });
    }
    // Sort oldest first so preview lists show the oldest files slated for deletion first.
    entries.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    Ok(entries)
}

/// Summarizes auto-saved file counts and storage usage in `dir`.
pub fn summarize_auto_save_dir(
    dir: &Path,
    retention: AutoSaveRetention,
    now: SystemTime,
) -> io::Result<AutoSaveDirSummary> {
    let entries = scan_auto_save_dir(dir)?;
    let mut summary = AutoSaveDirSummary::default();
    for entry in &entries {
        summary.total_files += 1;
        summary.total_bytes = summary.total_bytes.saturating_add(entry.size_bytes);
        if entry
            .modified
            .is_some_and(|m| is_expired(m, now, retention))
        {
            summary.expired_files += 1;
            summary.expired_bytes = summary.expired_bytes.saturating_add(entry.size_bytes);
        }
    }
    Ok(summary)
}

/// Finds all verified Schim auto-saved files matching `scope` at `now`.
pub fn find_cleanup_candidates(
    dir: &Path,
    scope: AutoSaveCleanupScope,
    now: SystemTime,
) -> io::Result<Vec<AutoSaveEntry>> {
    if matches!(
        scope,
        AutoSaveCleanupScope::Expired(AutoSaveRetention::Forever)
    ) {
        return Ok(Vec::new());
    }
    let entries = scan_auto_save_dir(dir)?;
    let filtered = entries
        .into_iter()
        .filter(|entry| match scope {
            AutoSaveCleanupScope::All => true,
            AutoSaveCleanupScope::Expired(retention) => entry
                .modified
                .is_some_and(|m| is_expired(m, now, retention)),
        })
        .collect();
    Ok(filtered)
}

/// Safely removes verified Schim auto-saved files matching `scope` at `now`.
///
/// Re-checks `symlink_metadata().file_type().is_file()` right before deletion to guard
/// against concurrent replacement with a symlink or directory.
pub fn execute_cleanup(
    dir: &Path,
    scope: AutoSaveCleanupScope,
    now: SystemTime,
) -> io::Result<AutoSaveCleanupReport> {
    let candidates = find_cleanup_candidates(dir, scope, now)?;
    let mut report = AutoSaveCleanupReport::default();
    for entry in candidates {
        if !is_auto_save_filename(&entry.file_name) {
            continue;
        }
        match fs::symlink_metadata(&entry.path) {
            Ok(meta) if meta.file_type().is_file() => match fs::remove_file(&entry.path) {
                Ok(()) => {
                    report.deleted_files += 1;
                    report.freed_bytes = report.freed_bytes.saturating_add(entry.size_bytes);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => {
                    report.failed_files += 1;
                }
            },
            Ok(_) => {} // No longer a regular file — skip safely.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                report.failed_files += 1;
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let unique = format!(
                "schim-autosave-test-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            );
            let path = std::env::temp_dir().join(unique);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_aged_file(path: &Path, content: &[u8], modified: SystemTime) {
        let file = File::create(path).unwrap();
        fs::write(path, content).unwrap();
        let times = FileTimes::new().set_modified(modified);
        file.set_times(times).unwrap();
    }

    #[test]
    fn retention_cutoff_and_ordering() {
        let now = UNIX_EPOCH + Duration::from_secs(100 * 86_400);
        assert_eq!(
            retention_cutoff(now, AutoSaveRetention::OneDay),
            Some(UNIX_EPOCH + Duration::from_secs(99 * 86_400))
        );
        assert_eq!(
            retention_cutoff(now, AutoSaveRetention::SevenDays),
            Some(UNIX_EPOCH + Duration::from_secs(93 * 86_400))
        );
        assert_eq!(
            retention_cutoff(now, AutoSaveRetention::ThirtyDays),
            Some(UNIX_EPOCH + Duration::from_secs(70 * 86_400))
        );
        assert_eq!(retention_cutoff(now, AutoSaveRetention::Forever), None);

        // Strictly older than 7 days -> expired; exact boundary or newer -> kept.
        let eight_days_ago = now - Duration::from_secs(8 * 86_400);
        let exactly_seven = now - Duration::from_secs(7 * 86_400);
        let future = now + Duration::from_secs(3600);
        assert!(is_expired(
            eight_days_ago,
            now,
            AutoSaveRetention::SevenDays
        ));
        assert!(!is_expired(
            exactly_seven,
            now,
            AutoSaveRetention::SevenDays
        ));
        assert!(!is_expired(future, now, AutoSaveRetention::OneDay));
        assert!(!is_expired(eight_days_ago, now, AutoSaveRetention::Forever));

        // Shortening comparisons
        assert!(AutoSaveRetention::OneDay.is_shorter_than(AutoSaveRetention::SevenDays));
        assert!(AutoSaveRetention::SevenDays.is_shorter_than(AutoSaveRetention::ThirtyDays));
        assert!(AutoSaveRetention::ThirtyDays.is_shorter_than(AutoSaveRetention::Forever));
        assert!(!AutoSaveRetention::Forever.is_shorter_than(AutoSaveRetention::ThirtyDays));
        assert!(!AutoSaveRetention::SevenDays.is_shorter_than(AutoSaveRetention::SevenDays));
    }

    #[test]
    fn filename_matcher_only_accepts_schim_auto_save_files() {
        // Valid auto-save filenames
        assert!(is_auto_save_filename(
            "Schim_auto_capture_20261218_215846.png"
        ));
        assert!(is_auto_save_filename(
            "Schim_auto_capture_20261218_215846_01.jpg"
        ));
        assert!(is_auto_save_filename(
            "Schim_auto_long_20261218_215846.jpeg"
        ));
        assert!(is_auto_save_filename(
            "Schim_auto_pin_20261218_215846_123456.png"
        ));

        // Manual saves and arbitrary user files MUST NOT match
        assert!(!is_auto_save_filename("Schim_1734520000.png"));
        assert!(!is_auto_save_filename("Schim_long_1734520000.png"));
        assert!(!is_auto_save_filename("Schim_Pin_1734520000.png"));
        assert!(!is_auto_save_filename("Schim_auto_photo.png"));
        assert!(!is_auto_save_filename(
            "Schim_auto_other_20261218_215846.png"
        ));
        assert!(!is_auto_save_filename(
            "Schim_auto_capture_20261218_215846.txt"
        ));
        assert!(!is_auto_save_filename(
            "Schim_auto_capture_20261218_215846.png.bak"
        ));
        assert!(!is_auto_save_filename(
            "Schim_auto_capture_2026121_215846.png"
        ));
        assert!(!is_auto_save_filename(
            "Schim_auto_capture_20261218_215846_ab.png"
        ));
        assert!(!is_auto_save_filename(
            "sub/Schim_auto_capture_20261218_215846.png"
        ));
        assert!(!is_auto_save_filename(".DS_Store"));
        assert!(!is_auto_save_filename(""));
    }

    #[test]
    fn cleanup_deletes_only_matching_regular_expired_files_and_skips_symlinks_and_dirs() {
        let dir = TempDir::new("cleanup");
        let now = SystemTime::now();
        let old_time = now - Duration::from_secs(10 * 86_400);
        let fresh_time = now - Duration::from_secs(2 * 86_400);

        let expired_auto = dir.path().join("Schim_auto_capture_20261201_100000.png");
        let expired_long = dir.path().join("Schim_auto_long_20261202_100000_01.jpg");
        let fresh_auto = dir.path().join("Schim_auto_capture_20261216_100000.png");
        let manual_save = dir.path().join("Schim_1734520000.png");
        let user_file = dir.path().join("important_photo.png");
        let sneaky_subdir = dir.path().join("Schim_auto_capture_20261201_111111.png");
        let target_for_link = dir.path().join("real_user_doc.txt");

        write_aged_file(&expired_auto, b"12345", old_time);
        write_aged_file(&expired_long, b"1234567890", old_time);
        write_aged_file(&fresh_auto, b"fresh", fresh_time);
        write_aged_file(&manual_save, b"manual", old_time);
        write_aged_file(&user_file, b"user", old_time);
        write_aged_file(&target_for_link, b"keep-me", old_time);
        fs::create_dir(&sneaky_subdir).unwrap();

        #[cfg(unix)]
        {
            let sneaky_link = dir.path().join("Schim_auto_capture_20261201_222222.png");
            std::os::unix::fs::symlink(&target_for_link, &sneaky_link).unwrap();
        }

        let summary =
            summarize_auto_save_dir(dir.path(), AutoSaveRetention::SevenDays, now).unwrap();
        assert_eq!(summary.total_files, 3);
        assert_eq!(summary.total_bytes, 20);
        assert_eq!(summary.expired_files, 2);
        assert_eq!(summary.expired_bytes, 15);

        let candidates = find_cleanup_candidates(
            dir.path(),
            AutoSaveCleanupScope::Expired(AutoSaveRetention::SevenDays),
            now,
        )
        .unwrap();
        assert_eq!(candidates.len(), 2);

        let report = execute_cleanup(
            dir.path(),
            AutoSaveCleanupScope::Expired(AutoSaveRetention::SevenDays),
            now,
        )
        .unwrap();
        assert_eq!(report.deleted_files, 2);
        assert_eq!(report.freed_bytes, 15);
        assert_eq!(report.failed_files, 0);

        // Expired auto-saves removed; everything else untouched!
        assert!(!expired_auto.exists());
        assert!(!expired_long.exists());
        assert!(fresh_auto.exists());
        assert!(manual_save.exists());
        assert!(user_file.exists());
        assert!(sneaky_subdir.is_dir());
        assert!(target_for_link.exists());
        #[cfg(unix)]
        {
            let sneaky_link = dir.path().join("Schim_auto_capture_20261201_222222.png");
            assert!(fs::symlink_metadata(&sneaky_link).is_ok());
        }

        // Cleanup All removes remaining fresh auto-save only.
        let report_all = execute_cleanup(dir.path(), AutoSaveCleanupScope::All, now).unwrap();
        assert_eq!(report_all.deleted_files, 1);
        assert!(!fresh_auto.exists());
        assert!(manual_save.exists());
        assert!(user_file.exists());
    }

    #[test]
    fn unique_allocation_deduplicates_collisions_and_matches_naming_rule() {
        let dir = TempDir::new("alloc");
        let stamp = compact_stamp_from_local("2026-12-18 21:58:46", SystemTime::now());
        assert_eq!(stamp, "20261218_215846");

        let (p1, _) = allocate_unique_auto_save_file(
            dir.path(),
            AutoSaveCaptureKind::Capture,
            &stamp,
            ScreenshotFormat::Png,
        )
        .unwrap();
        let (p2, _) = allocate_unique_auto_save_file(
            dir.path(),
            AutoSaveCaptureKind::Capture,
            &stamp,
            ScreenshotFormat::Png,
        )
        .unwrap();
        assert_ne!(p1, p2);
        assert!(is_auto_save_filename(
            p1.file_name().unwrap().to_str().unwrap()
        ));
        assert!(is_auto_save_filename(
            p2.file_name().unwrap().to_str().unwrap()
        ));
    }

    #[test]
    fn directory_conflict_detection_handles_existing_and_nonexistent_paths() {
        let dir = TempDir::new("conflict");
        let base = dir.path().to_path_buf();
        let with_dot = base.join(".");
        let with_parent = base.join("sub").join("..").join("");
        let child = base.join("AutoSave");
        let child_dup = base.join(".").join("AutoSave");

        assert!(paths_refer_to_same_dir(&base, &with_dot));
        assert!(paths_refer_to_same_dir(&base, &with_parent));
        assert!(!paths_refer_to_same_dir(&base, &child));
        assert!(paths_refer_to_same_dir(&child, &child_dup));
    }

    #[test]
    fn missing_dir_scans_empty_and_regular_file_returns_error() {
        let dir = TempDir::new("missing");
        let absent = dir.path().join("does-not-exist");
        assert!(scan_auto_save_dir(&absent).unwrap().is_empty());

        let file_path = dir.path().join("not_a_dir");
        fs::write(&file_path, b"hello").unwrap();
        assert!(scan_auto_save_dir(&file_path).is_err());
        assert!(validate_writable_directory(&file_path).is_err());
        assert!(validate_writable_directory(dir.path()).is_ok());
    }
}
