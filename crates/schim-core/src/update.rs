//! Zero-dependency update domain models, SemVer comparison, GitHub Releases JSON parser,
//! `SHA256SUMS.txt` parser, and FIPS 180-4 SHA-256 implementation.
//!
//! Unsigned Windows builds never auto-download or overwrite the running executable; they use a
//! manual GitHub Release download plus SHA-256 verification flow (`ManualDownload`).

use std::cmp::Ordering;
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::i18n::Locale;

/// Canonical GitHub repository used for release checks.
pub const GITHUB_REPO_OWNER: &str = "JeanAulis";
pub const GITHUB_REPO_NAME: &str = "Schim";
pub const GITHUB_RELEASES_API_URL: &str =
    "https://api.github.com/repos/JeanAulis/Schim/releases?per_page=20";
pub const GITHUB_FEEDBACK_URL: &str =
    "https://github.com/JeanAulis/Schim/issues/new?template=feedback.yml";
pub const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/JeanAulis/Schim/releases";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum UpdateParseError {
    #[error("invalid version string: {0}")]
    InvalidVersion(String),
    #[error("invalid JSON: {0}")]
    InvalidJson(String),
}

/// SemVer-compatible application version (e.g. `0.6.0`, `1.0.0-alpha.1`, `2.0.0-canary.20261225`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl AppVersion {
    pub fn parse(raw: &str) -> Result<Self, UpdateParseError> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        // Validate and drop optional build metadata (`+...`) per SemVer 2.0.0.
        let without_build = match stripped.split_once('+') {
            Some((before, build)) => {
                if !is_valid_build_metadata(build) {
                    return Err(UpdateParseError::InvalidVersion(raw.to_string()));
                }
                before
            }
            None => stripped,
        };
        let (core, prerelease) = match without_build.split_once('-') {
            Some((c, pre)) => {
                if !is_valid_prerelease(pre) {
                    return Err(UpdateParseError::InvalidVersion(raw.to_string()));
                }
                (c, Some(pre.to_string()))
            }
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parts
            .next()
            .ok_or_else(|| UpdateParseError::InvalidVersion(raw.to_string()))
            .and_then(|s| parse_core_component(s, raw))?;
        let minor = parts
            .next()
            .ok_or_else(|| UpdateParseError::InvalidVersion(raw.to_string()))
            .and_then(|s| parse_core_component(s, raw))?;
        let patch = match parts.next() {
            Some(s) => parse_core_component(s, raw)?,
            None => 0,
        };
        if parts.next().is_some() {
            return Err(UpdateParseError::InvalidVersion(raw.to_string()));
        }

        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }
}

fn is_numeric_ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_core_component(s: &str, raw: &str) -> Result<u64, UpdateParseError> {
    if !is_numeric_ident(s) || (s.len() > 1 && s.starts_with('0')) {
        return Err(UpdateParseError::InvalidVersion(raw.to_string()));
    }
    s.parse::<u64>()
        .map_err(|_| UpdateParseError::InvalidVersion(raw.to_string()))
}

fn is_valid_prerelease(pre: &str) -> bool {
    !pre.is_empty()
        && pre.split('.').all(|ident| {
            !ident.is_empty()
                && ident
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !(is_numeric_ident(ident) && ident.len() > 1 && ident.starts_with('0'))
        })
}

fn is_valid_build_metadata(build: &str) -> bool {
    !build.is_empty()
        && build.split('.').all(|ident| {
            !ident.is_empty()
                && ident
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn cmp_numeric_ident(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

impl FromStr for AppVersion {
    type Err = UpdateParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for AppVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.prerelease {
            Some(pre) => write!(f, "{}.{}.{}-{pre}", self.major, self.minor, self.patch),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl Ord for AppVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| {
                compare_prerelease(self.prerelease.as_deref(), other.prerelease.as_deref())
            })
    }
}

impl PartialOrd for AppVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater, // stable > prerelease
        (Some(_), None) => Ordering::Less,
        (Some(lhs), Some(rhs)) => {
            let mut li = lhs.split('.');
            let mut ri = rhs.split('.');
            loop {
                match (li.next(), ri.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(la), Some(rb)) => {
                        let ord = match (is_numeric_ident(la), is_numeric_ident(rb)) {
                            (true, true) => cmp_numeric_ident(la, rb),
                            (true, false) => Ordering::Less,
                            (false, true) => Ordering::Greater,
                            (false, false) => la.cmp(rb),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

/// Single downloadable file attached to a GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    /// Optional hex SHA-256 digest reported directly by GitHub (`"sha256:..."`).
    pub digest_sha256: Option<String>,
}

/// Parsed GitHub Release entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: AppVersion,
    pub name: String,
    pub html_url: String,
    pub body: String,
    pub published_at: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    /// Picks the best macOS `.dmg` asset for `arch` (`"aarch64"` or `"x86_64"`).
    pub fn macos_dmg_asset(&self, arch: &str) -> Option<&ReleaseAsset> {
        let dmgs: Vec<&ReleaseAsset> = self
            .assets
            .iter()
            .filter(|a| a.name.to_ascii_lowercase().ends_with(".dmg"))
            .collect();
        if dmgs.is_empty() {
            return None;
        }
        if let Some(universal) = dmgs
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains("universal"))
        {
            return Some(*universal);
        }
        let arch_aliases: &[&str] = match arch {
            "aarch64" | "arm64" => &["arm64", "aarch64"],
            "x86_64" | "amd64" => &["x86_64", "amd64", "intel"],
            other => &[other],
        };
        if let Some(matched) = dmgs.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            arch_aliases.iter().any(|k| lower.contains(k))
        }) {
            return Some(*matched);
        }
        Some(dmgs[0])
    }

    /// Finds the `SHA256SUMS.txt` asset URL if present.
    pub fn sha256sums_url(&self) -> Option<&str> {
        self.assets
            .iter()
            .find(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower == "sha256sums.txt" || lower == "sha256sums"
            })
            .map(|a| a.download_url.as_str())
    }
}

/// Manual Windows release assets advertised instead of in-app automatic installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualDownload {
    pub arch: Option<&'static str>,
    pub setup: bool,
    pub zip: bool,
    pub sums: bool,
}

/// Concrete update candidate ready to be displayed in UI and downloaded/installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub prerelease: bool,
    pub manual: Option<ManualDownload>,
    pub dmg_name: Option<String>,
    pub dmg_url: Option<String>,
    pub dmg_size: u64,
    pub sha256sums_url: Option<String>,
    pub asset_digest_sha256: Option<String>,
}

impl AvailableUpdate {
    pub fn from_release(release: &ReleaseInfo, arch: &str) -> Self {
        let dmg = release.macos_dmg_asset(arch);
        Self {
            version: release.version.to_string(),
            tag_name: release.tag_name.clone(),
            html_url: release.html_url.clone(),
            prerelease: release.prerelease || release.version.is_prerelease(),
            manual: None,
            dmg_name: dmg.map(|a| a.name.clone()),
            dmg_url: dmg.map(|a| a.download_url.clone()),
            dmg_size: dmg.map_or(0, |a| a.size),
            sha256sums_url: release.sha256sums_url().map(str::to_string),
            asset_digest_sha256: dmg.and_then(|a| a.digest_sha256.clone()),
        }
    }

    pub fn has_downloadable_dmg(&self) -> bool {
        self.manual.is_none() && self.dmg_url.is_some() && self.dmg_name.is_some()
    }
}

/// Live UI state of the Software Updates card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        latest_version: Option<String>,
    },
    Available(AvailableUpdate),
    Downloading {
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
    Failed {
        message: String,
        release_url: Option<String>,
    },
}

impl UpdateStatus {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Verifying { .. }
                | Self::Installing { .. }
        )
    }

    pub fn available(&self) -> Option<&AvailableUpdate> {
        match self {
            Self::Available(u) => Some(u),
            _ => None,
        }
    }

    pub fn release_url(&self) -> Option<&str> {
        match self {
            Self::Available(u) => Some(u.html_url.as_str()),
            Self::Failed { release_url, .. } => release_url.as_deref(),
            _ => None,
        }
    }
}

/// Outcome of comparing `releases` against `current`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseCheckResult<'a> {
    UpdateAvailable(&'a ReleaseInfo),
    UpToDate { latest: Option<&'a ReleaseInfo> },
}

/// Picks the newest eligible release and determines whether it is newer than `current`.
pub fn evaluate_releases<'a>(
    releases: &'a [ReleaseInfo],
    current: &AppVersion,
    include_prerelease: bool,
) -> ReleaseCheckResult<'a> {
    let latest = releases
        .iter()
        .filter(|r| !r.draft)
        .filter(|r| include_prerelease || (!r.prerelease && !r.version.is_prerelease()))
        .max_by(|a, b| a.version.cmp(&b.version));

    match latest {
        Some(rel) if rel.version > *current => ReleaseCheckResult::UpdateAvailable(rel),
        other => ReleaseCheckResult::UpToDate { latest: other },
    }
}

/// Compact persistent record written after an in-app update completes.
///
/// Intentionally stores only version identifiers and a read flag (never release notes body text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostUpdateRecord {
    pub previous_version: String,
    pub updated_version: String,
    #[serde(default)]
    pub shown: bool,
}

impl PostUpdateRecord {
    pub fn new_pending(previous: &AppVersion, updated: &AppVersion) -> Self {
        Self {
            previous_version: previous.to_string(),
            updated_version: updated.to_string(),
            shown: false,
        }
    }

    /// Returns `(previous, updated)` when both parse as SemVer and `previous < updated`.
    pub fn parsed_range(&self) -> Option<(AppVersion, AppVersion)> {
        let prev = AppVersion::parse(&self.previous_version).ok()?;
        let updated = AppVersion::parse(&self.updated_version).ok()?;
        (prev < updated).then_some((prev, updated))
    }

    /// Whether the app should automatically pop up the What's New panel when settings opens.
    pub fn should_auto_show(&self, running: &AppVersion) -> bool {
        if self.shown {
            return false;
        }
        matches!(
            self.parsed_range(),
            Some((prev, updated)) if prev < *running && *running == updated
        )
    }

    pub fn mark_shown(&mut self) {
        self.shown = true;
    }
}

/// Localized release notes for one version in an update range `(previous, updated]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReleaseNote {
    pub version: AppVersion,
    pub tag_name: String,
    pub title: String,
    pub prerelease: bool,
    pub notes: String,
}

/// Collects non-draft releases in `(previous, updated]` (including skipped versions and
/// prereleases), ordered from newest to oldest, with localized body extraction.
pub fn collect_release_notes(
    releases: &[ReleaseInfo],
    previous: &AppVersion,
    updated: &AppVersion,
    locale: Locale,
) -> Vec<VersionReleaseNote> {
    let mut matched: Vec<&ReleaseInfo> = releases
        .iter()
        .filter(|r| !r.draft && r.version > *previous && r.version <= *updated)
        .collect();
    matched.sort_by(|a, b| b.version.cmp(&a.version));
    matched
        .into_iter()
        .map(|r| {
            let title = if r.name.trim().is_empty() {
                r.tag_name.clone()
            } else {
                r.name.trim().to_string()
            };
            VersionReleaseNote {
                version: r.version.clone(),
                tag_name: r.tag_name.clone(),
                title,
                prerelease: r.prerelease || r.version.is_prerelease(),
                notes: extract_localized_release_notes(&r.body, locale),
            }
        })
        .collect()
}

/// Extracts the language section matching `locale` from a GitHub Release body.
///
/// Language sections are delimited strictly by level-2 headings starting with `## ` (exactly two
/// `#` characters followed by space); `###` subsection headings inside a section are preserved
/// verbatim. If the requested section (`## 中文` / `## English`) is absent or empty, falls back
/// to the trimmed full body.
pub fn extract_localized_release_notes(body: &str, locale: Locale) -> String {
    let mut in_target = false;
    let mut found_target = false;
    let mut section_lines: Vec<&str> = Vec::new();

    let body = body.trim_start_matches('\u{feff}');
    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            if in_target {
                break;
            }
            let heading = heading.trim();
            let matches = match locale {
                Locale::ZhHans => heading == "中文",
                Locale::En => heading.eq_ignore_ascii_case("English"),
            };
            if matches {
                in_target = true;
                found_target = true;
            }
            continue;
        }
        if in_target {
            section_lines.push(raw_line.trim_end());
        }
    }

    if found_target {
        let extracted = trim_blank_lines(&section_lines);
        if !extracted.is_empty() {
            return extracted;
        }
    }
    body.trim().to_string()
}

fn trim_blank_lines(lines: &[&str]) -> String {
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(start, |i| i + 1);
    lines[start..end].join("\n")
}

/// Parses a `SHA256SUMS.txt` file generated by `shasum -a 256` and returns the lowercase
/// 64-character hex digest for `filename`.
pub fn parse_sha256sums(content: &str, filename: &str) -> Option<String> {
    let target_basename = Path::new(filename)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim();
        if !is_valid_sha256_hex(hash) {
            continue;
        }
        // `shasum -a 256` binary mode prefixes the filename with `*`; also strip `./`.
        let entry_name = rest
            .strip_prefix('*')
            .unwrap_or(rest)
            .strip_prefix("./")
            .unwrap_or(rest.strip_prefix('*').unwrap_or(rest));
        let entry_basename = Path::new(entry_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(entry_name);
        if entry_name == filename || entry_basename == target_basename {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Validates a 64-character hex SHA-256 digest string.
pub fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Formats a byte count cleanly for UI labels (e.g. `"7.7 MB"`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// ── GitHub Releases JSON Parsing (Zero-Dependency RFC 8259) ─────────────────

/// Parses the JSON array returned by `/repos/{owner}/{repo}/releases`.
/// Releases with unparseable `tag_name` versions are skipped gracefully.
pub fn parse_github_releases_json(json: &str) -> Result<Vec<ReleaseInfo>, UpdateParseError> {
    let root = JsonParser::new(json).parse_root()?;
    let items = match root {
        JsonValue::Array(arr) => arr,
        JsonValue::Object(map) => {
            // GitHub API error object, e.g. `{"message": "API rate limit exceeded..."}`
            if let Some(msg) = obj_str(&map, "message") {
                return Err(UpdateParseError::InvalidJson(msg.to_string()));
            }
            return Err(UpdateParseError::InvalidJson(
                "expected a JSON array of releases".into(),
            ));
        }
        _ => {
            return Err(UpdateParseError::InvalidJson(
                "expected a JSON array of releases".into(),
            ));
        }
    };

    let mut out = Vec::new();
    for item in items {
        let JsonValue::Object(obj) = item else {
            continue;
        };
        let Some(tag_name) = obj_str(&obj, "tag_name") else {
            continue;
        };
        let Ok(version) = AppVersion::parse(tag_name) else {
            continue;
        };
        let name = obj_str(&obj, "name").unwrap_or(tag_name).to_string();
        let html_url = obj_str(&obj, "html_url")
            .unwrap_or(GITHUB_RELEASES_PAGE_URL)
            .to_string();
        let body = obj_str(&obj, "body").unwrap_or("").to_string();
        let published_at = obj_str(&obj, "published_at").unwrap_or("").to_string();
        let draft = obj_bool(&obj, "draft").unwrap_or(false);
        let prerelease = obj_bool(&obj, "prerelease").unwrap_or(false);

        let mut assets = Vec::new();
        if let Some(JsonValue::Array(raw_assets)) = obj_get(&obj, "assets") {
            for raw_asset in raw_assets {
                let JsonValue::Object(aobj) = raw_asset else {
                    continue;
                };
                let (Some(aname), Some(aurl)) =
                    (obj_str(aobj, "name"), obj_str(aobj, "browser_download_url"))
                else {
                    continue;
                };
                let size = obj_u64(aobj, "size").unwrap_or(0);
                let digest_sha256 = obj_str(aobj, "digest")
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .filter(|h| is_valid_sha256_hex(h))
                    .map(|h| h.to_ascii_lowercase());
                assets.push(ReleaseAsset {
                    name: aname.to_string(),
                    download_url: aurl.to_string(),
                    size,
                    digest_sha256,
                });
            }
        }

        out.push(ReleaseInfo {
            tag_name: tag_name.to_string(),
            version,
            name,
            html_url,
            body,
            published_at,
            draft,
            prerelease,
            assets,
        });
    }

    Ok(out)
}

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

fn obj_get<'a>(obj: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn obj_str<'a>(obj: &'a [(String, JsonValue)], key: &str) -> Option<&'a str> {
    match obj_get(obj, key) {
        Some(JsonValue::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn obj_bool(obj: &[(String, JsonValue)], key: &str) -> Option<bool> {
    match obj_get(obj, key) {
        Some(JsonValue::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn obj_u64(obj: &[(String, JsonValue)], key: &str) -> Option<u64> {
    match obj_get(obj, key) {
        Some(JsonValue::Number(s)) => s.parse::<u64>().ok(),
        _ => None,
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    const MAX_DEPTH: usize = 64;

    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn parse_root(mut self) -> Result<JsonValue, UpdateParseError> {
        self.skip_ws();
        let val = self.parse_value()?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(self.err("trailing characters after JSON root"));
        }
        Ok(val)
    }

    fn err(&self, msg: &str) -> UpdateParseError {
        UpdateParseError::InvalidJson(format!("{msg} at byte {}", self.pos))
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, UpdateParseError> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match b {
            b'"' => self.parse_string().map(JsonValue::String),
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b't' => self.expect_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.expect_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.expect_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err("unexpected token")),
        }
    }

    fn expect_literal(
        &mut self,
        lit: &[u8],
        val: JsonValue,
    ) -> Result<JsonValue, UpdateParseError> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, UpdateParseError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("invalid number")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("invalid fractional number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("invalid exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.err("non-utf8 number"))?;
        Ok(JsonValue::Number(s.to_string()))
    }

    fn parse_string(&mut self) -> Result<String, UpdateParseError> {
        if self.peek() != Some(b'"') {
            return Err(self.err("expected '\"'"));
        }
        self.pos += 1;
        let mut out = String::new();
        let mut chunk_start = self.pos;

        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                let tail = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| self.err("invalid utf-8 in string"))?;
                out.push_str(tail);
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                let prefix = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| self.err("invalid utf-8 in string"))?;
                out.push_str(prefix);
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(self.err("unterminated escape"));
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err(self.err("missing low surrogate"));
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(self.err("invalid low surrogate"));
                            }
                            let scalar = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            let ch = char::from_u32(scalar)
                                .ok_or_else(|| self.err("invalid unicode scalar"))?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| self.err("invalid unicode escape"))?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(self.err("invalid escape sequence")),
                }
                chunk_start = self.pos;
            } else if b < 0x20 {
                return Err(self.err("unescaped control character in string"));
            } else {
                self.pos += 1;
            }
        }
        Err(self.err("unterminated string"))
    }

    fn parse_hex4(&mut self) -> Result<u16, UpdateParseError> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(self.err("truncated unicode escape"));
        };
        let s = std::str::from_utf8(slice).map_err(|_| self.err("invalid unicode escape"))?;
        let val = u16::from_str_radix(s, 16).map_err(|_| self.err("invalid hex in \\u escape"))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_array(&mut self) -> Result<JsonValue, UpdateParseError> {
        self.depth += 1;
        if self.depth > Self::MAX_DEPTH {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, UpdateParseError> {
        self.depth += 1;
        if self.depth > Self::MAX_DEPTH {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.pos += 1; // '{'
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            pairs.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Object(pairs));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }
}

// ── Pure-Rust Streaming SHA-256 (FIPS 180-4) ────────────────────────────────

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming SHA-256 hasher with zero external dependencies.
#[derive(Debug, Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);

        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }

        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }

        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;

        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf.fill(0);
            self.buf_len = 0;
        } else {
            self.buf[self.buf_len..56].fill(0);
        }

        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        let digest = self.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        let (chunks, _) = block.as_chunks::<4>();
        for (i, chunk) in chunks.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

/// Computes the lowercase hex SHA-256 digest of a file on disk using a 64 KiB streaming buffer.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_parsing_and_semver_ordering() {
        let v030_pre = AppVersion::parse("v0.3.0-pre").unwrap();
        let v030 = AppVersion::parse("0.3.0").unwrap();
        let v040 = AppVersion::parse("v0.4.0").unwrap();
        let v040_rc1 = AppVersion::parse("v0.4.0-rc.1").unwrap();
        let v040_rc2 = AppVersion::parse("v0.4.0-rc.2").unwrap();
        let v040_rc10 = AppVersion::parse("v0.4.0-rc.10").unwrap();

        assert!(v030_pre.is_prerelease());
        assert!(!v030.is_prerelease());
        assert!(v030 > v030_pre);
        assert!(v040 > v030);
        assert!(v040 > v040_rc10);
        assert!(v040_rc2 > v040_rc1);
        assert!(v040_rc10 > v040_rc2);
        assert_eq!(v030_pre.to_string(), "0.3.0-pre");
        assert!(AppVersion::parse("not-a-version").is_err());
    }

    #[test]
    fn parse_real_github_releases_payload_and_filter_prerelease() {
        let payload = r#"[
            {
                "tag_name": "v0.6.0-pre",
                "name": "v0.6.0-pre",
                "html_url": "https://github.com/JeanAulis/Schim/releases/tag/v0.6.0-pre",
                "draft": false,
                "prerelease": true,
                "published_at": "2026-12-12T00:00:00Z",
                "body": "Preview release\n\u2728 New feature",
                "assets": [
                    {
                        "name": "Schim-0.6.0-pre-macos-universal.dmg",
                        "size": 8100000,
                        "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                        "browser_download_url": "https://example.com/Schim-0.6.0-pre-macos-universal.dmg"
                    },
                    {
                        "name": "SHA256SUMS.txt",
                        "size": 98,
                        "browser_download_url": "https://example.com/SHA256SUMS.txt"
                    }
                ]
            },
            {
                "tag_name": "v0.5.1",
                "name": "v0.5.1",
                "html_url": "https://github.com/JeanAulis/Schim/releases/tag/v0.5.1",
                "draft": false,
                "prerelease": false,
                "published_at": "2026-12-10T00:00:00Z",
                "body": "Bug fixes",
                "assets": [
                    {
                        "name": "Schim-0.5.1-macos-universal.dmg",
                        "size": 8087475,
                        "browser_download_url": "https://example.com/Schim-0.5.1-macos-universal.dmg"
                    },
                    {
                        "name": "SHA256SUMS.txt",
                        "size": 94,
                        "browser_download_url": "https://example.com/SHA256SUMS-0.5.1.txt"
                    }
                ]
            },
            {
                "tag_name": "v0.9.0",
                "name": "Draft",
                "html_url": "https://github.com/JeanAulis/Schim/releases/tag/v0.9.0",
                "draft": true,
                "prerelease": false,
                "assets": []
            }
        ]"#;

        let releases = parse_github_releases_json(payload).unwrap();
        assert_eq!(releases.len(), 3);

        let cur = AppVersion::parse("0.5.0").unwrap();
        match evaluate_releases(&releases, &cur, false) {
            ReleaseCheckResult::UpdateAvailable(rel) => {
                assert_eq!(rel.tag_name, "v0.5.1");
                let avail = AvailableUpdate::from_release(rel, "aarch64");
                assert_eq!(
                    avail.dmg_name.as_deref(),
                    Some("Schim-0.5.1-macos-universal.dmg")
                );
                assert_eq!(
                    avail.sha256sums_url.as_deref(),
                    Some("https://example.com/SHA256SUMS-0.5.1.txt")
                );
            }
            other => panic!("expected v0.5.1 update, got {other:?}"),
        }

        match evaluate_releases(&releases, &cur, true) {
            ReleaseCheckResult::UpdateAvailable(rel) => {
                assert_eq!(rel.tag_name, "v0.6.0-pre");
                let avail = AvailableUpdate::from_release(rel, "aarch64");
                assert!(avail.prerelease);
                assert_eq!(
                    avail.asset_digest_sha256.as_deref(),
                    Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
                );
            }
            other => panic!("expected v0.6.0-pre update, got {other:?}"),
        }

        let already_latest = AppVersion::parse("0.6.0").unwrap();
        assert!(matches!(
            evaluate_releases(&releases, &already_latest, true),
            ReleaseCheckResult::UpToDate { .. }
        ));
    }

    #[test]
    fn parse_sha256sums_formats() {
        let sums = "9a992d2550305cd7064db82e01939fb77ee689ec7cae163c62231730422177b0  Schim-0.4.0-macos-universal.dmg\n\
                    ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789 *./Schim-0.5.0-macos-arm64.dmg\n";
        assert_eq!(
            parse_sha256sums(sums, "Schim-0.4.0-macos-universal.dmg").as_deref(),
            Some("9a992d2550305cd7064db82e01939fb77ee689ec7cae163c62231730422177b0")
        );
        assert_eq!(
            parse_sha256sums(sums, "Schim-0.5.0-macos-arm64.dmg").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_sha256sums(sums, "missing.dmg"), None);
    }

    #[test]
    fn sha256_nist_test_vectors() {
        let mut h = Sha256::new();
        h.update(b"");
        assert_eq!(
            h.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut h = Sha256::new();
        h.update(b"abcdbcdecdefdefgefghfghighij");
        h.update(b"hijkijkljklmklmnlmnomnopnopq");
        assert_eq!(
            h.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let mut h = Sha256::new();
        for _ in 0..1000 {
            h.update(&[b'a'; 1000]);
        }
        assert_eq!(
            h.finalize_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    fn mk_release(tag: &str, name: &str, draft: bool, prerelease: bool, body: &str) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.into(),
            version: AppVersion::parse(tag).unwrap(),
            name: name.into(),
            html_url: format!("https://github.com/JeanAulis/Schim/releases/tag/{tag}"),
            body: body.into(),
            published_at: "2026-12-13T00:00:00Z".into(),
            draft,
            prerelease,
            assets: Vec::new(),
        }
    }

    #[test]
    fn extract_localized_release_notes_splits_h2_preserves_h3_and_falls_back() {
        let bilingual = "\
## 中文
### 新增
- 支持导出 JPEG 格式
### 修复
- 修复截图卡顿
### 优化
- 降低内存占用

## English
### New
- Added JPEG export format
### Fixed
- Fixed capture stutter
### Changed
- Reduced memory usage
";
        let zh = extract_localized_release_notes(bilingual, Locale::ZhHans);
        assert!(zh.starts_with("### 新增\n- 支持导出 JPEG 格式"));
        assert!(zh.contains("### 修复\n- 修复截图卡顿"));
        assert!(zh.contains("### 优化\n- 降低内存占用"));
        assert!(!zh.contains("## English"));
        assert!(!zh.contains("Added JPEG"));

        let en = extract_localized_release_notes(bilingual, Locale::En);
        assert!(en.starts_with("### New\n- Added JPEG export format"));
        assert!(en.contains("### Fixed\n- Fixed capture stutter"));
        assert!(en.contains("### Changed\n- Reduced memory usage"));
        assert!(!en.contains("## 中文"));
        assert!(!en.contains("支持导出"));

        // Missing requested language section falls back to full body.
        let zh_only = "## 中文\n### 新增\n- 仅中文说明\n";
        assert_eq!(
            extract_localized_release_notes(zh_only, Locale::En),
            zh_only.trim()
        );

        // Legacy GitHub auto-generated English body without language sections falls back verbatim.
        let legacy = "## What's Changed\n* Fix crash by @user in #12\n\n**Full Changelog**: https://example.com";
        assert_eq!(
            extract_localized_release_notes(legacy, Locale::ZhHans),
            legacy
        );
        assert_eq!(extract_localized_release_notes(legacy, Locale::En), legacy);
    }

    #[test]
    fn edited_notes_accept_bom_crlf_and_fall_back_for_empty_section() {
        let body = "\u{feff}## 中文\r\n### 修复\r\n- 设置\r\n## English\r\n";
        assert_eq!(
            extract_localized_release_notes(body, Locale::ZhHans),
            "### 修复\n- 设置"
        );
        assert_eq!(
            extract_localized_release_notes(body, Locale::En),
            body.trim_start_matches('\u{feff}').trim()
        );
    }

    #[test]
    fn collect_release_notes_aggregates_skipped_and_prerelease_versions_newest_first() {
        let releases = vec![
            mk_release("v0.5.0", "v0.5.0", false, false, "old baseline"),
            mk_release(
                "v0.5.1",
                "Schim v0.5.1",
                false,
                false,
                "## What's Changed\n* Legacy English release",
            ),
            mk_release(
                "v0.5.2-rc.1",
                "v0.5.2-rc.1",
                false,
                true,
                "## 中文\n### 新增\n- 预发布特性\n\n## English\n### New\n- Preview feature",
            ),
            mk_release(
                "v0.5.2",
                "",
                false,
                false,
                "## 中文\n### 修复\n- 正式版修复\n\n## English\n### Fixed\n- Stable fix",
            ),
            mk_release("v0.5.2-draft", "Draft", true, false, "draft ignored"),
            mk_release(
                "v0.5.3-rc.1",
                "Schim v0.5.3-rc.1",
                false,
                true,
                "## 中文\n### 优化\n- 目标预发布\n\n## English\n### Changed\n- Target rc",
            ),
            mk_release("v0.6.0", "v0.6.0", false, false, "newer than target"),
        ];

        let prev = AppVersion::parse("0.5.0").unwrap();
        let target = AppVersion::parse("0.5.3-rc.1").unwrap();

        let zh_notes = collect_release_notes(&releases, &prev, &target, Locale::ZhHans);
        let tags: Vec<&str> = zh_notes.iter().map(|n| n.tag_name.as_str()).collect();
        assert_eq!(tags, vec!["v0.5.3-rc.1", "v0.5.2", "v0.5.2-rc.1", "v0.5.1"]);
        assert_eq!(zh_notes[0].title, "Schim v0.5.3-rc.1");
        assert!(zh_notes[0].prerelease);
        assert_eq!(zh_notes[0].notes, "### 优化\n- 目标预发布");
        // Empty release name falls back to tag_name.
        assert_eq!(zh_notes[1].title, "v0.5.2");
        assert!(!zh_notes[1].prerelease);
        assert_eq!(zh_notes[1].notes, "### 修复\n- 正式版修复");
        assert!(zh_notes[2].prerelease);
        assert_eq!(zh_notes[2].notes, "### 新增\n- 预发布特性");
        // Legacy format without `## 中文` falls back to original body.
        assert_eq!(
            zh_notes[3].notes,
            "## What's Changed\n* Legacy English release"
        );
    }

    #[test]
    fn post_update_record_roundtrip_and_shown_flag() {
        let prev = AppVersion::parse("0.5.1").unwrap();
        let target = AppVersion::parse("0.5.3-rc.1").unwrap();
        let mut record = PostUpdateRecord::new_pending(&prev, &target);

        // Only triggers when actually running the updated version and not yet shown.
        assert!(!record.should_auto_show(&prev));
        assert!(record.should_auto_show(&target));

        let serialized = toml::to_string_pretty(&record).unwrap();
        assert!(serialized.contains("previous_version = \"0.5.1\""));
        assert!(serialized.contains("updated_version = \"0.5.3-rc.1\""));
        assert!(serialized.contains("shown = false"));

        let mut parsed: PostUpdateRecord = toml::from_str(&serialized).unwrap();
        assert_eq!(parsed, record);

        record.mark_shown();
        parsed.mark_shown();
        assert!(!record.should_auto_show(&target));
        assert!(record.parsed_range().is_some());
        let saved_read = toml::to_string_pretty(&parsed).unwrap();
        let reloaded: PostUpdateRecord = toml::from_str(&saved_read).unwrap();
        assert!(reloaded.shown);
        assert!(!reloaded.should_auto_show(&target));
    }

    #[test]
    fn semver_prerelease_ordering_covers_all_channels_and_boundaries() {
        let ordered = [
            "0.6.0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.2",
            "1.0.0-alpha.10",
            "1.0.0-alpha.1-a",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.1",
            "1.0.0-beta.3",
            "1.0.0-beta.11",
            "1.0.0-canary.20261224",
            "1.0.0-canary.20261225",
            "1.0.0-canary.20261225.1",
            "1.0.0-dev",
            "1.0.0-dev.1",
            "1.0.0-dev.2",
            "1.0.0-dev.10",
            "1.0.0-dev.a",
            "1.0.0-nightly.20261225",
            "1.0.0-preview.1",
            "1.0.0-preview.2",
            "1.0.0-rc.1",
            "1.0.0-rc.2",
            "1.0.0-rc.10",
            "1.0.0",
            "2.0.0-canary.20261225",
            "2.0.0",
        ];
        let parsed: Vec<AppVersion> = ordered
            .iter()
            .map(|raw| AppVersion::parse(raw).unwrap_or_else(|e| panic!("parse {raw}: {e}")))
            .collect();

        for (i, a) in parsed.iter().enumerate() {
            assert_eq!(a.cmp(a), Ordering::Equal);
            for (j, b) in parsed.iter().enumerate() {
                assert_eq!(
                    a.cmp(b),
                    i.cmp(&j),
                    "expected {} {:?} {}",
                    ordered[i],
                    i.cmp(&j),
                    ordered[j]
                );
            }
        }

        // Numeric identifiers exceeding u64::MAX still compare numerically.
        let big_a = AppVersion::parse("1.0.0-nightly.99999999999999999999").unwrap();
        let big_b = AppVersion::parse("1.0.0-nightly.100000000000000000000").unwrap();
        assert!(big_a < big_b);

        // Build metadata is ignored in precedence and equality.
        let meta_a = AppVersion::parse("v1.0.0-alpha.1+build.001").unwrap();
        let meta_b = AppVersion::parse("1.0.0-alpha.1+sha.abc123").unwrap();
        let plain = AppVersion::parse("1.0.0-alpha.1").unwrap();
        assert_eq!(meta_a, meta_b);
        assert_eq!(meta_a, plain);
        assert_eq!(meta_a.cmp(&meta_b), Ordering::Equal);

        // Leading zero in alphanumeric identifier is valid per SemVer 2.0.0.
        assert!(AppVersion::parse("1.0.0-01a").is_ok());
        assert!(AppVersion::parse("1.0.0-0.3.7").is_ok());

        // Malformed SemVer strings are rejected.
        for bad in [
            "",
            "not-a-version",
            "01.0.0",
            "1.01.0",
            "1.0.01",
            "+1.0.0",
            "1.0.0-",
            "1.0.0-alpha.",
            "1.0.0-.alpha",
            "1.0.0-alpha..1",
            "1.0.0-alpha.01",
            "1.0.0-alpha 1",
            "1.0.0-alpha/1",
            "1.0.0+",
            "1.0.0+a+b",
            "1.0.0+a..b",
            "1.0.0.0",
        ] {
            assert!(
                AppVersion::parse(bad).is_err(),
                "expected invalid version to fail: {bad:?}"
            );
        }
    }

    #[test]
    fn stable_channel_isolates_all_prerelease_channels_and_mismarked_tags() {
        let mut releases = vec![
            mk_release("v0.6.0", "Schim v0.6.0", false, false, "stable"),
            // Intentionally mark prerelease=false on some SemVer prerelease tags to verify
            // version-based isolation still protects stable users.
            mk_release("v1.0.0-dev", "v1.0.0-dev", false, false, "dev"),
            mk_release(
                "v1.0.0-nightly.20261225",
                "v1.0.0-nightly.20261225",
                false,
                true,
                "nightly",
            ),
            mk_release(
                "v2.0.0-canary.20261225",
                "v2.0.0-canary.20261225",
                false,
                false,
                "canary",
            ),
            mk_release("v1.0.0-alpha.1", "v1.0.0-alpha.1", false, true, "alpha 1"),
            mk_release("v1.0.0-alpha.2", "v1.0.0-alpha.2", false, true, "alpha 2"),
            mk_release("v1.0.0-beta.3", "v1.0.0-beta.3", false, true, "beta 3"),
            mk_release(
                "v1.0.0-preview.1",
                "v1.0.0-preview.1",
                false,
                true,
                "preview 1",
            ),
            mk_release("v1.0.0-rc.1", "v1.0.0-rc.1", false, true, "rc 1"),
            // Tag without prerelease suffix but flagged prerelease on GitHub must also be isolated.
            mk_release("v1.1.0", "v1.1.0", false, true, "github-flagged prerelease"),
        ];

        // Stable user on 0.6.0 with include_prerelease=false must NOT be pushed any prerelease.
        let stable_060 = AppVersion::parse("0.6.0").unwrap();
        match evaluate_releases(&releases, &stable_060, false) {
            ReleaseCheckResult::UpToDate { latest } => {
                assert_eq!(latest.map(|r| r.tag_name.as_str()), Some("v0.6.0"));
            }
            other => panic!("stable user must not receive prereleases, got {other:?}"),
        }

        // Older stable user on 0.5.0 with include_prerelease=false only receives stable 0.6.0.
        let stable_050 = AppVersion::parse("0.5.0").unwrap();
        match evaluate_releases(&releases, &stable_050, false) {
            ReleaseCheckResult::UpdateAvailable(rel) => assert_eq!(rel.tag_name, "v0.6.0"),
            other => panic!("expected stable v0.6.0, got {other:?}"),
        }

        // Prerelease user on 1.0.0-alpha.1 with include_prerelease=false neither receives
        // 1.0.0-alpha.2 nor downgrades to 0.6.0.
        let alpha_1 = AppVersion::parse("1.0.0-alpha.1").unwrap();
        assert!(matches!(
            evaluate_releases(&releases, &alpha_1, false),
            ReleaseCheckResult::UpToDate { .. }
        ));

        // Opt-in user (include_prerelease=true) receives the highest SemVer release.
        match evaluate_releases(&releases, &alpha_1, true) {
            ReleaseCheckResult::UpdateAvailable(rel) => {
                assert_eq!(rel.tag_name, "v2.0.0-canary.20261225");
                assert!(AvailableUpdate::from_release(rel, "aarch64").prerelease);
            }
            other => panic!("expected v2.0.0-canary.20261225, got {other:?}"),
        }

        // Once stable v1.0.0 is published, both 0.6.0 and 1.0.0-alpha.1 on stable channel upgrade to it.
        releases.push(mk_release("v1.0.0", "Schim v1.0.0", false, false, "GA"));
        match evaluate_releases(&releases, &stable_060, false) {
            ReleaseCheckResult::UpdateAvailable(rel) => assert_eq!(rel.tag_name, "v1.0.0"),
            other => panic!("expected stable v1.0.0 for 0.6.0, got {other:?}"),
        }
        match evaluate_releases(&releases, &alpha_1, false) {
            ReleaseCheckResult::UpdateAvailable(rel) => assert_eq!(rel.tag_name, "v1.0.0"),
            other => panic!("expected stable v1.0.0 for 1.0.0-alpha.1, got {other:?}"),
        }

        // When only prereleases exist, stable channel reports UpToDate { latest: None }.
        let prerelease_only = vec![
            mk_release("v1.0.0-alpha.1", "v1.0.0-alpha.1", false, true, "alpha"),
            mk_release("v1.0.0-beta.1", "v1.0.0-beta.1", false, false, "beta"),
        ];
        assert_eq!(
            evaluate_releases(&prerelease_only, &stable_060, false),
            ReleaseCheckResult::UpToDate { latest: None }
        );
    }

    #[test]
    fn sha256sums_handles_prerelease_artifact_names() {
        let sums = "\
1111111111111111111111111111111111111111111111111111111111111111  Schim-1.0.0-alpha.1-macos-universal.dmg
2222222222222222222222222222222222222222222222222222222222222222  Schim-2.0.0-canary.20261225-macos-universal.dmg
3333333333333333333333333333333333333333333333333333333333333333  Schim-1.0.0-preview.1-windows-x64-setup.exe
";
        assert_eq!(
            parse_sha256sums(sums, "Schim-1.0.0-alpha.1-macos-universal.dmg").as_deref(),
            Some("1111111111111111111111111111111111111111111111111111111111111111")
        );
        assert_eq!(
            parse_sha256sums(sums, "Schim-2.0.0-canary.20261225-macos-universal.dmg").as_deref(),
            Some("2222222222222222222222222222222222222222222222222222222222222222")
        );
        assert_eq!(
            parse_sha256sums(sums, "Schim-1.0.0-preview.1-windows-x64-setup.exe").as_deref(),
            Some("3333333333333333333333333333333333333333333333333333333333333333")
        );
    }
}
