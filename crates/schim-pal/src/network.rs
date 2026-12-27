//! One policy snapshot per application transfer. All curl invocations,
//! including downloads, use the same typed request and private input pipe.
mod route;
#[cfg(test)]
mod tests;
mod transfer;

use crate::PalError;
use schim_core::{
    i18n,
    network::{NetworkProxy, ProxyMode},
};
use std::{
    path::Path,
    sync::{LazyLock, RwLock, atomic::AtomicBool},
};
use transfer::{Download, Request};

static POLICY: LazyLock<RwLock<NetworkProxy>> = LazyLock::new(Default::default);

pub fn set_proxy(proxy: &NetworkProxy) {
    *POLICY.write().unwrap() = proxy.clone();
}

pub fn proxy() -> NetworkProxy {
    POLICY.read().unwrap().clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Update,
    Notes,
    Checksum,
    Package,
    Component,
    Translation,
    Models,
    TranslationTest,
    ProxyTest,
}

impl Purpose {
    fn service(self) -> bool {
        matches!(
            self,
            Self::Translation | Self::Models | Self::TranslationTest
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Config,
    Credentials,
    Launch,
    Dns,
    ProxyDns,
    Connect,
    ProxyConnect,
    ProxyAuth,
    Tls,
    Timeout,
    RateLimit,
    Http,
    Cancelled,
    TooLarge,
    Transfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub stage: Stage,
    pub status: u16,
    pub code: Option<i32>,
    pub retry_after_secs: Option<u32>,
}
impl Failure {
    fn new(stage: Stage) -> Self {
        Self {
            stage,
            status: 0,
            code: None,
            retry_after_secs: None,
        }
    }

    /// Localize at the boundary. Never embed a URL, curl stderr or a server body.
    pub fn message(self) -> String {
        let t = i18n::t();
        let reason = match self.stage {
            Stage::RateLimit => {
                if let Some(wait) = self.retry_after_secs {
                    let message = i18n::fill(t.network_rate_wait, &[&wait.div_ceil(60)]);
                    return format!("{message} (HTTP {})", self.status);
                }
                t.network_rate
            }
            Stage::Config => t.proxy_invalid,
            Stage::Credentials => t.proxy_password_missing,
            Stage::Dns => t.network_dns,
            Stage::ProxyDns => t.network_proxy_dns,
            Stage::Connect => t.target_failed,
            Stage::ProxyConnect => t.proxy_failed,
            Stage::ProxyAuth => t.proxy_auth_failed,
            Stage::Tls => t.network_tls,
            Stage::Timeout => t.network_timeout,
            Stage::Http => match self.status {
                401 | 403 => t.network_permission,
                429 => t.network_rate,
                500..=599 => t.network_server,
                _ => t.network_http,
            },
            _ => t.transfer_failed,
        };
        if self.status >= 300 {
            format!("{reason} (HTTP {})", self.status)
        } else if let Some(code) = self.code.filter(|n| *n != 0) {
            format!("{reason} (curl {code})")
        } else {
            reason.to_string()
        }
    }
}
impl From<Failure> for PalError {
    fn from(e: Failure) -> Self {
        if e.stage == Stage::Credentials {
            PalError::ProxyPasswordMissing
        } else {
            PalError::UpdateFailed(e.message())
        }
    }
}

/// Explain the effective route in settings using the same host parser as the transfer.
pub fn loopback_endpoint(url: &str) -> bool {
    route::Target::parse(url).is_some_and(|target| target.loopback)
}

pub fn secure_url(url: &str, allow_loopback: bool) -> bool {
    route::Target::parse(url)
        .is_some_and(|target| target.secure || (allow_loopback && target.loopback))
}

pub fn fetch_text_url(
    kind: Purpose,
    url: &str,
    agent: &str,
    seconds: u32,
) -> Result<String, PalError> {
    let policy = proxy();
    let mut request = Request::new(kind, url, &policy);
    request.agent = Some(agent);
    request.seconds = seconds;
    let bytes = request.send(&AtomicBool::new(false), None)?;
    String::from_utf8(bytes).map_err(|_| PalError::UpdateFailed(i18n::t().transfer_failed.into()))
}

/// Caller supplies a fresh destination. Never remove files not created by this request.
pub fn download_file_with_progress(
    kind: Purpose,
    url: &str,
    dest: &Path,
    agent: &str,
    total: u64,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    let policy = proxy();
    let mut request = Request::new(kind, url, &policy);
    request.agent = Some(agent);
    request.seconds = 600;
    match request.send(
        cancel,
        Some(Download {
            dest,
            total,
            progress,
        }),
    ) {
        Ok(_) => Ok(true),
        Err(e) if e.stage == Stage::Cancelled => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Translation, model discovery and their tests share endpoint and proxy validation.
pub struct ServiceRequest<'a> {
    pub kind: Purpose,
    pub url: &'a str,
    pub headers: &'a [String],
    pub body: Option<&'a str>,
    pub proxy: Option<&'a NetworkProxy>,
    pub password: Option<&'a str>,
    pub basic: Option<(&'a str, &'a str)>,
}
impl ServiceRequest<'_> {
    pub fn send(self, cancel: &AtomicBool) -> Result<Vec<u8>, Failure> {
        if !self.kind.service() {
            return Err(Failure::new(Stage::Config));
        }
        let global;
        let policy = match self.proxy {
            Some(p) => p,
            None => {
                global = proxy();
                &global
            }
        };
        let mut request = Request::new(self.kind, self.url, policy);
        request.override_proxy = self.proxy.is_some();
        // An old custom draft may still have a password while the user previews
        // inheritance. It must never authenticate against the global server.
        request.password = self.proxy.and(self.password);
        request.basic = self.basic;
        request.headers = self.headers;
        request.body = self.body;
        request.send(cancel, None)
    }
}

pub fn test_connection(
    policy: &NetworkProxy,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(), PalError> {
    // A custom proxy test must exercise the server even if GitHub is excluded.
    let mut probe = policy.clone();
    probe.bypass.clear();
    let mut request = Request::new(Purpose::ProxyTest, "https://api.github.com/", &probe);
    request.seconds = 10;
    request.password = password;
    request.send(cancel, None).map(|_| ()).map_err(Into::into)
}
fn proxy_config(policy: &NetworkProxy, password: Option<&str>) -> Result<String, PalError> {
    use crate::credentials::{self, System};
    if policy.mode != ProxyMode::Custom {
        return Ok(String::new());
    }
    // A password-only edit keeps the stored account, but changing the
    // endpoint or account must never send the old password to the new one.
    let stored = if policy.credential_id.is_empty() {
        None
    } else {
        Some(
            credentials::read(&System, &policy.credential_id, &policy.scope())
                .map_err(|_| PalError::ProxyPasswordMissing)?,
        )
    };
    let username = stored
        .as_ref()
        .map_or(policy.username.as_str(), |r| &r.username);
    let password = password.or_else(|| stored.as_ref().map(|r| r.value.as_str()));
    if username.is_empty() && password.is_none() {
        return Ok(String::new());
    }
    let password = password.ok_or(PalError::ProxyPasswordMissing)?;
    if username.is_empty()
        || username.contains(':')
        || username.chars().any(char::is_control)
        || (!policy.username.is_empty() && policy.username != username)
        || password.is_empty()
        || password.chars().any(char::is_control)
        || !policy.valid_options()
    {
        return Err(PalError::ProxyPasswordMissing);
    }
    let pair = format!("{username}:{password}")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let negotiate = if policy.address().starts_with("http") {
        "proxy-anyauth\n"
    } else {
        ""
    };
    Ok(format!("{negotiate}proxy-user = \"{pair}\"\n"))
}
