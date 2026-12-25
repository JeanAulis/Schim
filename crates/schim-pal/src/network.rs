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

// curl itself reads environment settings but not OS static proxy preferences.
// Supply a fallback for HTTPS transfers without overriding inherited settings.
fn system_proxy() -> Option<NetworkProxy> {
    if ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
    {
        return None;
    }
    static_proxy()
}

#[cfg(target_os = "macos")]
fn static_proxy() -> Option<NetworkProxy> {
    let output = Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    let settings = String::from_utf8_lossy(&output.stdout);
    let get = |name: &str| {
        settings
            .lines()
            .filter_map(|line| line.trim().split_once(" : "))
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v)
    };
    for (prefix, scheme) in [("HTTPS", "http"), ("SOCKS", "socks5h")] {
        if get(&format!("{prefix}Enable")) == Some("1") {
            let host = get(&format!("{prefix}Proxy"))?;
            let port = get(&format!("{prefix}Port"))?;
            return NetworkProxy::custom(&format!("{scheme}://{host}:{port}"));
        }
    }
    None
}

#[cfg(windows)]
fn static_proxy() -> Option<NetworkProxy> {
    use std::os::windows::process::CommandExt;
    let root = std::path::PathBuf::from(std::env::var_os("SystemRoot")?);
    let out = Command::new(root.join(r"System32\reg.exe"))
        .creation_flags(0x08000000)
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
        ])
        .output()
        .ok()?;
    let settings = String::from_utf8_lossy(&out.stdout);
    let get = |name: &str| {
        settings
            .lines()
            .map(str::split_whitespace)
            .find_map(|mut fields| {
                if fields.next()? != name {
                    return None;
                }
                fields.nth(1)
            })
    };
    if get("ProxyEnable")? != "0x1" {
        return None;
    }
    let servers = get("ProxyServer")?;
    let server = if servers.contains('=') {
        servers.split(';').find_map(|s| s.strip_prefix("https="))?
    } else {
        servers
    };
    NetworkProxy::custom(&format!("http://{server}"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn static_proxy() -> Option<NetworkProxy> {
    None
}

pub fn configure_curl(cmd: &mut Command, policy: &NetworkProxy) -> Result<(), PalError> {
    debug_assert!(cmd.get_args().next().is_none());
    cmd.arg("-q");
    if policy.mode != ProxyMode::System {
        for key in ["http_proxy", "https_proxy", "all_proxy", "no_proxy"] {
            cmd.env_remove(key).env_remove(key.to_ascii_uppercase());
        }
    }
    match policy.mode {
        ProxyMode::System => {
            if let Some(proxy) = system_proxy() {
                cmd.args(["--proxy", proxy.address()]);
            }
        }
        ProxyMode::Direct => {
            cmd.args(["--noproxy", "*"]);
        }
        ProxyMode::Custom => {
            if policy.address().is_empty() {
                return Err(PalError::UpdateFailed(
                    schim_core::i18n::t().proxy_invalid.into(),
                ));
            }
            cmd.args(["--proxy", policy.address(), "--noproxy", ""]);
        }
    }
    Ok(())
}

pub fn transfer_error(code: Option<i32>, policy: &NetworkProxy, stderr: &[u8]) -> PalError {
    let t = schim_core::i18n::t();
    let detail = String::from_utf8_lossy(stderr);
    let reason = match code {
        Some(5 | 97) => t.proxy_failed,
        Some(7)
            if policy.mode == ProxyMode::Custom
                || (policy.mode == ProxyMode::System
                    && (detail.contains("127.0.0.1")
                        || detail.contains("localhost")
                        || detail.contains("::1"))) =>
        {
            t.proxy_failed
        }
        Some(6) => t.target_failed,
        Some(7 | 28) if policy.mode == ProxyMode::Direct => t.target_failed,
        _ if detail.contains("CONNECT tunnel failed") || detail.contains("proxy") => t.proxy_failed,
        _ => t.transfer_failed,
    };
    PalError::UpdateFailed(format!("{reason} (curl {})", code.unwrap_or_default()))
}

/// Pass dialog data separately from script source.
pub fn prompt_proxy(current: &str) -> std::io::Result<Option<String>> {
    let t = schim_core::i18n::t();
    let initial = if current.is_empty() {
        "http://127.0.0.1:7890"
    } else {
        current
    };
    #[cfg(target_os="macos")]
    let output = Command::new("/usr/bin/osascript").args(["-e",r#"on run argv
try
return text returned of (display dialog (item 1 of argv) default answer (item 2 of argv) with title "Schim")
on error number -128
return ""
end try
end run"#,t.proxy_prompt,initial]).output()?;
    #[cfg(windows)]
    let output = crate::windows::dialogs::powershell(
        r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName Microsoft.VisualBasic
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
[Microsoft.VisualBasic.Interaction]::InputBox($env:S_PROMPT,'Schim',$env:S_ADDRESS)
"#,
    )
    .env("S_PROMPT", t.proxy_prompt)
    .env("S_ADDRESS", initial)
    .output()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let output = Command::new("zenity")
        .args(["--entry", "--text", t.proxy_prompt, "--entry-text", initial])
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other("proxy dialog failed"));
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!value.is_empty()).then_some(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_ignores_curlrc_first() {
        let mut cmd = Command::new("curl");
        configure_curl(&mut cmd, &NetworkProxy::default()).unwrap();
        assert_eq!(cmd.get_args().next().unwrap(), "-q");
        assert_eq!(cmd.get_args().filter(|a| *a == "-q").count(), 1);
    }

    #[test]
    fn explicit_modes_override_curl_defaults() {
        let mut cmd = Command::new("curl");
        let mut p = NetworkProxy::default();

        cmd.env("HTTPS_PROXY", "http://127.0.0.1:7897");
        p.mode = ProxyMode::Direct;
        configure_curl(&mut cmd, &p).unwrap();
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "HTTPS_PROXY" && value.is_none())
        );
        assert!(cmd.get_args().eq(["-q", "--noproxy", "*"]));
        let mut cmd = Command::new("curl");
        cmd.env("NO_PROXY", "*")
            .env("all_proxy", "http://127.0.0.1:7897");
        let p = NetworkProxy::custom("socks5h://localhost:1080").unwrap();
        configure_curl(&mut cmd, &p).unwrap();
        assert!(
            cmd.get_args()
                .eq(["-q", "--proxy", p.address(), "--noproxy", ""])
        );
        assert!(cmd.get_envs().all(|(_, value)| value.is_none()));
        assert_eq!(
            transfer_error(
                Some(7),
                &NetworkProxy::default(),
                b"Failed to connect to 127.0.0.1 port 7897"
            )
            .to_string(),
            transfer_error(Some(7), &p, &[]).to_string()
        );
        assert_ne!(
            transfer_error(Some(7), &p, &[]).to_string(),
            transfer_error(Some(6), &p, &[]).to_string()
        );
    }
}
