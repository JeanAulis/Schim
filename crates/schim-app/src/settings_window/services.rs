//! Page-local drafts. Only Save publishes settings to the running app.
use super::*;
use crate::config::services::Changes;
use crate::translate::{Config, LANG};
use schim_core::network::{NetworkProxy, ProxyMode};
use schim_pal::platform::{credentials::System, network};
use schim_render::settings_view::{PROTOCOLS, ServiceField as Field, ServiceView};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use winit::keyboard::{Key, NamedKey};

#[derive(Clone)]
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

struct TestJob {
    rx: mpsc::Receiver<Result<String, String>>,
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
    is_proxy: bool,
    secret: String,
    pub(super) focus: Option<Field>,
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
        Self {
            proxy: ProxyDraft::new(&config.network_proxy),
            translation: config.translation.clone(),
            is_proxy,
            secret: String::new(),
            focus: None,
            cursor: 0,
            selected: false,
            dirty: false,
            confirming: false,
            clearing: false,
            paste: None,
            test: None,
            result: None,
        }
    }
    pub(super) fn view(&self) -> ServiceView<'_> {
        let p = &self.proxy;
        let c = &self.translation;
        ServiceView {
            proxy_mode: p.mode,
            protocol: p.protocol,
            engine: c.engine,
            target: c.target,
            host: &p.host,
            port: &p.port,
            username: &p.username,
            bypass: &p.bypass,
            region: &c.region,
            url: &c.url,
            model: &c.model,
            secret_len: self.secret.chars().count(),
            focus: self.focus,
            cursor: self.cursor,
            select_all: self.selected,
            testing: self.test.is_some(),
            confirming: self.confirming,
            dirty: self.dirty,
            result: self.result.as_ref().map(|(s, e)| (s.as_str(), *e)),
        }
    }

    fn value(&mut self, id: Field) -> &mut String {
        match id {
            Field::Host => &mut self.proxy.host,
            Field::Port => &mut self.proxy.port,
            Field::Username => &mut self.proxy.username,
            Field::Bypass => &mut self.proxy.bypass,
            Field::Key | Field::Password => &mut self.secret,
            Field::Region => &mut self.translation.region,
            Field::Url => &mut self.translation.url,
            Field::Model => &mut self.translation.model,
        }
    }

    pub(super) fn focus(&mut self, id: Option<Field>) {
        self.paste = None;
        self.confirming = false;
        self.focus = id;
        self.cursor = id.map_or(0, |f| self.value(f).chars().count());
        self.selected = false;
    }
    fn modified(&mut self) {
        self.test = None;
        self.result = None;
        self.confirming = false;
        self.dirty = true;
    }
    pub(super) fn choose(&mut self, id: DropdownId, i: usize) {
        self.focus(None);
        match id {
            DropdownId::TranslationEngine if i < 3 && self.translation.engine != i => {
                self.translation.engine = i;
                self.secret.clear();
            }
            DropdownId::TranslationTarget if i < LANG.len() => self.translation.target = i,
            DropdownId::ProxyProtocol if i < PROTOCOLS.len() => {
                if self.proxy.protocol != i {
                    self.secret.clear();
                }
                self.proxy.protocol = i;
            }
            DropdownId::NetworkProxy if i < 3 => {
                self.proxy.mode = [ProxyMode::System, ProxyMode::Direct, ProxyMode::Custom][i]
            }
            _ => return,
        }
        self.modified();
    }
    fn tab(&mut self, reverse: bool) {
        use Field::*;
        let fields: &[Field] = if self.is_proxy {
            if self.proxy.mode == ProxyMode::Custom {
                &[Host, Port, Username, Password, Bypass]
            } else {
                &[]
            }
        } else {
            match self.translation.engine {
                1 => &[Region, Key],
                2 => &[Url, Model, Key],
                _ => &[],
            }
        };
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
        value.replace_range(range, text);
        // A pending password/key belongs to a specific server and account.
        if matches!(id, Field::Host | Field::Port | Field::Username | Field::Url) {
            self.secret.clear()
        }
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
            self.result = Some(match job.rx.try_recv() {
                Ok(Ok(message)) => (message, false),
                Ok(Err(message)) => (message, true),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => (i18n::t().tr_network.into(), true),
            });
            self.test = None;
        }
    }
    fn clear(&mut self) -> Result<(), &'static str> {
        if !self.confirming {
            self.confirming = true;
            return Ok(());
        }
        self.secret.clear();
        self.clearing = true;
        if self.is_proxy {
            self.proxy.username.clear();
            self.proxy.saved.credential_id.clear();
        } else {
            self.translation.credential_id.clear();
        }
        self.modified();
        self.result = Some((i18n::t().credential_pending.into(), false));
        Ok(())
    }

    fn stage(&self, config: &mut AppConfig, changes: &mut Changes<'_>) -> Result<(), &'static str> {
        let t = i18n::t();
        if self.is_proxy {
            let mut policy = self.proxy.policy(&self.secret)?;
            if policy.mode == ProxyMode::Custom {
                changes.proxy(&mut policy, &self.secret)?;
            }
            config.network_proxy = policy;
        } else {
            let mut c = self.translation.clone();
            if c.scope() != config.translation.scope() {
                c.credential_id.clear();
            }
            c.validate_provider(&self.secret).map_err(|e| e.text(t))?;
            if c.engine != 0 {
                if !self.clearing {
                    c.resolve_key(&self.secret).map_err(|e| e.text(t))?;
                }
                changes.service(&mut c, &self.secret)?;
            }
            config.translation = c;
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
        *self = Self::new(config, self.is_proxy);
        Ok(clean)
    }

    fn test(&mut self, window: &Arc<Window>) {
        if self.test.is_some() {
            return;
        }
        self.result = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let secret = self.secret.clone();
        let c = self.translation.clone();
        let p = self.proxy.clone();
        let proxy = self.is_proxy;
        let rx = background(window, move || {
            let t = i18n::t();
            if proxy {
                let policy = p.policy(&secret)?;
                network::test_connection(
                    &policy,
                    (!secret.is_empty()).then_some(secret.as_str()),
                    &stop,
                )
                .map_err(|e| match e {
                    schim_pal::PalError::UpdateFailed(s) => s,
                    schim_pal::PalError::ProxyPasswordMissing => t.proxy_password_missing.into(),
                    _ => t.proxy_failed.into(),
                })?;
                Ok(t.proxy_ok.to_string())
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
                    )
                    .map_err(|e| e.text(t))?;
                let output = result
                    .first()
                    .ok_or(t.tr_bad)?
                    .chars()
                    .take(120)
                    .collect::<String>();
                Ok(format!("{sample}  →  {output}"))
            }
        });
        self.test = Some(TestJob { rx, cancel });
    }
}

fn background<T: Send + 'static>(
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
    pub fn request_close(&mut self) -> SettingsOutcome {
        let page = if self.proxy.dirty
            && (self.active_category == SettingsCategory::Proxy || !self.translation.dirty)
        {
            SettingsCategory::Proxy
        } else if self.translation.dirty {
            SettingsCategory::Translation
        } else {
            return SettingsOutcome::CloseWindow;
        };
        self.switch_category(page);
        if let Some(editor) = self.editor() {
            editor.result = Some((i18n::t().form_close_hint.into(), true));
        }
        SettingsOutcome::Redraw
    }

    pub(super) fn editor(&mut self) -> Option<&mut Editor> {
        match self.active_category {
            SettingsCategory::Translation => Some(&mut self.translation),
            SettingsCategory::Proxy => Some(&mut self.proxy),
            _ => None,
        }
    }
    pub(super) fn service_action(&mut self, action: SettingsButtonKind) -> SettingsOutcome {
        use SettingsButtonKind::*;
        let click_x = self.cursor_logical.x;
        let editor = match self.active_category {
            SettingsCategory::Proxy => &mut self.proxy,
            SettingsCategory::Translation => &mut self.translation,
            _ => return SettingsOutcome::None,
        };
        editor.poll();
        if matches!(action, SaveService | ClearCredential) {
            editor.test = None;
        }
        let result = match action {
            EditField(id) => {
                editor.focus(Some(id));
                if let Some((_, _, positions)) = self
                    .layout
                    .field_positions
                    .iter()
                    .find(|(field, _, _)| *field == id)
                    && let Some((_, index)) = positions
                        .iter()
                        .min_by(|a, b| (a.0 - click_x).abs().total_cmp(&(b.0 - click_x).abs()))
                {
                    editor.cursor = (*index).min(editor.cursor);
                }
                Ok(())
            }
            RevertService => {
                *editor = Editor::new(&self.config, editor.is_proxy);
                self.body_scroll_y = 0.;
                Ok(())
            }
            SaveService => {
                editor.focus(None);
                match editor.persist(&mut self.config) {
                    Err(msg) => Err(msg),
                    Ok(clean) => {
                        let t = i18n::t();
                        self.set_status(
                            if clean {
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
            TestService => {
                editor.test(&self.window);
                Ok(())
            }
            ClearCredential => {
                editor.paste = None;
                editor.focus = None;
                editor.clear()
            }
            _ => return SettingsOutcome::None,
        };
        if let Err(msg) = result {
            editor.result = Some((msg.into(), true));
        }
        SettingsOutcome::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translation_form_tabs_pastes_and_invalidates_stale_reads() {
        let mut cfg = AppConfig::default();
        let mut e = Editor::new(&cfg, false);
        e.choose(DropdownId::TranslationEngine, 2);
        assert!(e.save(&mut cfg).is_err());
        assert_eq!(cfg.translation.engine, 0);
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
        assert_eq!(e.view().secret_len, 12);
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
        e.clear().unwrap();
        assert!(e.confirming);
        e.focus(None);
        assert!(!e.confirming);
    }

    #[test]
    fn edits_cancel_old_tests_and_pending_clipboard() {
        let mut e = Editor::new(&AppConfig::default(), false);
        e.choose(DropdownId::TranslationEngine, 1);
        e.focus(Some(Field::Region));
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        e.test = Some(TestJob {
            rx,
            cancel: cancel.clone(),
        });
        e.insert("eastasia", false, false);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(tx.send(Ok("stale".into())).is_err());
        e.poll();
        assert!(e.result.is_none());
        let (tx, rx) = mpsc::channel();
        e.paste = Some(rx);
        e.tab(false);
        assert!(tx.send(Some("late".into())).is_err());
        assert!(e.secret.is_empty());
    }
}
