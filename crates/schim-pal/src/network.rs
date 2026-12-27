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
}
impl Failure {
    fn new(stage: Stage) -> Self {
        Self {
            stage,
            status: 0,
            code: None,
        }
    }

    /// Localize at the boundary. Never embed a URL, curl stderr or a server body.
    pub fn message(self) -> String {
        let t = i18n::t();
        let reason = match self.stage {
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
        request.password = self.password;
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
pub fn password_entry(policy: &NetworkProxy) -> Result<keyring::Entry, PalError> {
    // Do not reuse a password after the user edits the endpoint or the account.
    keyring::Entry::new(
        "Schim.Proxy",
        &format!("{}|{}", policy.address(), policy.username),
    )
    .map_err(|_| PalError::UpdateFailed(schim_core::i18n::t().tr_credentials.into()))
}

fn proxy_config(policy: &NetworkProxy, password: Option<&str>) -> Result<String, PalError> {
    if policy.mode != ProxyMode::Custom || policy.username.is_empty() {
        return Ok(String::new());
    }
    let t = schim_core::i18n::t();
    let saved;
    let password = match password {
        Some(value) => value,
        None => {
            saved = password_entry(policy)?
                .get_password()
                .map_err(|_| PalError::ProxyPasswordMissing)?;
            &saved
        }
    };
    if password.is_empty() || password.chars().any(char::is_control) || !policy.valid_options() {
        return Err(PalError::UpdateFailed(t.proxy_invalid.into()));
    }
    let pair = format!("{}:{password}", policy.username)
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let negotiate = if policy.address().starts_with("http") {
        "proxy-anyauth\n"
    } else {
        ""
    };
    Ok(format!("{negotiate}proxy-user = \"{pair}\"\n"))
}
