//! Credential writes precede the atomic settings replacement. Keep old records
//! reachable until the replacement succeeds; rollback only our new records.
use super::{AppConfig, atomic_write};
use crate::translate::Config;
use schim_core::{i18n, network::NetworkProxy};
use schim_pal::platform::credentials::{self, Error, Location, Record, System, Vault};
use std::{fs, path::Path};

type Result<T> = std::result::Result<T, &'static str>;

pub(crate) struct Changes<'a, V: Vault = System> {
    vault: &'a V,
    added: Vec<String>,
    legacy: Vec<(bool, String)>,
}

fn storage_error(error: Error) -> &'static str {
    tracing::warn!(reason=?error, "secure storage operation failed");
    match error {
        Error::Unsupported => i18n::t().storage_unavailable,
        _ => i18n::t().tr_credentials,
    }
}

impl<V: Vault> Drop for Changes<'_, V> {
    fn drop(&mut self) {
        for id in &self.added {
            if self.vault.remove(Location::Current(id)).is_err() {
                tracing::error!("secure storage rollback failed");
            }
        }
    }
}

impl<'a, V: Vault> Changes<'a, V> {
    pub(crate) fn new(vault: &'a V) -> Self {
        Self {
            vault,
            added: Vec::new(),
            legacy: Vec::new(),
        }
    }

    fn add(&mut self, scope: String, username: &str, value: &str) -> Result<String> {
        if username.chars().chain(value.chars()).any(char::is_control) {
            return Err(i18n::t().tr_controls);
        }
        let id = credentials::new_id().map_err(storage_error)?;
        let record = Record {
            scope,
            username: username.into(),
            value: value.into(),
        };
        self.vault.create(&id, &record).map_err(storage_error)?;
        self.added.push(id.clone());
        let check = credentials::read(self.vault, &id, &record.scope).map_err(storage_error)?;
        if check.username != username || check.value != value {
            return Err(i18n::t().tr_write_failed);
        }
        tracing::debug!("secure storage write verified");
        Ok(id)
    }

    pub(crate) fn proxy(&mut self, policy: &mut NetworkProxy, password: &str) -> Result<()> {
        if !policy.valid_options() {
            return Err(i18n::t().proxy_invalid);
        }
        if !policy.credential_id.is_empty() {
            let old = credentials::read(self.vault, &policy.credential_id, &policy.scope())
                .map_err(storage_error)?;
            if !policy.username.is_empty() && old.username != policy.username {
                return Err(i18n::t().proxy_password_missing);
            }
            if password.is_empty() && !old.value.is_empty() {
                policy.username.clear();
                return Ok(());
            }
            policy.username = old.username;
        }
        if !policy.username.is_empty() {
            if password.is_empty() {
                return Err(i18n::t().proxy_password_missing);
            }
            policy.credential_id = self.add(policy.scope(), &policy.username, password)?;
            policy.username.clear();
        } else if !password.is_empty() {
            return Err(i18n::t().proxy_username_invalid);
        }
        Ok(())
    }

    pub(crate) fn service(&mut self, service: &mut Config, key: &str) -> Result<()> {
        if !key.is_empty() {
            service.credential_id = self.add(service.scope(), "", key)?;
        } else if !service.credential_id.is_empty() {
            credentials::read(self.vault, &service.credential_id, &service.scope())
                .map_err(storage_error)?;
        }
        Ok(())
    }

    fn legacy(&mut self, proxy: bool, account: String) -> Result<String> {
        let location = if proxy {
            Location::LegacyProxy(&account)
        } else {
            Location::LegacyService(&account)
        };
        if let Some(item) = self.vault.read(location).map_err(storage_error)? {
            self.legacy.push((proxy, account));
            Ok(item.value)
        } else {
            Ok(String::new())
        }
    }

    /// Return a separate cleanup warning only once the new configuration is active.
    fn finish(mut self, retired: &[&str]) -> bool {
        self.added.clear();
        let mut clean = true;
        for &id in retired {
            clean &= self.vault.remove(Location::Current(id)).is_ok();
        }
        for (proxy, account) in &self.legacy {
            let location = if *proxy {
                Location::LegacyProxy(account)
            } else {
                Location::LegacyService(account)
            };
            clean &= self.vault.remove(location).is_ok();
        }
        if !clean {
            tracing::warn!("unused secure storage cleanup failed");
        }
        clean
    }

    pub(crate) fn commit(
        self,
        current: &mut AppConfig,
        next: AppConfig,
        path: &Path,
    ) -> Result<bool> {
        if current.storage_error {
            return Err(i18n::t().storage_blocked);
        }
        next.save_to(path).map_err(|e| {
            tracing::error!(reason=?e.kind(), "service settings save failed");
            i18n::t().tr_save_failed
        })?;
        let old = std::mem::replace(current, next);
        let mut retired = old.references();
        let live = current.references();
        retired.retain(|id| !live.contains(id));
        tracing::info!(mode=?current.network_proxy.mode, provider=current.translation.engine,
            services=current.translation_services.len()+1, retired=retired.len(), "service settings committed");
        Ok(self.finish(&retired))
    }
}

impl AppConfig {
    pub fn services(&self) -> impl Iterator<Item = &Config> {
        std::iter::once(&self.translation).chain(&self.translation_services)
    }

    pub fn next_service_id(&self) -> u64 {
        self.services()
            .map(|c| c.id)
            .max()
            .and_then(|v| v.checked_add(1))
            .unwrap_or_else(|| {
                (0..)
                    .find(|id| self.services().all(|c| c.id != *id))
                    .unwrap()
            })
    }

    /// New services become active. Editing an inactive one leaves the current selection intact.
    pub fn store_service(&mut self, service: Config, creating: bool) -> Result<()> {
        if creating {
            if self.services().any(|c| c.id == service.id) {
                return Err(i18n::t().tr_save_failed);
            }
            self.translation_services
                .push(std::mem::replace(&mut self.translation, service));
        } else if service.id == self.translation.id {
            self.translation = service;
        } else if let Some(slot) = self
            .translation_services
            .iter_mut()
            .find(|c| c.id == service.id)
        {
            *slot = service;
        } else {
            return Err(i18n::t().tr_save_failed);
        }
        Ok(())
    }

    pub fn activate_service(&mut self, id: u64) -> Result<()> {
        if self.translation.id == id {
            return Ok(());
        }
        let service = self
            .translation_services
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(i18n::t().tr_save_failed)?;
        std::mem::swap(service, &mut self.translation);
        Ok(())
    }

    pub fn delete_service(&mut self, id: u64) -> Result<()> {
        if self.translation.id == id {
            // Deleting the active cloud service must never start sending user text
            // to another cloud provider. Prefer the saved local entry.
            self.translation =
                if let Some(i) = self.translation_services.iter().position(|c| c.engine == 0) {
                    self.translation_services.remove(i)
                } else {
                    Config {
                        id: self.next_service_id(),
                        target: self.translation.target,
                        ..Default::default()
                    }
                };
        } else if let Some(i) = self.translation_services.iter().position(|c| c.id == id) {
            self.translation_services.remove(i);
        } else {
            return Err(i18n::t().tr_save_failed);
        }
        Ok(())
    }

    fn references(&self) -> Vec<&str> {
        let mut ids = vec![self.network_proxy.credential_id.as_str()];
        for c in self.services() {
            ids.push(&c.credential_id);
            if let Some(proxy) = &c.proxy {
                ids.push(&proxy.credential_id);
            }
        }
        ids.retain(|id| !id.is_empty());
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn safe_proxy(p: &NetworkProxy) -> bool {
        p.username.is_empty()
            && p.valid_options()
            && (p.credential_id.is_empty() || credentials::valid_id(&p.credential_id))
    }

    fn safe_service(c: &Config) -> bool {
        c.proxy.as_ref().is_none_or(Self::safe_proxy)
            && (c.credential_id.is_empty() || credentials::valid_id(&c.credential_id))
            && (c.url.is_empty() || crate::translate::valid_endpoint(&c.url))
            && [&c.name, &c.model, &c.region]
                .iter()
                .all(|s| schim_core::privacy::scrub(s) == s.as_str())
    }

    pub(super) fn safe_to_persist(&self) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.service_config_version == 1
            && Self::safe_proxy(&self.network_proxy)
            && self
                .services()
                .all(|c| seen.insert(c.id) && Self::safe_service(c))
    }
}

fn decode(value: &str) -> Result<String> {
    let bad = i18n::t().storage_blocked;
    let mut bytes = value.bytes();
    let mut result = Vec::new();
    while let Some(b) = bytes.next() {
        result.push(if b == b'%' {
            let mut hex = || (bytes.next().ok_or(bad)? as char).to_digit(16).ok_or(bad);
            (hex()? * 16 + hex()?) as u8
        } else {
            b
        });
    }
    String::from_utf8(result).map_err(|_| bad)
}

fn take_private(table: &mut toml::Table, keys: &[&str]) -> Result<String> {
    let mut result = String::new();
    for key in keys {
        if let Some(raw) = table.remove(*key) {
            let value = raw.as_str().ok_or(i18n::t().storage_blocked)?;
            merge(&mut result, value.into())?;
        }
    }
    Ok(result)
}

fn merge(slot: &mut String, value: String) -> Result<()> {
    if !slot.is_empty() && !value.is_empty() && *slot != value {
        return Err(i18n::t().storage_blocked);
    }
    if !value.is_empty() {
        *slot = value;
    }
    Ok(())
}

/// Parse legacy userinfo before NetworkProxy's strict deserializer runs. For
/// compatible endpoints a bare token or a single key query becomes a bearer
/// token. Never silently reinterpret an ambiguous auth scheme.
fn endpoint(
    table: &mut toml::Table,
    field: &str,
    account: &mut String,
    key: &mut String,
) -> Result<()> {
    let Some(slot) = table.get_mut(field) else {
        return Ok(());
    };
    let bad = i18n::t().storage_blocked;
    let mut url = slot.as_str().ok_or(bad)?.trim();
    if let Some((base, query)) = url.split_once('?') {
        let (name, value) = query.split_once('=').ok_or(bad)?;
        if field == "address"
            || query.contains('&')
            || !matches!(
                name,
                "key" | "api_key" | "api-key" | "access_token" | "token"
            )
        {
            return Err(bad);
        }
        merge(key, decode(value)?)?;
        url = base;
    }
    let clean = if url.contains('@') {
        let (scheme, rest) = url.split_once("://").ok_or(bad)?;
        let (user, host) = rest.rsplit_once('@').ok_or(bad)?;
        if user.contains(['@', '/', '#']) || host.contains('@') {
            return Err(bad);
        }
        if let Some((name, value)) = user.split_once(':') {
            merge(account, decode(name)?)?;
            merge(key, decode(value)?)?;
        } else if field == "address" {
            merge(account, decode(user)?)?;
        } else {
            merge(key, decode(user)?)?;
        }
        format!("{scheme}://{host}")
    } else {
        url.to_owned()
    };
    if field == "address" && !clean.is_empty() && NetworkProxy::custom(&clean).is_none() {
        return Err(bad);
    }
    *slot = clean.into();
    Ok(())
}

fn import_proxy(
    raw: &mut toml::Table,
    changes: &mut Changes<'_, impl Vault>,
) -> Result<NetworkProxy> {
    let mut user = take_private(raw, &["username", "user", "account"])?;
    let mut value = take_private(raw, &["password", "passwd", "proxy_password"])?;
    endpoint(raw, "address", &mut user, &mut value)?;
    let mut policy: NetworkProxy = raw
        .clone()
        .try_into()
        .map_err(|_| i18n::t().storage_blocked)?;
    if !user.is_empty() {
        if policy.address().is_empty() || user.contains(':') || !policy.credential_id.is_empty() {
            return Err(i18n::t().storage_blocked);
        }
        if value.is_empty() {
            value = changes.legacy(true, format!("{}|{user}", policy.address()))?;
        }
        policy.credential_id = changes.add(policy.scope(), &user, &value)?;
    } else if !value.is_empty() {
        return Err(i18n::t().storage_blocked);
    }
    Ok(policy)
}

fn import_service(
    raw: &mut toml::Table,
    changes: &mut Changes<'_, impl Vault>,
    legacy: bool,
) -> Result<Config> {
    let bad = i18n::t().storage_blocked;
    let mut key = take_private(
        raw,
        &[
            "api_key",
            "apiKey",
            "key",
            "token",
            "password",
            "secret",
            "api_token",
        ],
    )?;
    let mut user = take_private(raw, &["username", "user"])?;
    endpoint(raw, "url", &mut user, &mut key)?;
    let mut service: Config = raw.clone().try_into().map_err(|_| bad)?;
    if let Some(raw) = raw.get_mut("proxy") {
        service.proxy = Some(import_proxy(raw.as_table_mut().ok_or(bad)?, changes)?);
    }
    if !service.url.is_empty() && !crate::translate::valid_endpoint(&service.url) {
        return Err(bad);
    }
    if legacy
        && service.credential_id.is_empty()
        && key.is_empty()
        && (service.engine == 1 || (service.engine == 2 && !service.url.is_empty()))
    {
        key = changes.legacy(false, service.account())?;
    }
    if !key.is_empty() || !user.is_empty() {
        if !service.credential_id.is_empty() || key.is_empty() {
            return Err(bad);
        }
        service.credential_id = changes.add(service.scope(), &user, &key)?;
    }
    Ok(service)
}

/// Older builds could save a global setting in config.toml while leaving
/// translation.toml in place. Secure the old file independently, even when
/// only its proxy is used. It remains readable on retry if the primary write
/// fails, and an explicit global policy (including System) always wins.
fn merge_separate(
    cfg: &mut AppConfig,
    path: &Path,
    has_service: bool,
    has_global: bool,
    changes: &mut Changes<'_, impl Vault>,
) -> Result<bool> {
    let bad = i18n::t().storage_blocked;
    let old = fs::read_to_string(path)
        .map_err(|_| bad)
        .and_then(|text| toml::from_str::<toml::Table>(&text).map_err(|_| bad));
    // A stale unreadable file must not break an already complete configuration.
    if has_service && has_global && old.is_err() {
        tracing::warn!("unused legacy translation file unreadable");
        return Ok(false);
    }
    let mut old = old?;
    if has_service
        && has_global
        && !old.iter().any(|(name, value)| match name.as_str() {
            "proxy" | "url" => value.as_str().is_some_and(|url| url.contains(['@', '?'])),
            "credential_id" => false,
            _ => schim_core::privacy::private_field(name),
        })
    {
        return Ok(false);
    }
    if old.get("proxy").is_some_and(toml::Value::is_str) {
        let value = old.remove("proxy").unwrap();
        if value.as_str().is_some_and(|v| !v.is_empty()) {
            let mut proxy = toml::Table::new();
            proxy.insert("mode".into(), "custom".into());
            proxy.insert("address".into(), value);
            old.insert("proxy".into(), proxy.into());
        }
    }
    let mut staged = Changes::new(changes.vault);
    let mut legacy = import_service(&mut old, &mut staged, !has_service)?;
    if !AppConfig::safe_service(&legacy) {
        return Err(bad);
    }
    if !staged.added.is_empty() {
        let clean = toml::to_string_pretty(&legacy).map_err(|_| bad)?;
        atomic_write(path, &clean).map_err(|_| bad)?;
        // The sidecar now owns its new references. Keep the old keyring
        // locations until the primary configuration also reaches disk.
        staged.added.clear();
        changes.legacy.append(&mut staged.legacy);
    }
    let proxy = legacy.proxy.take();
    if !has_global && let Some(p) = proxy {
        cfg.network_proxy = p;
    }
    if !has_service {
        cfg.translation = legacy;
    }
    Ok(!has_service || !has_global)
}

pub(super) fn load(path: &Path, strict: bool) -> Result<AppConfig> {
    let result = load_with(path, strict, &System);
    match &result {
        Ok(c) => {
            tracing::debug!(mode=?c.network_proxy.mode, provider=c.translation.engine, "settings read")
        }
        Err(_) => tracing::error!("settings read or migration failed"),
    }
    result
}

fn load_with(path: &Path, strict: bool, vault: &impl Vault) -> Result<AppConfig> {
    let bad = i18n::t().storage_blocked;
    let mut root = match fs::read_to_string(path) {
        Ok(raw) => toml::from_str::<toml::Table>(&raw).map_err(|_| bad)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !strict => toml::Table::new(),
        Err(_) => return Err(bad),
    };
    let legacy = !root.contains_key("service_config_version");
    let has_service = root.contains_key("translation");
    // A global policy explicitly saved by the user always wins, even System.
    let mut changes = Changes::new(vault);
    let mut primary = root
        .remove("translation")
        .unwrap_or_else(|| toml::Table::new().into());
    let raw = primary.as_table_mut().ok_or(bad)?;
    let mut legacy_proxy = None;
    if raw.get("proxy").is_some_and(toml::Value::is_str) {
        legacy_proxy = raw.remove("proxy");
    }
    if let Some(url) = legacy_proxy.and_then(|v| v.as_str().map(str::to_owned))
        && !url.is_empty()
        && !root.contains_key("network_proxy")
    {
        let mut proxy = toml::Table::new();
        proxy.insert("mode".into(), "custom".into());
        proxy.insert("address".into(), url.into());
        root.insert("network_proxy".into(), proxy.into());
    }
    let service = import_service(raw, &mut changes, legacy)?;
    let mut inactive = Vec::new();
    if let Some(mut services) = root.remove("translation_services") {
        for value in services.as_array_mut().ok_or(bad)? {
            inactive.push(import_service(
                value.as_table_mut().ok_or(bad)?,
                &mut changes,
                false,
            )?);
        }
    }
    let has_global = root.contains_key("network_proxy");
    let proxy = if let Some(mut proxy) = root.remove("network_proxy") {
        import_proxy(proxy.as_table_mut().ok_or(bad)?, &mut changes)?
    } else {
        NetworkProxy::default()
    };
    let empty = root.is_empty() && raw.is_empty() && !path.exists();
    let mut cfg: AppConfig = root.try_into().map_err(|_| bad)?;
    cfg.network_proxy = proxy;
    cfg.translation = service;
    cfg.translation_services = inactive;
    let separate = path.with_file_name("translation.toml");
    let imported = legacy
        && separate.try_exists().map_err(|_| bad)?
        && merge_separate(&mut cfg, &separate, has_service, has_global, &mut changes)?;
    cfg.sanitize();
    if !cfg.safe_to_persist() {
        return Err(bad);
    }
    if (legacy && !empty) || !changes.added.is_empty() || imported {
        cfg.save_to(path).map_err(|_| bad)?;
        let clean = changes.finish(&[]);
        tracing::info!(clean, imported, "legacy service settings secured");
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests;
