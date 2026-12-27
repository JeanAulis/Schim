//! Resolve the request once. No curlrc, implicit environment fallback or
//! per-platform update client can override the resulting route.
use super::{Failure, Stage};
use schim_core::network::{NetworkProxy, ProxyMode};
use std::net::IpAddr;

pub(super) struct Target<'a> {
    pub host: &'a str,
    pub secure: bool,
    pub loopback: bool,
}

impl<'a> Target<'a> {
    pub fn parse(url: &'a str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        if !matches!(scheme, "https" | "http")
            || url.contains(['\\', '{', '}', '#'])
            || url.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        let authority = rest.split(['/', '?']).next()?;
        let (host, port) = if let Some(ip) = authority.strip_prefix('[') {
            let (addr, tail) = ip.split_once(']')?;
            let host = &authority[..addr.len() + 2];
            (
                host,
                if tail.is_empty() {
                    "443"
                } else {
                    tail.strip_prefix(':')?
                },
            )
        } else {
            authority.split_once(':').unwrap_or((authority, "443"))
        };
        NetworkProxy::custom(&format!("http://{host}:{port}"))?;
        let host = host.trim_matches(['[', ']']);
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|addr| addr.is_loopback());
        Some(Self {
            host,
            secure: scheme == "https",
            loopback,
        })
    }
}

// Do not derive Debug. An environment proxy may itself contain credentials.
#[derive(Default)]
pub(super) struct System {
    pub address: Option<String>,
    pub bypass: Vec<String>,
    pub auto: bool,
    pub simple: bool,
    pub source: &'static str,
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn parse_scutil(settings: &str, secure: bool) -> System {
    let get = |name: &str| {
        settings
            .lines()
            .filter_map(|line| line.trim().split_once(" : "))
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v.trim())
    };
    let mut system = System {
        source: "macos",
        simple: get("ExcludeSimpleHostnames") == Some("1"),
        auto: get("ProxyAutoConfigEnable") == Some("1")
            || get("ProxyAutoDiscoveryEnable") == Some("1"),
        ..Default::default()
    };
    if let Some((_, list)) = settings.split_once("ExceptionsList : <array> {") {
        system.bypass = list
            .lines()
            .take_while(|line| line.trim() != "}")
            .filter_map(|line| {
                line.trim()
                    .split_once(" : ")
                    .map(|(_, v)| v.trim().to_owned())
            })
            .collect();
    }
    for (prefix, scheme) in [
        (if secure { "HTTPS" } else { "HTTP" }, "http"),
        ("SOCKS", "socks5h"),
    ] {
        if get(&format!("{prefix}Enable")) != Some("1") {
            continue;
        }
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
        if NetworkProxy::custom(&address).is_some() {
            system.address = Some(address);
            break;
        }
    }
    system
}

#[cfg(any(windows, test))]
pub(super) fn parse_registry(settings: &str, secure: bool) -> System {
    let get = |name: &str, kind: &str| {
        settings.lines().find_map(|line| {
            let (key, tail) = line.trim().split_once(char::is_whitespace)?;
            let (ty, value) = tail.trim_start().split_once(char::is_whitespace)?;
            (key.eq_ignore_ascii_case(name) && ty.eq_ignore_ascii_case(kind)).then(|| value.trim())
        })
    };
    let mut system = System {
        source: "windows",
        auto: get("AutoConfigURL", "REG_SZ").is_some()
            || get("AutoDetect", "REG_DWORD") == Some("0x1"),
        ..Default::default()
    };
    if get("ProxyEnable", "REG_DWORD") != Some("0x1") {
        return system;
    }
    for entry in get("ProxyOverride", "REG_SZ")
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
    {
        if entry.eq_ignore_ascii_case("<local>") {
            system.simple = true;
        } else if !entry.is_empty() {
            system.bypass.push(entry.to_owned());
        }
    }
    let servers = get("ProxyServer", "REG_SZ").unwrap_or_default();
    for (protocol, scheme) in [
        (if secure { "https" } else { "http" }, "http"),
        ("socks", "socks5h"),
        ("", "http"),
    ] {
        for entry in servers.split(';') {
            let (key, value) = entry.split_once('=').unwrap_or(("", entry));
            if !key.trim().eq_ignore_ascii_case(protocol) {
                continue;
            }
            let value = value.trim();
            let addr = match value.split_once("://") {
                Some((prefix, rest)) => format!("{}://{rest}", prefix.to_ascii_lowercase()),
                None => format!("{scheme}://{value}"),
            };
            if NetworkProxy::custom(&addr).is_some() {
                system.address = Some(addr);
                return system;
            }
        }
    }
    system
}

fn system(secure: bool) -> System {
    #[cfg(target_os = "macos")]
    if let Some(raw) = crate::macos::transport::proxy_settings() {
        return parse_scutil(&raw, secure);
    }
    #[cfg(windows)]
    if let Some(raw) = crate::windows::transport::proxy_settings() {
        return parse_registry(&raw, secure);
    }
    let _ = secure;
    System {
        source: "unavailable",
        ..Default::default()
    }
}

pub(super) struct Route {
    pub source: &'static str,
    pub address: Option<String>,
    pub bypass: bool,
    pub exceptions: String,
    pub auto_unsupported: bool,
}

fn cidr(host: &str, rule: &str) -> bool {
    let Some((ip, prefix)) = rule.split_once('/') else {
        return false;
    };
    let Ok(bits) = prefix.parse::<u32>() else {
        return false;
    };
    match (host.parse::<IpAddr>(), ip.parse::<IpAddr>()) {
        (Ok(IpAddr::V4(h)), Ok(IpAddr::V4(net))) => {
            (u32::from(h) ^ u32::from(net)).leading_zeros() >= bits
        }
        (Ok(IpAddr::V6(h)), Ok(IpAddr::V6(net))) => {
            (u128::from(h) ^ u128::from(net)).leading_zeros() >= bits
        }
        _ => false,
    }
}

fn matches_rule(host: &str, rule: &str) -> bool {
    let rule = rule.trim().trim_matches(['[', ']']);
    let host = host.trim_end_matches('.');
    if rule == "*" || cidr(host, rule) {
        return true;
    }
    let rule = rule
        .trim_start_matches("*.")
        .trim_start_matches('.')
        .trim_end_matches('.');
    if rule.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return rule.parse::<IpAddr>() == Ok(ip);
    }
    host.eq_ignore_ascii_case(rule)
        || host
            .get(..host.len().saturating_sub(rule.len()))
            .is_some_and(|s| s.ends_with('.') && host[s.len()..].eq_ignore_ascii_case(rule))
}

impl Route {
    pub fn resolve(
        target: &Target<'_>,
        policy: &NetworkProxy,
        local: bool,
    ) -> Result<Self, Failure> {
        Self::with_sources(
            target,
            policy,
            local,
            |name| std::env::var(name).ok(),
            system,
        )
    }

    pub(super) fn with_sources(
        target: &Target<'_>,
        policy: &NetworkProxy,
        local: bool,
        env: impl Fn(&str) -> Option<String>,
        platform: impl FnOnce(bool) -> System,
    ) -> Result<Self, Failure> {
        let direct = |source, bypass| {
            Ok(Self {
                source,
                address: None,
                bypass,
                exceptions: String::new(),
                auto_unsupported: false,
            })
        };
        if local && target.loopback {
            return direct("loopback", true);
        }
        let read = |name: &str| env(name).filter(|v| !v.trim().is_empty());
        let (mut chosen, exceptions) = match policy.mode {
            ProxyMode::Direct => return direct("direct", false),
            ProxyMode::Custom => {
                if policy.address().is_empty() || !policy.valid_options() {
                    return Err(Failure::new(Stage::Config));
                }
                (
                    System {
                        address: Some(policy.address().into()),
                        source: "custom",
                        ..Default::default()
                    },
                    policy.bypass.clone(),
                )
            }
            ProxyMode::System => {
                let environment = if target.secure {
                    read("https_proxy").or_else(|| read("HTTPS_PROXY"))
                } else {
                    // Follow curl: uppercase HTTP_PROXY is unsafe in CGI environments.
                    read("http_proxy")
                }
                .or_else(|| read("all_proxy"))
                .or_else(|| read("ALL_PROXY"));
                let bypass = read("no_proxy")
                    .or_else(|| read("NO_PROXY"))
                    .unwrap_or_default();
                let snapshot = match environment {
                    Some(addr) => System {
                        address: Some(addr),
                        source: "env",
                        ..Default::default()
                    },
                    None => platform(target.secure),
                };
                (snapshot, bypass)
            }
        };
        if let Some(addr) = &chosen.address
            && addr.chars().any(char::is_control)
        {
            return Err(Failure::new(Stage::Config));
        }
        chosen.bypass.extend(
            exceptions
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
        );
        let simple = chosen.simple && !target.host.contains(['.', ':']);
        let bypass = chosen.address.is_some()
            && (simple || chosen.bypass.iter().any(|s| matches_rule(target.host, s)));
        // A bracketed IPv6 exception, a CIDR on an older curl, or <local>
        // can all match here but not in curl. Include the concrete host as
        // well, preserving the other rules for redirected package downloads.
        if bypass {
            chosen.bypass.push(target.host.into());
        }
        let exceptions = chosen
            .bypass
            .iter()
            .map(|r| r.strip_prefix("*.").unwrap_or(r))
            .collect::<Vec<_>>()
            .join(",");
        Ok(Self {
            source: chosen.source,
            address: chosen.address,
            bypass,
            exceptions,
            auto_unsupported: chosen.auto,
        })
    }
}
