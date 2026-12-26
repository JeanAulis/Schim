//! On-demand optional component manager for `schim-app`.
//!
//! Never starts background watcher threads and never downloads automatically: components are
//! probed on demand (e.g. when Settings opens or a feature requests a component) and only
//! downloaded on a one-shot worker thread after explicit user confirmation.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use schim_core::{
    ComponentFlow, ComponentPromptAction, ComponentRegistry, ComponentStateView, i18n,
};
use schim_pal::PalError;
use schim_pal::platform::{
    install_optional_component, probe_optional_component, show_optional_component_prompt,
};

use crate::updater;

/// Background install lifecycle events delivered back to `SchimApp`.
#[derive(Debug, Clone)]
pub enum ComponentEvent {
    Progress {
        id: &'static str,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Installed {
        id: &'static str,
        requires_restart: bool,
    },
    Cancelled {
        id: &'static str,
    },
    Failed {
        id: &'static str,
        reason: String,
    },
}

/// Outcome of calling [`ComponentManager::ensure_installed_or_prompt`] from a feature entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Unified entry point reserved for future optional-component features.
pub enum ComponentAccess {
    Ready,
    DownloadStarted,
    OpenSettingsRequested,
    Dismissed,
}

/// Owns the optional component registry, on-demand status cache, and active download cancel flags.
pub struct ComponentManager {
    flow: ComponentFlow,
    cancels: HashMap<&'static str, Arc<AtomicBool>>,
}

impl ComponentManager {
    pub fn new(registry: ComponentRegistry) -> Self {
        Self {
            flow: ComponentFlow::new(registry),
            cancels: HashMap::new(),
        }
    }

    pub fn snapshots(&self) -> Vec<ComponentStateView<'_>> {
        self.flow.snapshots()
    }

    pub fn display_name(&self, id: &str) -> Option<&'static str> {
        self.flow
            .registry()
            .find(id)
            .map(|desc| desc.display_name())
    }

    pub fn id_at(&self, index: usize) -> Option<&'static str> {
        self.flow.registry().get(index).map(|desc| desc.id)
    }

    /// Probes every registered component synchronously on demand (zero background listeners).
    pub fn probe_on_demand(&mut self) {
        if self.flow.registry().is_empty() {
            return;
        }
        self.flow
            .probe_all(|desc| probe_optional_component(desc.install_rel_path).map_err(pal_err_msg));
    }

    /// Unified feature entry point: checks whether `id` is installed, and if not, shows the
    /// unified confirmation prompt (Download / Later / Open Settings). Never downloads silently.
    #[allow(dead_code)] // Ready for future features as soon as a component is registered.
    pub fn ensure_installed_or_prompt<F>(
        &mut self,
        id: &str,
        on_event: F,
    ) -> Result<ComponentAccess, String>
    where
        F: Fn(ComponentEvent) + Send + 'static,
    {
        let prompt = self.flow.check_or_build_prompt(id, |desc| {
            probe_optional_component(desc.install_rel_path).map_err(pal_err_msg)
        })?;
        let Some(prompt) = prompt else {
            return Ok(ComponentAccess::Ready);
        };
        let action = show_optional_component_prompt(&prompt).map_err(pal_err_msg)?;
        match action {
            ComponentPromptAction::Download => {
                self.start_user_confirmed_install(id, on_event)?;
                Ok(ComponentAccess::DownloadStarted)
            }
            ComponentPromptAction::OpenSettings => Ok(ComponentAccess::OpenSettingsRequested),
            ComponentPromptAction::Later => Ok(ComponentAccess::Dismissed),
        }
    }

    /// Starts a one-shot background download + SHA-256 verification + install after explicit
    /// user confirmation.
    pub fn start_user_confirmed_install<F>(&mut self, id: &str, on_event: F) -> Result<(), String>
    where
        F: Fn(ComponentEvent) + Send + 'static,
    {
        let desc = self.flow.begin_user_confirmed_install(id)?;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels.insert(desc.id, Arc::clone(&cancel));
        let user_agent = format!("Schim/{}", updater::current_runtime_version());

        let spawned = thread::Builder::new()
            .name(format!("schim-comp-{}", desc.id))
            .spawn(move || {
                let res = install_optional_component(
                    desc.download_url,
                    desc.install_rel_path,
                    desc.expected_sha256,
                    desc.estimated_size_bytes,
                    &user_agent,
                    &cancel,
                    &|downloaded_bytes, total_bytes| {
                        on_event(ComponentEvent::Progress {
                            id: desc.id,
                            downloaded_bytes,
                            total_bytes,
                        });
                    },
                );
                match res {
                    Ok(true) => on_event(ComponentEvent::Installed {
                        id: desc.id,
                        requires_restart: desc.requires_restart,
                    }),
                    Ok(false) => on_event(ComponentEvent::Cancelled { id: desc.id }),
                    Err(err) => on_event(ComponentEvent::Failed {
                        id: desc.id,
                        reason: pal_err_msg(err),
                    }),
                }
            });

        if let Err(err) = spawned {
            self.cancels.remove(desc.id);
            let reason = err.to_string();
            self.flow.mark_failed(desc.id, reason.clone());
            return Err(reason);
        }
        Ok(())
    }

    pub fn cancel_install(&mut self, id: &str) {
        if let Some(flag) = self.cancels.get(id) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// Applies an incoming background event and returns an optional localized status-bar notice.
    pub fn apply_event(&mut self, event: ComponentEvent) -> Option<(String, bool)> {
        let t = i18n::t();
        match event {
            ComponentEvent::Progress {
                id,
                downloaded_bytes,
                total_bytes,
            } => {
                self.flow.update_progress(id, downloaded_bytes, total_bytes);
                None
            }
            ComponentEvent::Installed {
                id,
                requires_restart,
            } => {
                self.cancels.remove(id);
                self.flow.mark_installed(id);
                let name = self.display_name(id).unwrap_or(id);
                let tpl = if requires_restart {
                    t.comp_status_msg_installed_restart
                } else {
                    t.comp_status_msg_installed
                };
                Some((i18n::fill(tpl, &[&name]), false))
            }
            ComponentEvent::Cancelled { id } => {
                self.cancels.remove(id);
                self.flow.mark_cancelled(id);
                let name = self.display_name(id).unwrap_or(id);
                Some((i18n::fill(t.comp_status_msg_cancelled, &[&name]), false))
            }
            ComponentEvent::Failed { id, reason } => {
                self.cancels.remove(id);
                self.flow.mark_failed(id, reason.clone());
                let name = self.display_name(id).unwrap_or(id);
                Some((
                    i18n::fill(t.comp_status_msg_failed, &[&name, &reason]),
                    true,
                ))
            }
        }
    }
}

fn pal_err_msg(err: PalError) -> String {
    match err {
        PalError::ComponentFailed(msg) | PalError::UpdateFailed(msg) => msg,
        other => other.to_string(),
    }
}

/// Windows owns language packs. Never enqueue them as Schim downloads.
#[cfg(windows)]
pub fn prompt_ocr_language() {
    if let Err(error) = schim_pal::platform::prompt_ocr_language() {
        tracing::warn!(%error,"OCR language settings unavailable");
    }
}
