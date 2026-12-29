//! Shared proxy policy. Passwords live only in the platform credential store.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    Direct,
    Custom,
    #[default]
    #[serde(other)]
    System,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkProxy {
    pub mode: ProxyMode,
    #[serde(deserialize_with = "read_address")]
    address: String,
    /// Only a transient draft can carry a username. The saved pair lives in the vault.
    #[serde(skip)]
    pub username: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub credential_id: String,
    pub bypass: String,
}

fn read_address<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?.trim().to_owned();
    // Keep invalid manual edits fail-closed without logging or re-saving secrets.
    Ok(if valid_address(&value) {
        value
    } else {
        String::new()
    })
}

impl std::fmt::Debug for NetworkProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkProxy")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl NetworkProxy {
    pub fn scope(&self) -> String {
        format!("proxy|{}", self.address)
    }

    pub fn custom(address: &str) -> Option<Self> {
        let address = address.trim();
        valid_address(address).then(|| Self {
            mode: ProxyMode::Custom,
            address: address.into(),
            ..Self::default()
        })
    }

    pub fn valid_options(&self) -> bool {
        !self.username.contains(':')
            && !self.username.chars().any(char::is_control)
            && (self.bypass.is_empty()
                || self.bypass.split(',').all(|host| {
                    let host = host.trim_start_matches('.');
                    host.parse::<std::net::IpAddr>().is_ok()
                        || (!host.is_empty()
                            && !host.contains(':')
                            && valid_address(&format!("http://{host}:1")))
                }))
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

fn valid_address(value: &str) -> bool {
    let Some((scheme, authority)) = value.split_once("://") else {
        return false;
    };
    let Some((host, port)) = authority.rsplit_once(':') else {
        return false;
    };
    if !matches!(scheme, "http" | "https" | "socks5" | "socks5h")
        || !port.bytes().all(|b| b.is_ascii_digit())
        || port.parse::<u16>().unwrap_or_default() == 0
    {
        return false;
    }
    if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    host.len() <= 253
        && host.split('.').all(|s| {
            (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_config() {
        assert_eq!(
            toml::from_str::<NetworkProxy>("").unwrap().mode,
            ProxyMode::System
        );
        for address in [
            "http://localhost:80",
            "https://proxy.example:443",
            "socks5://127.0.0.1:1080",
            "socks5h://[::1]:1080",
        ] {
            let p = NetworkProxy::custom(address).unwrap();
            assert_eq!(
                toml::from_str::<NetworkProxy>(&toml::to_string(&p).unwrap()).unwrap(),
                p
            );
        }
        for address in [
            "http://user:secret@host:80",
            "http://:80",
            "ftp://localhost:80",
            "http://x:0",
            "http://x:65536",
            "http://x:80/path",
        ] {
            assert!(NetworkProxy::custom(address).is_none());
        }
    }
}
