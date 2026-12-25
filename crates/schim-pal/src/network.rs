//! Snapshot the active policy once per transfer, including component downloads.
use crate::PalError;
use schim_core::network::{NetworkProxy, ProxyMode};
use std::{
    process::Command,
    sync::{LazyLock, RwLock},
};

static POLICY: LazyLock<RwLock<NetworkProxy>> = LazyLock::new(Default::default);

pub fn set_proxy(proxy: &NetworkProxy) {
    *POLICY.write().unwrap() = proxy.clone();
}

pub fn proxy() -> NetworkProxy {
    POLICY.read().unwrap().clone()
}

pub fn configure_curl(cmd: &mut Command, policy: &NetworkProxy) -> Result<(), PalError> {
    match policy.mode {
        ProxyMode::System => (),
        ProxyMode::Direct => {
            cmd.args(["-q", "--noproxy", "*"]);
        }
        ProxyMode::Custom => {
            if policy.address().is_empty() {
                return Err(PalError::UpdateFailed(
                    schim_core::i18n::t().proxy_invalid.into(),
                ));
            }
            cmd.args(["-q", "--proxy", policy.address(), "--noproxy", ""]);
        }
    }
    Ok(())
}

pub fn transfer_error(code: Option<i32>, policy: &NetworkProxy, stderr: &[u8]) -> PalError {
    let t = schim_core::i18n::t();
    let detail = String::from_utf8_lossy(stderr);
    let reason = match code {
        Some(5 | 97) => t.proxy_failed,
        Some(7) if policy.mode == ProxyMode::Custom => t.proxy_failed,
        Some(6) => t.target_failed,
        Some(7 | 28) if policy.mode == ProxyMode::Direct => t.target_failed,
        _ if detail.contains("CONNECT tunnel failed") || detail.contains("proxy") => t.proxy_failed,
        _ => t.transfer_failed,
    };
    PalError::UpdateFailed(format!("{reason} (curl {})", code.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_modes_override_curl_defaults() {
        let mut cmd = Command::new("curl");
        let mut p = NetworkProxy::default();
        configure_curl(&mut cmd, &p).unwrap();
        assert_eq!(cmd.get_args().count(), 0);
        p.mode = ProxyMode::Direct;
        configure_curl(&mut cmd, &p).unwrap();
        assert!(cmd.get_args().eq(["-q", "--noproxy", "*"]));
        let mut cmd = Command::new("curl");
        let p = NetworkProxy::custom("socks5h://localhost:1080").unwrap();
        configure_curl(&mut cmd, &p).unwrap();
        assert!(
            cmd.get_args()
                .eq(["-q", "--proxy", p.address(), "--noproxy", ""])
        );
        assert_ne!(
            transfer_error(Some(7), &p, &[]).to_string(),
            transfer_error(Some(6), &p, &[]).to_string()
        );
    }
}
