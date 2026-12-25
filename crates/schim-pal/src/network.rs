//! Snapshot the active policy once per transfer, including component downloads.
use crate::PalError;
use schim_core::network::{NetworkProxy, ProxyMode};
use std::{
    process::{Child, Command, Stdio},
    sync::{Arc, LazyLock, Mutex, RwLock},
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
    if !output.status.success() {
        return None;
    }
    parse_scutil(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(any(target_os = "macos", test))]
fn parse_scutil(settings: &str) -> Option<NetworkProxy> {
    let get = |name: &str| {
        settings
            .lines()
            .filter_map(|line| line.trim().split_once(" : "))
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v)
    };
    for (prefix, scheme) in [("HTTPS", "http"), ("SOCKS", "socks5h")] {
        if get(&format!("{prefix}Enable")) == Some("1") {
            let (Some(host), Some(port)) = (
                get(&format!("{prefix}Proxy")),
                get(&format!("{prefix}Port")),
            ) else {
                continue;
            };
            let address = if host.contains(':') && !host.starts_with('[') {
                format!("{scheme}://[{host}]:{port}")
            } else {
                format!("{scheme}://{host}:{port}")
            };
            if let Some(proxy) = NetworkProxy::custom(&address) {
                return Some(proxy);
            }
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
    if !out.status.success() {
        return None;
    }
    parse_registry(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(any(windows, test))]
fn parse_registry(settings: &str) -> Option<NetworkProxy> {
    let get = |name: &str, kind: &str| {
        settings.lines().find_map(|line| {
            let (key, tail) = line.trim().split_once(char::is_whitespace)?;
            let (ty, value) = tail.trim_start().split_once(char::is_whitespace)?;
            (key.eq_ignore_ascii_case(name) && ty.eq_ignore_ascii_case(kind)).then(|| value.trim())
        })
    };
    if get("ProxyEnable", "REG_DWORD")? != "0x1" {
        return None;
    }
    let servers = get("ProxyServer", "REG_SZ")?;
    for (protocol, scheme) in [("https", "http"), ("socks", "socks5h"), ("", "http")] {
        for entry in servers.split(';') {
            let (key, value) = entry.split_once('=').unwrap_or(("", entry));
            if !key.trim().eq_ignore_ascii_case(protocol) {
                continue;
            }
            let value = value.trim();
            let address = match value.split_once("://") {
                Some((prefix, rest)) => format!("{}://{rest}", prefix.to_ascii_lowercase()),
                None => format!("{scheme}://{value}"),
            };
            if let Some(proxy) = NetworkProxy::custom(&address) {
                return Some(proxy);
            }
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn static_proxy() -> Option<NetworkProxy> {
    None
}

/// Call before adding any arguments so -q is the first curl option.
pub fn configure_curl(cmd: &mut Command, policy: &NetworkProxy) -> Result<(), PalError> {
    debug_assert!(cmd.get_args().next().is_none());
    if policy.mode == ProxyMode::Custom && policy.address().is_empty() {
        return Err(PalError::UpdateFailed(
            schim_core::i18n::t().proxy_invalid.into(),
        ));
    }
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
            cmd.args(["--proxy", policy.address(), "--noproxy", ""]);
        }
    }
    Ok(())
}

pub fn transfer_error(code: Option<i32>, policy: &NetworkProxy, stderr: &[u8]) -> PalError {
    let detail = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let system_match = policy.mode == ProxyMode::System
        && code == Some(7)
        && (system_host_matches(&detail, "localhost:80")
            || system_host_matches(&detail, "127.0.0.1:80")
            || system_host_matches(&detail, "[::1]:80")
            || ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
                .iter()
                .filter_map(|key| std::env::var(key).ok())
                .any(|url| system_host_matches(&detail, &url))
            || system_proxy().is_some_and(|p| system_host_matches(&detail, p.address())));
    classify_error(code, policy.mode, &detail, system_match)
}

fn system_host_matches(detail: &str, url: &str) -> bool {
    let authority = url
        .split_once("://")
        .map_or(url, |(_, s)| s)
        .split('/')
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    let host = if let Some(ip) = authority.strip_prefix('[') {
        ip.split(']').next()
    } else {
        authority.split(':').next()
    }
    .unwrap_or_default();
    !host.is_empty()
        && detail
            .split_whitespace()
            .any(|word| word.trim_matches(['[', ']']).eq_ignore_ascii_case(host))
}

fn classify_error(
    code: Option<i32>,
    mode: ProxyMode,
    detail: &str,
    system_match: bool,
) -> PalError {
    let t = schim_core::i18n::t();
    let reason = match code {
        Some(6) => t.target_failed,
        Some(7 | 28) if mode == ProxyMode::Direct => t.target_failed,
        _ if mode == ProxyMode::Direct => t.transfer_failed,
        Some(5 | 97) => t.proxy_failed,
        Some(7) if mode == ProxyMode::Custom || system_match => t.proxy_failed,
        _ if detail.contains("connect tunnel failed") || detail.contains("proxy") => t.proxy_failed,
        _ => t.transfer_failed,
    };
    PalError::UpdateFailed(match code {
        Some(n) => format!("{reason} (curl {n})"),
        None => reason.into(),
    })
}

pub struct ProxyProcess(Arc<Mutex<Child>>);

impl Drop for ProxyProcess {
    fn drop(&mut self) {
        let mut child = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Pass dialog data separately from script source.
pub fn prompt_proxy(
    current: &str,
    finish: impl FnOnce(std::io::Result<Option<String>>) + Send + 'static,
) -> std::io::Result<ProxyProcess> {
    let t = schim_core::i18n::t();
    let initial = if current.is_empty() {
        "http://127.0.0.1:7890"
    } else {
        current
    };
    #[cfg(target_os="macos")]
    let child = Command::new("/usr/bin/osascript").args(["-e",r#"on run argv
activate
try
return text returned of (display dialog (item 1 of argv) default answer (item 2 of argv) with title "Schim")
on error number -128
return ""
end try
end run"#,t.proxy_prompt,initial]).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    #[cfg(windows)]
    let child = crate::windows::dialogs::powershell(
        r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$form = New-Object Windows.Forms.Form -Property @{
 Text='Schim'; TopMost=$true; StartPosition='CenterScreen'; FormBorderStyle='FixedDialog'
 MaximizeBox=$false; MinimizeBox=$false; ClientSize='520,155'
}
$label = New-Object Windows.Forms.Label -Property @{Text=$env:S_PROMPT; Location='12,12'; Size='496,50'}
$box = New-Object Windows.Forms.TextBox -Property @{Text=$env:S_ADDRESS; Location='12,65'; Width=496}
$ok = New-Object Windows.Forms.Button -Property @{Text='OK'; Location='342,110'; DialogResult='OK'}
$cancel = New-Object Windows.Forms.Button -Property @{Text='Cancel'; Location='430,110'; DialogResult='Cancel'}
$form.Controls.AddRange(@($label,$box,$ok,$cancel))
$form.AcceptButton=$ok
$form.CancelButton=$cancel
$form.Add_Shown({$form.Activate(); $box.Select(); $box.SelectAll()})
if ($form.ShowDialog() -eq 'OK') { $box.Text }
"#,
    )
    .env("S_PROMPT", t.proxy_prompt)
    .env("S_ADDRESS", initial)
    .stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let child = Command::new("zenity")
        .args(["--entry", "--text", t.proxy_prompt, "--entry-text", initial])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    use std::io::Read;
    let process = ProxyProcess(Arc::new(Mutex::new(child)));
    let child = process.0.clone();
    let mut stdout = child.lock().unwrap().stdout.take().unwrap();
    std::thread::Builder::new()
        .name("proxy-dialog".into())
        .spawn(move || {
            let mut read = || -> std::io::Result<Option<String>> {
                let mut bytes = Vec::new();
                stdout.read_to_end(&mut bytes)?;
                // Never hold the child lock while waiting for a live dialog.
                loop {
                    let status = child.lock().unwrap().try_wait()?;
                    if let Some(status) = status {
                        return dialog_result(
                            status.code(),
                            &bytes,
                            cfg!(not(any(windows, target_os = "macos"))),
                        );
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };

            finish(read());
        })?;
    Ok(process)
}

fn dialog_result(
    code: Option<i32>,
    stdout: &[u8],
    zenity: bool,
) -> std::io::Result<Option<String>> {
    if zenity && code == Some(1) {
        return Ok(None);
    }
    if code != Some(0) {
        return Err(std::io::Error::other("proxy dialog failed"));
    }
    let value = String::from_utf8_lossy(stdout).trim().to_owned();
    Ok((!value.is_empty()).then_some(value))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn dropping_dialog_reaps_child_before_reopen() {
        let child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let process = ProxyProcess(Arc::new(Mutex::new(child)));
        let handle = process.0.clone();
        drop(process);
        assert!(handle.lock().unwrap().try_wait().unwrap().is_some());
    }

    use super::*;
    #[test]
    fn dialog_status() {
        assert_eq!(dialog_result(Some(1), b"", true).unwrap(), None);
        assert!(dialog_result(Some(1), b"", false).is_err());
        assert!(dialog_result(None, b"", true).is_err());
        assert_eq!(dialog_result(Some(0), b" ", false).unwrap(), None);
        assert_eq!(
            dialog_result(Some(0), b" host ", true).unwrap().as_deref(),
            Some("host")
        );
    }

    #[test]
    fn errors() {
        use ProxyMode::*;
        let t = schim_core::i18n::t();
        let detail = "failed to connect to gateway.internal port 8080";
        assert!(system_host_matches(detail, "http://GATEWAY.internal:8080"));
        assert!(!system_host_matches(detail, "way.internal:8080"));
        assert!(system_host_matches(
            "connect to 10.0.0.2 port 80",
            "10.0.0.2:80"
        ));
        assert_eq!(
            classify_error(Some(7), System, detail, true).to_string(),
            PalError::UpdateFailed(format!("{} (curl 7)", t.proxy_failed)).to_string()
        );
        for (mode, code, msg, reason) in [
            (System, Some(5), "", t.proxy_failed),
            (Custom, Some(97), "", t.proxy_failed),
            (Direct, Some(5), "proxy", t.transfer_failed),
            (Direct, Some(7), "proxy", t.target_failed),
            (Direct, Some(28), "", t.target_failed),
            (System, Some(6), "", t.target_failed),
            (Custom, Some(7), "", t.proxy_failed),
            (System, Some(56), "Proxy CONNECT aborted", t.proxy_failed),
            (System, Some(56), "CONNECT tunnel failed", t.proxy_failed),
            (System, None, "", t.transfer_failed),
        ] {
            let mut policy = NetworkProxy::default();
            policy.mode = mode;
            let expected =
                code.map_or_else(|| reason.to_owned(), |n| format!("{reason} (curl {n})"));
            assert_eq!(
                transfer_error(code, &policy, msg.as_bytes()).to_string(),
                PalError::UpdateFailed(expected).to_string()
            );
        }
    }

    #[test]
    fn mac_fallback() {
        for partial in [
            "HTTPSProxy : foo",
            "HTTPSPort : 80",
            "HTTPSProxy : foo\nHTTPSPort : 0",
            "HTTPSProxy : ?\nHTTPSPort : 80",
        ] {
            let input = format!(
                "HTTPSEnable : 1\n{partial}\nSOCKSEnable : 1\nSOCKSProxy : ::1\nSOCKSPort : 1080"
            );
            assert_eq!(
                parse_scutil(&input).unwrap().address(),
                "socks5h://[::1]:1080"
            );
        }
        for host in ["::1", "[::1]"] {
            assert_eq!(
                parse_scutil(&format!(
                    "HTTPSEnable : 1\nHTTPSProxy : {host}\nHTTPSPort : 80"
                ))
                .unwrap()
                .address(),
                "http://[::1]:80"
            );
        }
    }

    #[test]
    fn windows_servers() {
        for (servers, expected) in [
            ("http=a:80; SOCKS=b:1080; HtTpS = c:443", "http://c:443"),
            ("default:80; https=bad; Socks=b:1080", "socks5h://b:1080"),
            ("https=https://c:443", "https://c:443"),
            ("socks5://b:1080", "socks5://b:1080"),
            ("default:80", "http://default:80"),
        ] {
            let input =
                format!("ProxyEnable REG_DWORD 0x1\r\n ProxyServer    REG_SZ    {servers}  ");
            assert_eq!(parse_registry(&input).unwrap().address(), expected);
            assert!(parse_registry(&input.replace("0x1", "0x0")).is_none());
        }
    }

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
