//! Page-local drafts. Only Save publishes settings to the running app.
use super::*;
use crate::config::services::Changes;
use crate::translate::{Config, LANG};
use schim_core::{
    network::{NetworkProxy, ProxyMode},
    privacy,
    translation::{Directory, PROVIDERS},
};
use schim_pal::platform::{credentials::System, network};
use schim_render::settings_view::{MODEL_PAGE, PROTOCOLS, ServiceField as Field, ServiceView};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use winit::keyboard::{Key, NamedKey};

/// These two pages require an explicit save even before the first test.
pub(super) fn footer<'a>(
    page: SettingsCategory,
    view: &ServiceView<'a>,
    fallback: &'a str,
) -> &'a str {
    let t = i18n::t();
    if !matches!(
        page,
        SettingsCategory::Proxy | SettingsCategory::Translation
    ) {
        return fallback;
    }
    match view.result {
        Some((_, true)) if view.checked && view.dirty => t.form_draft_failed,
        Some((_, true)) if view.checked => t.form_saved_failed,
        Some((message, true)) => message,
        Some((_, false)) if view.checked && view.dirty => {
            if page == SettingsCategory::Proxy {
                t.form_draft_ok
            } else {
                t.form_test_passed
            }
        }
        Some((_, false)) if view.checked => t.form_saved_ok,
        _ if view.dirty => t.form_dirty,
        _ if fallback == t.settings_status_ready => t.form_save_hint,
        _ => fallback,
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ProxyDraft {
    saved: NetworkProxy,
    mode: ProxyMode,
    protocol: usize,
    host: String,
    port: String,
    username: String,
    bypass: String,
}
impl ProxyDraft {
    fn new(saved: &NetworkProxy) -> Self {
        let (scheme, address) = saved
            .address()
            .split_once("://")
            .unwrap_or(("http", "127.0.0.1:7890"));
        let (host, port) = address.rsplit_once(':').unwrap_or_default();
        Self {
            saved: saved.clone(),
            mode: saved.mode,
            protocol: PROTOCOLS
                .iter()
                .position(|s| s.eq_ignore_ascii_case(scheme))
                .unwrap_or_default(),
            host: host.into(),
            port: port.into(),
            username: saved.username.clone(),
            bypass: saved.bypass.clone(),
        }
    }

    fn policy(&self, secret: &str) -> Result<NetworkProxy, &'static str> {
        let t = i18n::t();
        if self.mode != ProxyMode::Custom {
            let mut policy = self.saved.clone();
            policy.mode = self.mode;
            return Ok(policy);
        }
        let port = self.port.trim();
        if !port.bytes().all(|c| c.is_ascii_digit()) || port.parse::<u16>().unwrap_or_default() == 0
        {
            return Err(t.proxy_port_invalid);
        }
        let host = self.host.trim();
        let host = if host.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let scheme = PROTOCOLS[self.protocol].to_ascii_lowercase();
        let mut policy = NetworkProxy::custom(&format!("{scheme}://{host}:{port}"))
            .ok_or(t.proxy_host_invalid)?;
        policy.username = self.username.trim().into();
        if policy.address() == self.saved.address() && policy.username.is_empty() {
            policy.credential_id.clone_from(&self.saved.credential_id);
        }
        policy.bypass = self
            .bypass
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        if policy.username.contains(':')
            || (policy.username.is_empty() && policy.credential_id.is_empty() && !secret.is_empty())
        {
            return Err(t.proxy_username_invalid);
        }
        if secret.chars().any(char::is_control) || policy.username.chars().any(char::is_control) {
            return Err(t.tr_controls);
        }
        if !policy.valid_options() {
            return Err(t.proxy_bypass_invalid);
        }
        Ok(policy)
    }
}

enum Reply {
    Tested(String),
    Models(Vec<String>),
}
struct TestJob {
    models: bool,
    rx: mpsc::Receiver<Result<Reply, String>>,
    cancel: Arc<AtomicBool>,
}
impl Drop for TestJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct Editor {
    proxy: ProxyDraft,
    translation: Config,
    original: Config,
    creating: bool,
    inherit: bool,
    proxy_secret: String,
    models: Vec<String>,
    model_start: usize,
    open_models: bool,
    checked: bool,
    finished: Option<SettingsButtonKind>,
    confirming_proxy: bool,
    clearing_proxy: bool,
    is_proxy: bool,
    secret: String,
    pub(super) focus: Option<Field>,
    preedit: String,
    cursor: usize,
    selected: bool,
    pub(super) dirty: bool,
    confirming: bool,
    clearing: bool,
    paste: Option<mpsc::Receiver<Option<String>>>,
    test: Option<TestJob>,
    result: Option<(String, bool)>,
}

impl Editor {
    pub(super) fn new(config: &AppConfig, is_proxy: bool) -> Self {
        Self::for_service(config, &config.translation, is_proxy, false)
    }

    fn for_service(config: &AppConfig, c: &Config, is_proxy: bool, creating: bool) -> Self {
        let proxy = if is_proxy {
            config.network_proxy.clone()
        } else {
            c.proxy.clone().unwrap_or_default()
        };
        Self {
            proxy: ProxyDraft::new(&proxy),
            translation: c.clone(),
            original: c.clone(),
            creating,
            inherit: !is_proxy && c.proxy.is_none(),
            proxy_secret: String::new(),
            models: Vec::new(),
            model_start: 0,
            open_models: false,
            checked: false,
            finished: None,
            confirming_proxy: false,
            clearing_proxy: false,
            is_proxy,
            secret: String::new(),
            focus: None,
            preedit: String::new(),
            cursor: 0,
            selected: false,
            dirty: creating,
            confirming: false,
            clearing: false,
            paste: None,
            test: None,
            result: None,
        }
    }
    /// Surface only diagnostics that point to a specific input. A transport
    /// failure does not mean the endpoint or a stored credential is invalid.
    fn invalid_field(&self) -> Option<Field> {
        let (message, true) = self.result.as_ref()? else {
            return None;
        };
        let t = i18n::t();
        let msg = message.as_str();
        if self.proxy.mode == ProxyMode::Custom
            && (self.is_proxy || (!self.inherit && self.translation.engine != 0))
        {
            for (label, field) in [
                (t.proxy_host_invalid, Field::Host),
                (t.proxy_port_invalid, Field::Port),
                (t.proxy_username_invalid, Field::Username),
                (t.proxy_password_missing, Field::Password),
                (t.proxy_bypass_invalid, Field::Bypass),
            ] {
                if msg == label {
                    return Some(field);
                }
            }
        }
        if !self.is_proxy {
            let engine = self.translation.engine;
            if msg == t.tr_missing_key && engine != 0 {
                return Some(Field::Key);
            }
            if msg == t.tr_missing_region && engine == 1 {
                return Some(Field::Region);
            }
            if engine >= 2 {
                if msg == t.tr_endpoint && self.translation.model.trim().is_empty() {
                    return Some(Field::Model);
                }
                if msg == t.tr_url_invalid || msg == t.tr_endpoint {
                    return Some(Field::Url);
                }
            }
        }
        if [t.form_secret_invalid, t.form_too_long, t.tr_controls].contains(&msg) {
            return self.focus;
        }
        None
    }

    pub(super) fn view(&self) -> ServiceView<'_> {
        let p = &self.proxy;
        let c = &self.translation;
        ServiceView {
            checked: self.checked,
            proxy_mode: p.mode,
            protocol: p.protocol,
            engine: c.engine,
            target: c.target,
            host: &p.host,
            port: &p.port,
            username: privacy::mask(&p.username),
            inherit: self.inherit,
            creating: self.creating,
            name: &c.name,
            editing_id: c.id,
            models: &self.models,
            model_start: self.model_start,
            querying: self.test.as_ref().is_some_and(|job| job.models),
            confirming_proxy: self.confirming_proxy,
            saved_proxy: !self.clearing_proxy
                && p.policy("")
                    .is_ok_and(|policy| !policy.credential_id.is_empty()),
            saved_key: !self.clearing
                && c.scope() == self.original.scope()
                && !c.credential_id.is_empty(),
            bypass: &p.bypass,
            region: &c.region,
            url: &c.url,
            model: &c.model,
            loopback: !self.is_proxy && c.engine >= 2 && network::loopback_endpoint(&c.url),
            key_mask: privacy::mask(&self.secret),
            password_mask: privacy::mask(&self.proxy_secret),
            focus: self.focus,
            preedit: &self.preedit,
            invalid: self.invalid_field(),
            cursor: self.cursor,
            select_all: self.selected,
            testing: self.test.as_ref().is_some_and(|job| !job.models),
            confirming: self.confirming,
            dirty: self.dirty,
            result: self.result.as_ref().map(|(s, e)| (s.as_str(), *e)),
            ..Default::default()
        }
    }

    fn value(&mut self, id: Field) -> &mut String {
        match id {
            Field::Host => &mut self.proxy.host,
            Field::Port => &mut self.proxy.port,
            Field::Username => &mut self.proxy.username,
            Field::Bypass => &mut self.proxy.bypass,
            Field::Name => &mut self.translation.name,
            Field::Key => &mut self.secret,
            Field::Password => &mut self.proxy_secret,
            Field::Region => &mut self.translation.region,
            Field::Url => &mut self.translation.url,
            Field::Model => &mut self.translation.model,
        }
    }

    pub(super) fn composing(&self) -> bool {
        !self.preedit.is_empty()
    }

    /// Use IME only for the human-readable name. Never expose credentials
    /// to a composition view or to an input method candidate panel.
    pub(super) fn name_ime(&mut self, ime: winit::event::Ime) -> SettingsOutcome {
        use winit::event::Ime;
        if self.focus != Some(Field::Name) {
            return SettingsOutcome::None;
        }
        match ime {
            Ime::Commit(text) => {
                self.preedit.clear();
                if !text.is_empty() {
                    self.insert(&text, false, false);
                }
            }
            Ime::Preedit(text, _) => {
                self.paste = None;
                self.preedit = text
                    .chars()
                    .filter(|ch| !ch.is_control())
                    .take(96)
                    .collect();
            }
            Ime::Disabled => self.preedit.clear(),
            Ime::Enabled => return SettingsOutcome::None,
        }
        SettingsOutcome::Redraw
    }

    pub(super) fn focus(&mut self, id: Option<Field>) {
        self.preedit.clear();
        self.paste = None;
        self.confirming = false;
        self.confirming_proxy = false;
        self.focus = id;
        self.cursor = id.map_or(0, |f| self.value(f).chars().count());
        self.selected = false;
    }
    fn modified(&mut self) {
        self.test = None;
        self.result = None;
        self.checked = false;
        self.finished = None;
        self.confirming = false;
        self.confirming_proxy = false;
        self.open_models = false;
        let changed = self.proxy.mode != self.proxy.saved.mode
            || self.clearing_proxy
            || (self.proxy.mode == ProxyMode::Custom
                && (self.proxy != ProxyDraft::new(&self.proxy.saved)
                    || !self.proxy_secret.is_empty()));
        let dirty = if self.is_proxy {
            changed
        } else {
            self.creating
                || self.clearing
                || self.translation != self.original
                || !self.secret.is_empty()
                || (self.translation.engine != 0
                    && (self.inherit != self.original.proxy.is_none()
                        || (!self.inherit && changed)))
        };
        if dirty != self.dirty {
            tracing::debug!(proxy_page = self.is_proxy, dirty, "service draft changed");
        }
        self.dirty = dirty;
    }

    pub(super) fn choose(&mut self, id: DropdownId, i: usize) {
        self.focus(None);
        match id {
            DropdownId::TranslationEngine
                if i < PROVIDERS.len() && self.translation.engine != i =>
            {
                self.translation.engine = i;
                self.secret.clear();
                self.clearing = false;
                self.models.clear();
                self.translation.url = if i == self.original.engine {
                    self.original.url.clone()
                } else {
                    PROVIDERS[i].base.into()
                };
                self.translation.model = if i == self.original.engine {
                    self.original.model.clone()
                } else {
                    String::new()
                };
                self.translation.region = if i == self.original.engine {
                    self.original.region.clone()
                } else {
                    String::new()
                };
                tracing::debug!(provider = i, "draft provider selected");
            }
            DropdownId::TranslationModel => {
                let count = (self.models.len().saturating_sub(self.model_start)).min(MODEL_PAGE);
                if i < count {
                    self.translation
                        .model
                        .clone_from(&self.models[self.model_start + i]);
                    tracing::debug!(provider = self.translation.engine, "model selected");
                } else {
                    self.model_start = if i == count && self.model_start > 0 {
                        self.model_start.saturating_sub(MODEL_PAGE)
                    } else if self.model_start + MODEL_PAGE < self.models.len() {
                        self.model_start + MODEL_PAGE
                    } else {
                        return;
                    };
                    self.open_models = true;
                    return;
                }
            }
            DropdownId::TranslationTarget if i < LANG.len() => self.translation.target = i,
            DropdownId::ProxyProtocol if i < PROTOCOLS.len() => {
                if self.proxy.protocol != i {
                    self.proxy_secret.clear();
                }
                self.proxy.protocol = i;
            }
            DropdownId::NetworkProxy | DropdownId::ServiceProxy => {
                let service = id == DropdownId::ServiceProxy;
                if i >= 3 + usize::from(service) {
                    return;
                }
                self.inherit = service && i == 0;
                if !self.inherit {
                    self.proxy.mode = [ProxyMode::System, ProxyMode::Direct, ProxyMode::Custom]
                        [i - usize::from(service)];
                }
                tracing::debug!(inherit=self.inherit,mode=?self.proxy.mode,proxy_page=self.is_proxy,"draft proxy selected");
            }
            _ => return,
        }
        self.modified();
    }

    fn tab(&mut self, reverse: bool) {
        use Field::*;
        let mut fields = Vec::new();
        if !self.is_proxy {
            fields.push(Name);
            match self.translation.engine {
                1 => fields.extend([Region, Key]),
                2.. => fields.extend([Url, Model, Key]),
                _ => (),
            }
        }
        if (self.is_proxy || self.translation.engine != 0)
            && !self.inherit
            && self.proxy.mode == ProxyMode::Custom
        {
            fields.extend([Host, Port, Username, Password, Bypass]);
        }
        let n = fields.len();
        if n == 0 {
            return;
        }
        let pos = fields.iter().position(|&id| Some(id) == self.focus);
        self.focus(Some(
            fields[if reverse {
                (pos.unwrap_or(0) + n - 1) % n
            } else {
                pos.map_or(0, |i| (i + 1) % n)
            }],
        ));
    }

    fn insert(&mut self, text: &str, backspace: bool, delete: bool) {
        let Some(id) = self.focus else { return };
        if text.chars().any(char::is_control) {
            self.result = Some((i18n::t().tr_controls.into(), true));
            return;
        }
        let selected = self.selected;
        let pos = self.cursor;
        let value = self.value(id);
        let byte = |i| value.char_indices().nth(i).map_or(value.len(), |(b, _)| b);
        let start = if selected {
            0
        } else {
            pos.saturating_sub(usize::from(backspace))
        };
        let range = if selected {
            0..value.len()
        } else {
            byte(start)..byte(pos + usize::from(delete))
        };
        if value.len() - range.len() + text.len() > 4096 {
            self.result = Some((i18n::t().form_too_long.into(), true));
            return;
        }
        if range.is_empty() && text.is_empty() {
            return;
        }
        let mut candidate = value.clone();
        candidate.replace_range(range, text);
        let public = match id {
            Field::Username | Field::Password | Field::Key => None,
            Field::Url => Some(
                candidate
                    .split_once("://")
                    .map_or(candidate.as_str(), |(_, rest)| rest),
            ),
            _ => Some(candidate.as_str()),
        };
        if let Some(raw) = public
            && (raw.contains(['?', '#', '@']) || privacy::scrub(raw) != raw)
        {
            self.result = Some((i18n::t().form_secret_invalid.into(), true));
            return;
        }
        *value = candidate;
        // Do not carry pending secrets or a discovered directory to a new endpoint.
        if matches!(id, Field::Host | Field::Port | Field::Username) {
            self.proxy_secret.clear();
        }
        if id == Field::Url {
            self.secret.clear();
        }
        if matches!(id, Field::Url | Field::Key) {
            self.models.clear();
        }
        // A confirmed removal is sticky for this draft. Editing then erasing a
        // replacement must never restore the old key or proxy login implicitly.
        self.cursor = start + text.chars().count();
        self.selected = false;
        self.modified();
    }

    pub(super) fn key(
        &mut self,
        key: &Key,
        mods: ModifiersState,
        repeat: bool,
        window: &Arc<Window>,
    ) -> bool {
        let primary = primary_modifier(mods);
        if matches!(key, Key::Named(NamedKey::Tab)) {
            self.tab(mods.shift_key());
            return true;
        }
        let Some(id) = self.focus else { return false };
        if primary && matches!(key,Key::Character(k) if k.eq_ignore_ascii_case("v")) {
            if !repeat {
                self.paste = Some(background(window, || {
                    schim_pal::platform::default_clipboard().read_text()
                }));
            }
            return true;
        }
        self.paste = None;
        let len = self.value(id).chars().count();
        match key {
            Key::Named(NamedKey::Escape) => self.focus(None),
            Key::Character(k) if primary && k.eq_ignore_ascii_case("a") => {
                self.selected = len != 0;
                self.cursor = len;
            }
            Key::Named(NamedKey::Backspace) => self.insert("", true, false),
            Key::Named(NamedKey::Delete) => self.insert("", false, true),
            Key::Named(NamedKey::Home) => {
                self.cursor = 0;
                self.selected = false
            }
            Key::Named(NamedKey::End) => {
                self.cursor = len;
                self.selected = false
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.cursor = if primary || self.selected {
                    0
                } else {
                    self.cursor.saturating_sub(1)
                };
                self.selected = false
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.cursor = if primary || self.selected {
                    len
                } else {
                    (self.cursor + 1).min(len)
                };
                self.selected = false
            }
            Key::Named(NamedKey::Space) => self.insert(" ", false, false),
            Key::Character(k) if !primary => self.insert(k, false, false),
            _ => return false,
        }
        true
    }
    pub(super) fn poll(&mut self) {
        if let Some(rx) = &self.paste {
            match rx.try_recv() {
                Ok(Some(text)) => {
                    self.paste = None;
                    self.insert(text.trim_end_matches(['\r', '\n']), false, false)
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => self.paste = None,
            }
        }
        if let Some(job) = &self.test {
            let t = i18n::t();
            let result = match job.rx.try_recv() {
                Ok(Ok(Reply::Tested(message))) => (message, false),
                Ok(Ok(Reply::Models(ids))) => {
                    self.models = ids;
                    self.model_start = 0;
                    self.open_models = true;
                    let message =
                        if PROVIDERS[self.translation.engine].directory == Directory::DashScope {
                            t.tr_qwen_list.to_string()
                        } else {
                            i18n::fill(t.tr_model_count, &[&self.models.len()])
                        };
                    (message, false)
                }
                Ok(Err(message)) => (message, true),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => (t.tr_network.into(), true),
            };
            tracing::info!(
                proxy_page = self.is_proxy,
                models = job.models,
                draft = self.dirty,
                success = !result.1,
                "service check finished"
            );
            self.checked = !job.models;
            self.finished = Some(if job.models {
                SettingsButtonKind::FetchModels
            } else {
                SettingsButtonKind::TestService
            });
            self.result = Some(result);
            self.test = None;
        }
    }

    pub(super) fn take_feedback(&mut self) -> Option<(SettingsButtonKind, Option<String>)> {
        let action = self.finished.take()?;
        Some((
            action,
            self.result.as_ref().filter(|r| r.1).map(|r| r.0.clone()),
        ))
    }
    pub(super) fn report_error(&mut self, msg: &str) {
        self.test = None;
        self.checked = false;
        self.result = Some((msg.into(), true));
    }

    pub(super) fn show_models(&mut self) -> bool {
        std::mem::take(&mut self.open_models) && !self.models.is_empty()
    }

    fn clear(&mut self, proxy: bool) -> Result<(), &'static str> {
        let confirm = if proxy {
            &mut self.confirming_proxy
        } else {
            &mut self.confirming
        };
        if !*confirm {
            *confirm = true;
            self.confirming = !proxy;
            self.confirming_proxy = proxy;
            return Ok(());
        }
        if proxy {
            self.proxy_secret.clear();
            self.proxy.username.clear();
            self.clearing_proxy = !self.proxy.saved.credential_id.is_empty();
        } else {
            self.secret.clear();
            self.models.clear();
            self.clearing = !self.original.credential_id.is_empty();
        }
        self.modified();
        tracing::debug!(proxy, "credential removal requested in draft");
        if self.clearing || self.clearing_proxy {
            self.result = Some((i18n::t().credential_pending.into(), false));
        }
        Ok(())
    }

    fn policy(&self) -> Result<NetworkProxy, &'static str> {
        let mut policy = self.proxy.policy(&self.proxy_secret)?;
        if self.clearing_proxy {
            policy.credential_id.clear();
            if self.proxy.mode == ProxyMode::Custom
                && policy.username.is_empty()
                && !self.proxy_secret.is_empty()
            {
                return Err(i18n::t().proxy_username_invalid);
            }
        }
        Ok(policy)
    }

    fn service_draft(&self) -> Result<Config, &'static str> {
        let mut c = self.translation.clone();
        if self.clearing || c.scope() != self.original.scope() {
            c.credential_id.clear();
        }
        c.proxy = if self.inherit || c.engine == 0 {
            None
        } else {
            Some(self.policy()?)
        };
        Ok(c)
    }

    pub(super) fn stage(
        &self,
        config: &mut AppConfig,
        changes: &mut Changes<'_>,
    ) -> Result<(), &'static str> {
        let t = i18n::t();
        if self.is_proxy {
            let mut policy = self.policy()?;
            if policy.mode == ProxyMode::Custom {
                changes.proxy(&mut policy, &self.proxy_secret)?;
            }
            config.network_proxy = policy;
        } else {
            let mut c = self.service_draft()?;
            c.name = c.name.trim().into();
            c.model = c.model.trim().into();
            c.region = c.region.trim().into();
            c.url = c.url.trim().trim_end_matches('/').into();
            c.validate_provider(&self.secret).map_err(|e| e.text(t))?;
            if c.engine != 0 {
                if !self.clearing || !self.secret.is_empty() {
                    c.resolve_key(&self.secret).map_err(|e| e.text(t))?;
                }
                changes.service(&mut c, &self.secret)?;
                if let Some(ref mut p) = c.proxy
                    && p.mode == ProxyMode::Custom
                {
                    changes.proxy(p, &self.proxy_secret)?;
                }
            }
            config.store_service(c, self.creating)?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn save(&mut self, config: &mut AppConfig) -> Result<(), &'static str> {
        self.stage(config, &mut Changes::new(&System))?;
        *self = Self::new(config, self.is_proxy);
        Ok(())
    }

    fn persist(&mut self, config: &mut AppConfig) -> Result<bool, &'static str> {
        let mut next = config.clone();
        let mut changes = Changes::new(&System);
        self.stage(&mut next, &mut changes)?;
        let clean = changes.commit(config, next, &AppConfig::config_path())?;
        let saved = config
            .services()
            .find(|c| c.id == self.translation.id)
            .unwrap_or(&config.translation);
        *self = Self::for_service(config, saved, self.is_proxy, false);
        Ok(clean)
    }

    fn test(&mut self, window: &Arc<Window>, models: bool) -> Result<(), &'static str> {
        if self.test.is_some() {
            return Ok(());
        }
        self.result = None;
        self.checked = false;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let secret = self.secret.clone();
        let p = if self.is_proxy {
            Some(self.policy()?)
        } else {
            None
        };
        let c = if self.is_proxy {
            Config::default()
        } else {
            self.service_draft()?
        };
        let proxy_secret = self.proxy_secret.clone();
        tracing::info!(
            proxy_page = self.is_proxy,
            provider = c.engine,
            models,
            draft = self.dirty,
            "service check started"
        );
        let rx = background(window, move || {
            let t = i18n::t();
            let password = (!proxy_secret.is_empty()).then_some(proxy_secret.as_str());
            if let Some(policy) = p {
                network::test_connection(&policy, password, &stop).map_err(|e| match e {
                    schim_pal::PalError::UpdateFailed(s) => s,
                    schim_pal::PalError::ProxyPasswordMissing => t.proxy_password_missing.into(),
                    _ => t.proxy_failed.into(),
                })?;
                Ok(Reply::Tested(t.proxy_ok.into()))
            } else if models {
                c.models(&secret, password, &stop)
                    .map(Reply::Models)
                    .map_err(|e| {
                        if matches!(
                            e,
                            crate::translate::TranslateError::Models
                                | crate::translate::TranslateError::Manual
                        ) {
                            e.text(t).to_owned()
                        } else {
                            i18n::fill(t.tr_model_failure, &[&e.text(t)])
                        }
                    })
            } else {
                let source = if c.target == 1 {
                    i18n::Locale::ZhHans
                } else {
                    i18n::Locale::En
                };
                let sample = source.strings().tr_sample_text;
                let result = c
                    .batch_with_key(
                        &[sample.into()],
                        LANG[c.target.min(LANG.len() - 1)],
                        &stop,
                        &secret,
                        password,
                    )
                    .map_err(|e| e.text(t))?;
                let output = result.first().ok_or(t.tr_bad)?;
                // Never render a reflected secret from an untrusted test endpoint.
                let output = if [&secret, &proxy_secret]
                    .iter()
                    .any(|s| !s.is_empty() && output.contains(s.as_str()))
                {
                    "••••".into()
                } else {
                    privacy::scrub(output).chars().take(120).collect::<String>()
                };
                Ok(Reply::Tested(format!("{sample}  →  {output}")))
            }
        });
        self.test = Some(TestJob { models, rx, cancel });
        Ok(())
    }
}

pub(super) fn background<T: Send + 'static>(
    window: &Arc<Window>,
    task: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let weak = Arc::downgrade(window);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if tx.send(task()).is_ok()
            && let Some(w) = weak.upgrade()
        {
            w.request_redraw()
        }
    });
    rx
}

impl SettingsWindow {
    pub(super) fn editor(&mut self) -> Option<&mut Editor> {
        match self.active_category {
            SettingsCategory::Translation => Some(&mut self.translation),
            SettingsCategory::Proxy => Some(&mut self.proxy),
            _ => None,
        }
    }
    pub(super) fn reveal_issue(&mut self) {
        let Some(editor) = self.editor() else { return };
        if let Some(field) = editor.invalid_field() {
            editor.focus(Some(field));
            self.navigation
                .locate(Destination::Field(self.active_category, field));
        }
    }

    pub(super) fn service_list_action(
        &mut self,
        action: SettingsButtonKind,
        confirmed: bool,
    ) -> SettingsOutcome {
        use SettingsButtonKind::*;
        let t = i18n::t();
        if self.translation.dirty {
            self.translation.result = Some((t.form_close_hint.into(), true));
            return SettingsOutcome::Redraw;
        }
        let config = &self.config;
        self.open_dropdown = None;
        match action {
            AddService => {
                let c = Config {
                    id: config.next_service_id(),
                    engine: 3,
                    url: PROVIDERS[3].base.into(),
                    target: config.translation.target,
                    ..Default::default()
                };
                self.translation = Editor::for_service(config, &c, false, true);
                self.translation.focus(Some(Field::Name));
                tracing::info!("new service draft opened");
            }
            EditService(id) => {
                let Some(c) = config.services().find(|c| c.id == id) else {
                    return SettingsOutcome::None;
                };
                self.translation = Editor::for_service(config, c, false, false);
                tracing::debug!(
                    provider = c.engine,
                    active = c.id == config.translation.id,
                    "saved service opened"
                );
            }
            DeleteService(id) if !confirmed => {
                self.confirm_delete(id);
                return SettingsOutcome::Redraw;
            }
            DeleteService(id) | ActivateService(id) => {
                let mut next = config.clone();
                let deleting = matches!(action, DeleteService(_));
                let change = if deleting {
                    next.delete_service(id)
                } else {
                    next.activate_service(id)
                };
                let result = change.and_then(|_| {
                    Changes::new(&System).commit(&mut self.config, next, &AppConfig::config_path())
                });
                match result {
                    Ok(clean) => {
                        self.translation = Editor::new(&self.config, false);
                        let status = if !clean {
                            t.storage_cleanup
                        } else if deleting {
                            t.tr_remove_saved
                        } else {
                            t.tr_active_saved
                        };
                        self.set_status(status.into(), !clean);
                        tracing::info!(
                            deleting,
                            provider = self.config.translation.engine,
                            "service selection committed"
                        );
                        self.body_scroll_y = 0.;
                        return SettingsOutcome::ConfigUpdated(
                            self.config.clone(),
                            ConfigChange::ServicesSaved,
                        );
                    }
                    Err(err) => {
                        self.translation.report_error(err);
                        self.note_error(err);
                        return SettingsOutcome::Redraw;
                    }
                }
            }
            _ => return SettingsOutcome::None,
        }
        self.navigation.locate(Destination::Field(
            SettingsCategory::Translation,
            Field::Name,
        ));
        self.body_scroll_y = 0.;
        SettingsOutcome::Redraw
    }

    pub(super) fn service_action(&mut self, action: SettingsButtonKind) -> SettingsOutcome {
        use SettingsButtonKind::*;
        let click_x = (self.navigation.focus != Some(action)).then_some(self.cursor_logical.x);
        let editor = match self.active_category {
            SettingsCategory::Proxy => &mut self.proxy,
            SettingsCategory::Translation => &mut self.translation,
            _ => return SettingsOutcome::None,
        };
        editor.poll();
        if matches!(action, SaveService | ClearCredential | ClearProxyCredential) {
            editor.test = None;
        }
        let result = match action {
            EditField(id) => {
                editor.focus(Some(id));
                if let Some(click_x) = click_x
                    && let Some((_, _, positions)) = self
                        .layout
                        .field_positions
                        .iter()
                        .find(|(field, _, _)| *field == id)
                    && let Some(index) = super::navigation::closest_cursor(positions, click_x)
                {
                    editor.cursor = index.min(editor.cursor);
                }
                Ok(())
            }
            RevertService => {
                let target = if editor.creating {
                    &self.config.translation
                } else {
                    &editor.original
                };
                *editor = Editor::for_service(&self.config, target, editor.is_proxy, false);
                self.status_message = i18n::t().settings_status_ready.into();
                self.status_is_error = false;
                tracing::info!(proxy_page = editor.is_proxy, "service draft reverted");
                self.body_scroll_y = 0.;
                Ok(())
            }
            SaveService => {
                editor.focus(None);
                if !editor.dirty {
                    return SettingsOutcome::Redraw;
                }
                let inactive = !editor.is_proxy
                    && !editor.creating
                    && editor.translation.id != self.config.translation.id;
                match editor.persist(&mut self.config) {
                    Err(msg) => Err(msg),
                    Ok(clean) => {
                        let t = i18n::t();
                        self.set_status(
                            if inactive && clean {
                                t.tr_edit_saved
                            } else if clean {
                                t.settings_status_pref_saved
                            } else {
                                t.storage_cleanup
                            }
                            .into(),
                            !clean,
                        );
                        return SettingsOutcome::ConfigUpdated(
                            self.config.clone(),
                            ConfigChange::ServicesSaved,
                        );
                    }
                }
            }
            TestService | FetchModels => editor.test(&self.window, action == FetchModels),
            ClearCredential | ClearProxyCredential => {
                editor.paste = None;
                editor.focus = None;
                editor.clear(editor.is_proxy || action == ClearProxyCredential)
            }
            _ => return SettingsOutcome::None,
        };
        if let Err(msg) = result {
            tracing::warn!(?action, "service action failed");
            editor.checked = action == TestService;
            editor.result = Some((msg.into(), true));
            self.reveal_issue();
            self.note_error(msg);
        }
        SettingsOutcome::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footer_distinguishes_initial_state_draft_and_saved_tests_on_both_pages() {
        use SettingsCategory::*;
        let t = i18n::t();
        for page in [Proxy, Translation] {
            let mut v = ServiceView::default();
            let status = |v: &ServiceView<'_>| footer(page, v, t.settings_status_ready).to_owned();
            assert_eq!(status(&v), t.form_save_hint);
            v.dirty = true;
            assert_eq!(status(&v), t.form_dirty);
            v.result = Some(("connected", false));
            v.checked = true;
            assert_eq!(
                status(&v),
                if page == Proxy {
                    t.form_draft_ok
                } else {
                    t.form_test_passed
                }
            );
            v.result = Some(("failed", true));
            assert_eq!(status(&v), t.form_draft_failed);
            v.dirty = false;
            assert_eq!(status(&v), t.form_saved_failed);
            v.result = Some(("connected", false));
            assert_eq!(status(&v), t.form_saved_ok);
        }
        assert_eq!(
            footer(General, &ServiceView::default(), t.settings_status_ready),
            t.settings_status_ready
        );
    }

    #[test]
    fn clearing_then_typing_and_erasing_never_recovers_old_auth() {
        let mut network_proxy = NetworkProxy::custom("https://example.org:8443").unwrap();
        network_proxy.credential_id = "a".repeat(32);
        let config = AppConfig {
            network_proxy,
            ..Default::default()
        };
        let mut e = Editor::new(&config, true);
        assert!(e.view().saved_proxy);
        e.clear(true).unwrap();
        e.clear(true).unwrap();
        e.focus(Some(Field::Password));
        e.insert("replacement", false, false);
        assert_eq!(e.policy().unwrap_err(), i18n::t().proxy_username_invalid);
        e.selected = true;
        e.insert("", true, false);
        assert!(e.policy().unwrap().credential_id.is_empty());
        assert!(!e.view().saved_proxy);
        assert!(e.dirty);
        assert!(Editor::new(&config, true).view().saved_proxy);
    }

    #[test]
    fn translation_form_tabs_pastes_and_invalidates_stale_reads() {
        let mut cfg = AppConfig::default();
        let mut e = Editor::new(&cfg, false);
        e.choose(DropdownId::TranslationEngine, 2);
        assert!(e.save(&mut cfg).is_err());
        assert_eq!(cfg.translation.engine, 0);
        e.tab(false);
        assert_eq!(e.focus, Some(Field::Name));
        e.tab(false);
        assert_eq!(e.focus, Some(Field::Url));
        e.insert("https://example.org/v1", false, false);
        e.tab(false);
        assert_eq!(e.focus, Some(Field::Model));
        let (tx, rx) = mpsc::channel();
        e.paste = Some(rx);
        e.poll();
        tx.send(Some("模型🧪\n".into())).unwrap();
        e.poll();
        assert_eq!(e.translation.model, "模型🧪");
        e.insert("", true, false);
        assert_eq!(e.translation.model, "模型");
        e.tab(false);
        assert_eq!(e.focus, Some(Field::Key));
        e.insert("dummy-secret", false, false);
        assert_eq!(e.view().key_mask.chars().count(), 12);
        assert_ne!(e.view().key_mask, e.secret);
        let (tx, rx) = mpsc::channel();
        e.paste = Some(rx);
        e.choose(DropdownId::TranslationEngine, 1);
        assert!(tx.send(Some("late".into())).is_err());
        assert!(e.secret.is_empty());
        e.tab(true);
        assert_eq!(e.focus, Some(Field::Key));
        e.tab(true);
        assert_eq!(e.focus, Some(Field::Region));
        assert_eq!(e.save(&mut cfg), Err(i18n::t().tr_missing_region));
        e.choose(DropdownId::TranslationEngine, 0);
        e.choose(DropdownId::TranslationTarget, 3);
        e.save(&mut cfg).unwrap();
        assert_eq!(cfg.translation.target, 3);
        assert!(!e.dirty);
        let raw = toml::to_string(&cfg).unwrap();
        assert!(!raw.contains("dummy-secret"));
        let restored = toml::from_str::<AppConfig>(&raw).unwrap();
        cfg.reset_page(SettingsCategory::Translation);
        assert_eq!(cfg.translation.target, 0);
        cfg.restore_page(SettingsCategory::Translation, restored);
        assert_eq!(cfg.translation.target, 3);
    }

    #[test]
    fn proxy_form_validates_ipv6_auth_bypass_and_preserves_address() {
        let mut cfg = AppConfig::default();
        let mut e = Editor::new(&cfg, true);
        e.choose(DropdownId::NetworkProxy, 2);
        e.choose(DropdownId::ProxyProtocol, 3);
        e.proxy.host = "::1".into();
        e.proxy.port = "0".into();
        assert_eq!(e.save(&mut cfg), Err(i18n::t().proxy_port_invalid));
        assert_eq!(cfg.network_proxy.mode, ProxyMode::System);
        e.proxy.port = "1080".into();
        e.proxy.username = "a:b".into();
        assert!(e.proxy.policy("p").is_err());
        e.proxy.username.clear();
        assert!(e.proxy.policy("password-without-user").is_err());
        e.proxy.bypass = "bad/path".into();
        assert!(e.save(&mut cfg).is_err());
        e.proxy.bypass = "localhost, .example.org, ::1".into();
        e.save(&mut cfg).unwrap();
        assert_eq!(cfg.network_proxy.bypass, "localhost,.example.org,::1");
        assert_eq!(cfg.network_proxy.address(), "socks5h://[::1]:1080");
        e.choose(DropdownId::NetworkProxy, 1);
        e.save(&mut cfg).unwrap();
        assert_eq!(cfg.network_proxy.mode, ProxyMode::Direct);
        assert_eq!(cfg.network_proxy.address(), "socks5h://[::1]:1080");
        e.choose(DropdownId::NetworkProxy, 2);
        e.focus(Some(Field::Password));
        e.insert("pending", false, false);
        e.focus(Some(Field::Username));
        e.insert("another", false, false);
        assert!(e.secret.is_empty());
        assert!(e.proxy_secret.is_empty());
        e.clear(true).unwrap();
        assert!(e.confirming_proxy);
        e.focus(None);
        assert!(!e.confirming_proxy);
    }

    #[test]
    fn dirty_restores_and_service_policy_does_not_mutate_global() {
        let config = AppConfig::default();
        let mut e = Editor::new(&config, false);
        e.choose(DropdownId::TranslationEngine, 3);
        assert!(e.dirty);
        assert_eq!(e.translation.url, "https://api.deepseek.com");
        assert!(e.service_draft().unwrap().proxy.is_none());
        e.choose(DropdownId::ServiceProxy, 2);
        assert_eq!(
            e.service_draft().unwrap().proxy.unwrap().mode,
            ProxyMode::Direct
        );
        assert_eq!(config.network_proxy.mode, ProxyMode::System);
        e.choose(DropdownId::ServiceProxy, 0);
        e.choose(DropdownId::TranslationEngine, 0);
        assert!(!e.dirty);
        let mut p = Editor::new(&config, true);
        p.choose(DropdownId::NetworkProxy, 2);
        p.focus(Some(Field::Username));
        p.insert("not-a-real-private-name", false, false);
        assert!(!p.view().username.contains("private-name"));
        p.choose(DropdownId::NetworkProxy, 0);
        assert!(!p.dirty);
    }

    #[test]
    fn switching_endpoint_drops_key_and_directory_and_rejects_inline_credentials() {
        let mut cfg = AppConfig::default();
        cfg.translation.engine = 3;
        cfg.translation.url = PROVIDERS[3].base.into();
        cfg.translation.credential_id = "1".repeat(32);
        let mut e = Editor::new(&cfg, false);
        e.focus(Some(Field::Key));
        e.insert("password", false, false);
        e.models = (0..16).map(|id| id.to_string()).collect();
        e.choose(DropdownId::TranslationModel, MODEL_PAGE);
        assert!(e.show_models());
        e.choose(DropdownId::TranslationModel, 1);
        assert_eq!(e.translation.model, "7");
        e.focus(Some(Field::Url));
        e.selected = true;
        e.insert("https://user:bad@hidden.invalid", false, false);
        assert_eq!(e.translation.url, cfg.translation.url);
        assert!(e.result.as_ref().unwrap().1);
        e.insert("https://other.invalid", false, false);
        assert!(e.secret.is_empty() && e.models.is_empty());
        assert!(e.service_draft().unwrap().credential_id.is_empty());
        assert!(!e.view().saved_key);
    }

    #[test]
    fn edits_cancel_old_tests_and_pending_clipboard() {
        let mut e = Editor::new(&AppConfig::default(), false);
        e.choose(DropdownId::TranslationEngine, 1);
        e.focus(Some(Field::Region));
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        e.test = Some(TestJob {
            models: false,
            rx,
            cancel: cancel.clone(),
        });
        e.insert("eastasia", false, false);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(tx.send(Ok(Reply::Tested("stale".into()))).is_err());
        e.poll();
        assert!(e.result.is_none());
        let (tx, rx) = mpsc::channel();
        e.paste = Some(rx);
        e.tab(false);
        assert!(tx.send(Some("late".into())).is_err());
        assert!(e.secret.is_empty());
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;
    #[test]
    fn composing_name_does_not_publish_or_insert_into_sensitive_fields() {
        use winit::event::Ime;
        let cfg = AppConfig::default();
        let mut editor = Editor::new(&cfg, false);
        editor.focus(Some(Field::Name));
        let old = editor.translation.name.clone();
        editor.name_ime(Ime::Preedit("ming".into(), None));
        assert!(editor.composing());
        assert_eq!(editor.translation.name, old);
        assert!(!editor.dirty);
        editor.name_ime(Ime::Commit("名称".into()));
        assert!(editor.dirty && !editor.composing());
        assert!(editor.translation.name.ends_with("名称"));
        editor.focus(Some(Field::Key));
        editor.name_ime(Ime::Commit("stale".into()));
        assert!(editor.secret.is_empty());
    }

    #[test]
    fn invalid_draft_points_to_its_field_without_mutating_active_config() {
        let t = i18n::t();
        let cfg = AppConfig::default();
        let mut editor = Editor::new(&cfg, true);
        editor.choose(DropdownId::NetworkProxy, 2);
        for (error, expected) in [
            (t.proxy_port_invalid, Field::Port),
            (t.proxy_host_invalid, Field::Host),
            (t.proxy_username_invalid, Field::Username),
            (t.proxy_password_missing, Field::Password),
            (t.proxy_bypass_invalid, Field::Bypass),
        ] {
            editor.report_error(error);
            assert_eq!(editor.view().invalid, Some(expected));
        }
        editor.report_error(t.network_timeout);
        assert_eq!(editor.view().invalid, None);
        assert_eq!(cfg.network_proxy.mode, ProxyMode::System);
        editor = Editor::new(&cfg, false);
        editor.choose(DropdownId::TranslationEngine, 1);
        editor.report_error(t.tr_missing_region);
        assert_eq!(editor.view().invalid, Some(Field::Region));
        editor.choose(DropdownId::TranslationEngine, 2);
        editor.translation.model.clear();
        editor.report_error(t.tr_endpoint);
        assert_eq!(editor.view().invalid, Some(Field::Model));
        editor.report_error(t.tr_missing_key);
        assert_eq!(editor.view().invalid, Some(Field::Key));
    }
}
