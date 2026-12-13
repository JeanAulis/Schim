//! Platform-independent optional downloadable component registry, state machine,
//! and user-confirmation prompt model.
//!
//! Optional components are NEVER downloaded automatically: a feature probes installation
//! status on demand and presents a [`ComponentPrompt`] if the component is missing. Only
//! explicit user confirmation transitions a component into [`ComponentStatus::Installing`].

use std::collections::HashMap;
use std::path::{Component, Path};

use crate::i18n;
use crate::update::{format_bytes, is_valid_sha256_hex};

/// Reference to a localized string in [`i18n::Strings`] paired with its stable key name.
#[derive(Clone, Copy)]
pub struct ComponentText {
    pub key: &'static str,
    pub resolve: fn(&i18n::Strings) -> &'static str,
}

impl ComponentText {
    pub const fn new(key: &'static str, resolve: fn(&i18n::Strings) -> &'static str) -> Self {
        Self { key, resolve }
    }

    pub fn text(self) -> &'static str {
        (self.resolve)(i18n::t())
    }
}

impl std::fmt::Debug for ComponentText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComponentText")
            .field("key", &self.key)
            .finish()
    }
}

/// Static metadata describing a single optional downloadable component.
#[derive(Debug, Clone, Copy)]
pub struct ComponentDescriptor {
    /// Stable identifier (e.g. `"rapidocr-ppocrv4"`).
    pub id: &'static str,
    /// Localized display name.
    pub name: ComponentText,
    /// Localized short explanation of what this component enables.
    pub purpose: ComponentText,
    /// Estimated download size in bytes shown to the user before downloading.
    pub estimated_size_bytes: u64,
    /// Whether Schim needs to restart after installing this component.
    pub requires_restart: bool,
    /// HTTPS download URL for the component payload.
    pub download_url: &'static str,
    /// Expected lowercase/uppercase 64-character hex SHA-256 digest.
    pub expected_sha256: &'static str,
    /// Relative path inside the app's optional-components directory where the payload lands.
    pub install_rel_path: &'static str,
}

impl ComponentDescriptor {
    pub fn display_name(&self) -> &'static str {
        self.name.text()
    }

    pub fn purpose_text(&self) -> &'static str {
        self.purpose.text()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("component id must not be empty".into());
        }
        validate_install_rel_path(self.install_rel_path)?;
        if !is_valid_sha256_hex(self.expected_sha256) {
            return Err(format!(
                "component '{}' has an invalid SHA-256 digest",
                self.id
            ));
        }
        Ok(())
    }
}

/// Ensures `rel_path` is a safe relative path that cannot escape the components directory.
pub fn validate_install_rel_path(rel_path: &str) -> Result<&Path, String> {
    if rel_path.trim().is_empty() {
        return Err("component install path must not be empty".into());
    }
    let path = Path::new(rel_path);
    if path.is_absolute() {
        return Err(format!(
            "component install path must be relative: {rel_path}"
        ));
    }
    let mut normal_segments = 0usize;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => normal_segments += 1,
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(format!(
                    "component install path contains forbidden segment: {rel_path}"
                ));
            }
        }
    }
    if normal_segments == 0 {
        return Err(format!(
            "component install path has no filename: {rel_path}"
        ));
    }
    Ok(path)
}

/// Live installation state of an optional component.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ComponentStatus {
    #[default]
    Unknown,
    NotInstalled,
    Installed,
    Installing {
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Failed {
        reason: String,
    },
}

impl ComponentStatus {
    pub fn is_installed(&self) -> bool {
        matches!(self, Self::Installed)
    }

    pub fn is_installing(&self) -> bool {
        matches!(self, Self::Installing { .. })
    }

    pub fn can_install(&self) -> bool {
        matches!(
            self,
            Self::Unknown | Self::NotInstalled | Self::Failed { .. }
        )
    }

    pub fn failure_reason(&self) -> Option<&str> {
        match self {
            Self::Failed { reason } => Some(reason.as_str()),
            _ => None,
        }
    }
}

/// Read-only view combining a registered descriptor and its current status for UI rendering.
#[derive(Debug, Clone, Copy)]
pub struct ComponentStateView<'a> {
    pub descriptor: &'a ComponentDescriptor,
    pub status: &'a ComponentStatus,
}

/// User choice returned by the unified missing-component prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentPromptAction {
    Download,
    Later,
    OpenSettings,
}

/// Localized content for the unified prompt shown when a feature needs a missing component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentPrompt {
    pub component_id: String,
    pub title: String,
    pub message: String,
    pub download_label: String,
    pub later_label: String,
    pub open_settings_label: String,
    pub estimated_size_bytes: u64,
    pub requires_restart: bool,
}

impl ComponentPrompt {
    pub fn for_descriptor(desc: &ComponentDescriptor) -> Self {
        let t = i18n::t();
        let name = desc.display_name();
        let size = format_bytes(desc.estimated_size_bytes);
        let title = i18n::fill(t.comp_prompt_title, &[&name]);
        let mut message = i18n::fill(t.comp_prompt_body, &[&desc.purpose_text(), &size]);
        if desc.requires_restart {
            message.push('\n');
            message.push_str(t.comp_prompt_restart_note);
        }
        Self {
            component_id: desc.id.to_string(),
            title,
            message,
            download_label: t.comp_btn_download.to_string(),
            later_label: t.comp_btn_later.to_string(),
            open_settings_label: t.comp_btn_open_settings.to_string(),
            estimated_size_bytes: desc.estimated_size_bytes,
            requires_restart: desc.requires_restart,
        }
    }
}

/// Registry of optional downloadable components supported by this build.
#[derive(Debug, Clone, Default)]
pub struct ComponentRegistry {
    descriptors: Vec<ComponentDescriptor>,
}

impl ComponentRegistry {
    /// Built-in component registry for the current build.
    ///
    /// On macOS, all current capabilities (capture, Vision OCR, VideoToolbox recording) rely on
    /// native system frameworks, so no optional downloads are registered yet.
    pub fn builtin() -> Self {
        Self {
            descriptors: Vec::new(),
        }
    }

    pub fn with_descriptors(descriptors: Vec<ComponentDescriptor>) -> Self {
        Self { descriptors }
    }

    pub fn all(&self) -> &[ComponentDescriptor] {
        &self.descriptors
    }

    pub fn is_empty(&self) -> bool {
        self.descriptors.is_empty()
    }

    pub fn len(&self) -> usize {
        self.descriptors.len()
    }

    pub fn find(&self, id: &str) -> Option<&ComponentDescriptor> {
        self.descriptors.iter().find(|d| d.id == id)
    }

    pub fn get(&self, index: usize) -> Option<&ComponentDescriptor> {
        self.descriptors.get(index)
    }
}

/// Platform-independent state coordinator for optional component probing, prompting,
/// and user-confirmed installation progress.
#[derive(Debug, Clone)]
pub struct ComponentFlow {
    registry: ComponentRegistry,
    statuses: HashMap<&'static str, ComponentStatus>,
}

impl ComponentFlow {
    pub fn new(registry: ComponentRegistry) -> Self {
        let statuses = registry
            .all()
            .iter()
            .map(|d| (d.id, ComponentStatus::Unknown))
            .collect();
        Self { registry, statuses }
    }

    pub fn registry(&self) -> &ComponentRegistry {
        &self.registry
    }

    pub fn status(&self, id: &str) -> ComponentStatus {
        self.statuses.get(id).cloned().unwrap_or_default()
    }

    pub fn snapshots(&self) -> Vec<ComponentStateView<'_>> {
        static UNKNOWN: ComponentStatus = ComponentStatus::Unknown;
        self.registry
            .all()
            .iter()
            .map(|descriptor| ComponentStateView {
                descriptor,
                status: self.statuses.get(descriptor.id).unwrap_or(&UNKNOWN),
            })
            .collect()
    }

    /// Probes every registered component on demand, skipping any currently installing.
    pub fn probe_all<F>(&mut self, mut probe: F)
    where
        F: FnMut(&ComponentDescriptor) -> Result<bool, String>,
    {
        for desc in self.registry.all() {
            if self
                .statuses
                .get(desc.id)
                .is_some_and(ComponentStatus::is_installing)
            {
                continue;
            }
            let next = match probe(desc) {
                Ok(true) => ComponentStatus::Installed,
                Ok(false) => ComponentStatus::NotInstalled,
                Err(_) => ComponentStatus::Unknown,
            };
            self.statuses.insert(desc.id, next);
        }
    }

    /// Probes a single component and returns a [`ComponentPrompt`] if it is not installed yet.
    ///
    /// Returns `Ok(None)` when the component is already installed. Never starts a download.
    pub fn check_or_build_prompt<F>(
        &mut self,
        id: &str,
        mut probe: F,
    ) -> Result<Option<ComponentPrompt>, String>
    where
        F: FnMut(&ComponentDescriptor) -> Result<bool, String>,
    {
        let desc = *self
            .registry
            .find(id)
            .ok_or_else(|| format!("unknown optional component: {id}"))?;
        if !self
            .statuses
            .get(desc.id)
            .is_some_and(ComponentStatus::is_installing)
        {
            match probe(&desc) {
                Ok(true) => {
                    self.statuses.insert(desc.id, ComponentStatus::Installed);
                    return Ok(None);
                }
                Ok(false) => {
                    self.statuses.insert(desc.id, ComponentStatus::NotInstalled);
                }
                Err(reason) => {
                    self.statuses
                        .insert(desc.id, ComponentStatus::Failed { reason });
                }
            }
        }
        Ok(Some(ComponentPrompt::for_descriptor(&desc)))
    }

    /// Transitions a component into [`ComponentStatus::Installing`] after explicit user approval.
    pub fn begin_user_confirmed_install(
        &mut self,
        id: &str,
    ) -> Result<ComponentDescriptor, String> {
        let desc = *self
            .registry
            .find(id)
            .ok_or_else(|| format!("unknown optional component: {id}"))?;
        desc.validate()?;
        if self
            .statuses
            .get(desc.id)
            .is_some_and(ComponentStatus::is_installing)
        {
            return Err(format!("component '{}' is already installing", desc.id));
        }
        self.statuses.insert(
            desc.id,
            ComponentStatus::Installing {
                downloaded_bytes: 0,
                total_bytes: desc.estimated_size_bytes,
            },
        );
        Ok(desc)
    }

    pub fn update_progress(&mut self, id: &str, downloaded_bytes: u64, total_bytes: u64) {
        if let Some(slot) = self.statuses.get_mut(id) {
            *slot = ComponentStatus::Installing {
                downloaded_bytes,
                total_bytes,
            };
        }
    }

    pub fn mark_installed(&mut self, id: &str) {
        if let Some(slot) = self.statuses.get_mut(id) {
            *slot = ComponentStatus::Installed;
        }
    }

    pub fn mark_cancelled(&mut self, id: &str) {
        if let Some(slot) = self.statuses.get_mut(id) {
            *slot = ComponentStatus::NotInstalled;
        }
    }

    pub fn mark_failed(&mut self, id: &str, reason: String) {
        if let Some(slot) = self.statuses.get_mut(id) {
            *slot = ComponentStatus::Failed { reason };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_descriptor(requires_restart: bool) -> ComponentDescriptor {
        ComponentDescriptor {
            id: "rapidocr-ppocrv4",
            name: ComponentText::new("sec_optional_components", |s| s.sec_optional_components),
            purpose: ComponentText::new("comp_empty_desc", |s| s.comp_empty_desc),
            estimated_size_bytes: 12 * 1024 * 1024,
            requires_restart,
            download_url: "https://example.com/rapidocr-ppocrv4.tar.gz",
            expected_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            install_rel_path: "rapidocr/ppocrv4.onnx",
        }
    }

    #[test]
    fn builtin_registry_has_no_extra_downloads_in_current_version() {
        let registry = ComponentRegistry::builtin();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn flow_probes_prompts_and_requires_explicit_confirmation_before_installing() {
        i18n::set_locale(i18n::Locale::En);
        let desc = sample_descriptor(true);
        let mut flow = ComponentFlow::new(ComponentRegistry::with_descriptors(vec![desc]));
        assert_eq!(flow.status(desc.id), ComponentStatus::Unknown);

        // Probing a missing component produces a prompt and never starts installing.
        let prompt = flow
            .check_or_build_prompt(desc.id, |_| Ok(false))
            .unwrap()
            .expect("missing component should produce prompt");
        assert_eq!(flow.status(desc.id), ComponentStatus::NotInstalled);
        assert_eq!(prompt.component_id, desc.id);
        assert!(prompt.message.contains("12.0 MB"));
        assert!(prompt.requires_restart);
        assert!(prompt.message.contains(i18n::t().comp_prompt_restart_note));

        // Explicit user confirmation transitions to Installing, updates progress, and settles.
        flow.begin_user_confirmed_install(desc.id).unwrap();
        assert!(flow.status(desc.id).is_installing());
        flow.update_progress(desc.id, 4_000_000, 12_000_000);
        assert_eq!(
            flow.status(desc.id),
            ComponentStatus::Installing {
                downloaded_bytes: 4_000_000,
                total_bytes: 12_000_000,
            }
        );

        // Failure stores reason and allows retry.
        flow.mark_failed(desc.id, "checksum mismatch".into());
        assert_eq!(
            flow.status(desc.id).failure_reason(),
            Some("checksum mismatch")
        );
        assert!(flow.status(desc.id).can_install());

        // Retry -> Installed -> prompt is no longer shown.
        flow.begin_user_confirmed_install(desc.id).unwrap();
        flow.mark_installed(desc.id);
        assert!(flow.status(desc.id).is_installed());
        assert!(
            flow.check_or_build_prompt(desc.id, |_| Ok(true))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn install_rel_path_rejects_traversal_and_absolute_paths() {
        assert!(validate_install_rel_path("rapidocr/model.onnx").is_ok());
        assert!(validate_install_rel_path("model.bin").is_ok());
        assert!(validate_install_rel_path("").is_err());
        assert!(validate_install_rel_path("../escape.bin").is_err());
        assert!(validate_install_rel_path("a/../b.bin").is_err());
        assert!(validate_install_rel_path("/tmp/abs.bin").is_err());
        assert!(validate_install_rel_path("./relative.bin").is_err());
    }
}
