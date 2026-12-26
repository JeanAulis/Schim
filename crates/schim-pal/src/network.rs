//! Snapshot the active policy once per transfer, including component downloads.
use crate::PalError;
use schim_core::network::{NetworkProxy, ProxyMode};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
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
    if policy.mode == ProxyMode::Custom && (policy.address().is_empty() || !policy.valid_options())
    {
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
            cmd.args(["--proxy", policy.address(), "--noproxy", &policy.bypass]);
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
        _ if detail.contains("407") || detail.contains("user was rejected") => t.proxy_auth_failed,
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

/// Send both credentials and the optional translation payload over the same private pipe.
/// Never put secrets on the command line, in the environment or in temporary files.
pub(crate) fn spawn_curl(
    cmd: &mut Command,
    policy: &NetworkProxy,
    password: Option<&str>,
    data: &str,
) -> Result<Child, PalError> {
    let mut config = proxy_config(policy, password)?;
    config.push_str(data);
    if config.is_empty() {
        cmd.stdin(Stdio::null());
    } else {
        cmd.args(["-K", "-"]).stdin(Stdio::piped());
    }
    let failed = |_| PalError::UpdateFailed(schim_core::i18n::t().transfer_failed.into());
    let mut child = cmd.spawn().map_err(failed)?;
    if let Some(mut input) = child.stdin.take() {
        // Large OCR payloads must not block cancellation or reading the response.
        std::thread::spawn(move || {
            let _ = input.write_all(config.as_bytes());
        });
    }
    Ok(child)
}

pub fn test_connection(policy: &NetworkProxy, password: Option<&str>) -> Result<(), PalError> {
    // A custom proxy test must exercise the server even if GitHub is excluded.
    let mut probe = policy.clone();
    probe.bypass.clear();
    let mut cmd = crate::platform::translation_curl_for(&probe, false)?;
    cmd.args(["-fsSI", "--max-time", "10", "https://api.github.com/"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let out = spawn_curl(&mut cmd, &probe, password, "")?
        .wait_with_output()
        .map_err(|_| PalError::UpdateFailed(schim_core::i18n::t().transfer_failed.into()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(transfer_error(out.status.code(), policy, &out.stderr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_only_travel_in_custom_mode_over_stdin() {
        let mut policy = NetworkProxy::custom("http://localhost:8888").unwrap();
        policy.username = "proxy user".into();
        policy.bypass = "example.org,::1".into();
        let mut cmd = Command::new("curl");
        configure_curl(&mut cmd, &policy).unwrap();
        assert!(cmd.get_args().any(|v| v == "example.org,::1"));
        assert!(!format!("{cmd:?}").contains("proxy user"));
        assert_eq!(
            proxy_config(&policy, Some("a:\"x\\y")).unwrap(),
            "proxy-anyauth\nproxy-user = \"proxy user:a:\\\"x\\\\y\"\n"
        );
        assert!(proxy_config(&policy, Some("bad\nvalue")).is_err());
        policy.mode = ProxyMode::System;
        assert!(proxy_config(&policy, Some("secret")).unwrap().is_empty());
        policy.mode = ProxyMode::Direct;
        assert!(proxy_config(&policy, None).unwrap().is_empty());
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

#[test]
fn curl_answers_proxy_challenge_without_exposing_password_in_args() {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::Duration,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut policy =
        NetworkProxy::custom(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    policy.username = "user".into();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        for attempt in 0..2 {
            let mut request = String::new();
            let mut reader = BufReader::new(&stream);
            while !request.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut request).unwrap(), 0)
            }
            assert!(request.starts_with("GET http://example.invalid/"));
            if attempt == 0 {
                assert!(!request.contains("Proxy-Authorization:"));
                stream.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"test\"\r\nContent-Length: 0\r\n\r\n").unwrap();
            } else {
                assert!(request.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"));
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
            }
        }
    });
    let mut cmd = crate::platform::translation_curl_for(&policy, false).unwrap();
    cmd.args(["-fsS", "--max-time", "5"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = spawn_curl(
        &mut cmd,
        &policy,
        Some("pass"),
        "url = \"http://example.invalid/\"\n",
    )
    .unwrap();
    assert!(!format!("{cmd:?}").contains("user:pass"));
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    assert_eq!(out.stdout, b"ok");
    server.join().unwrap();
}

#[test]
fn socks5h_passes_the_hostname_and_authenticates() {
    use std::{io::Read, net::TcpListener, time::Duration};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut p =
        NetworkProxy::custom(&format!("socks5h://{}", listener.local_addr().unwrap())).unwrap();
    p.username = "user".into();
    let server = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut version = [0; 2];
        client.read_exact(&mut version).unwrap();
        assert_eq!(version[0], 5);
        let mut methods = vec![0; version[1] as usize];
        client.read_exact(&mut methods).unwrap();
        assert!(methods.contains(&2));
        client.write_all(&[5, 2]).unwrap();
        let mut auth = [0; 11];
        client.read_exact(&mut auth).unwrap();
        assert_eq!(&auth, b"\x01\x04user\x04pass");
        client.write_all(&[1, 0]).unwrap();
        let mut connect = [0; 5];
        client.read_exact(&mut connect).unwrap();
        assert_eq!(&connect[..4], &[5, 1, 0, 3]);
        let mut domain = vec![0; connect[4] as usize];
        client.read_exact(&mut domain).unwrap();
        assert_eq!(domain, b"example.invalid");
        let mut port = [0; 2];
        client.read_exact(&mut port).unwrap();
        assert_eq!(u16::from_be_bytes(port), 80);
        client
            .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
            .unwrap();
        let mut req = Vec::new();
        while !req.ends_with(b"\r\n\r\n") {
            let mut byte = [0; 1];
            client.read_exact(&mut byte).unwrap();
            req.push(byte[0]);
        }
        assert!(req.starts_with(b"GET / HTTP/"));
        client
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let mut cmd = crate::platform::translation_curl_for(&p, false).unwrap();
    cmd.args(["-fsS", "--max-time", "5", "http://example.invalid/"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = spawn_curl(&mut cmd, &p, Some("pass"), "")
        .unwrap()
        .wait_with_output()
        .unwrap();
    server.join().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"ok");
}
