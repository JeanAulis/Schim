//! Credentials, URLs, request headers and JSON never appear in process arguments.
//! The final status is emitted on a separate pipe so binary downloads and JSON
//! bodies are never modified. Do not include subprocess output in an error.
use super::{
    Failure, NetworkProxy, ProxyMode, Purpose, Stage, proxy_config,
    route::{Route, Target},
};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        LazyLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
const SERVICE_LIMIT: u64 = 4 * 1024 * 1024;
const TEXT_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) struct Request<'a> {
    kind: Purpose,
    url: &'a str,
    policy: &'a NetworkProxy,
    pub agent: Option<&'a str>,
    pub seconds: u32,
    pub password: Option<&'a str>,
    pub basic: Option<(&'a str, &'a str)>,
    pub override_proxy: bool,
    pub headers: &'a [String],
    pub body: Option<&'a str>,
}
pub(super) struct Download<'a> {
    pub dest: &'a Path,
    pub total: u64,
    pub progress: &'a dyn Fn(u64, u64),
}

struct Partial<'a>(Option<&'a Path>);
impl Drop for Partial<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

fn curl() -> Result<Command, Failure> {
    #[cfg(target_os = "macos")]
    use crate::macos::transport;
    #[cfg(windows)]
    use crate::windows::transport;
    #[cfg(any(windows, target_os = "macos"))]
    let cmd = transport::curl();
    #[cfg(not(any(windows, target_os = "macos")))]
    let cmd = Some(Command::new("/usr/bin/curl"));
    let mut cmd = cmd.ok_or_else(|| Failure::new(Stage::Launch))?;
    // Ignore curlrc before any other flag. Remove mixed-case variants as well,
    // even for System: the resolved snapshot, never the child, picks a proxy.
    cmd.arg("-q").env_remove("SSLKEYLOGFILE");
    for (name, _) in std::env::vars_os() {
        if matches!(
            name.to_string_lossy().to_ascii_lowercase().as_str(),
            "http_proxy" | "https_proxy" | "all_proxy" | "no_proxy"
        ) {
            cmd.env_remove(name);
        }
    }
    for key in ["http_proxy", "https_proxy", "all_proxy", "no_proxy"] {
        cmd.env_remove(key).env_remove(key.to_ascii_uppercase());
    }
    Ok(cmd)
}

// Windows inbox curl versions vary. Never rely on a write-out variable to
// enforce routing. Older versions log the selected policy without pretending
// the client reported actual proxy usage.
pub(super) static CURL_VERSION: LazyLock<(u32, u32)> = LazyLock::new(|| {
    let Some(out) = curl()
        .ok()
        .and_then(|mut c| c.arg("--version").output().ok())
    else {
        return (0, 0);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fields = text
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .split('.');
    (
        fields.next().and_then(|s| s.parse().ok()).unwrap_or(0),
        fields.next().and_then(|s| s.parse().ok()).unwrap_or(0),
    )
});

fn setting(config: &mut String, key: &str, value: &str) -> Result<(), Failure> {
    if value.chars().any(char::is_control) {
        return Err(Failure::new(Stage::Config));
    }
    config.push_str(key);
    config.push_str(" = \"");
    config.push_str(&value.replace('\\', "\\\\").replace('"', "\\\""));
    config.push_str("\"\n");
    Ok(())
}

// Never retain response headers. Older curl versions have no %header{...}
// support, so an ordinary 403 remains a permission error without evidence.
#[derive(Default)]
struct Limits {
    exhausted: bool,
    reset: Option<u64>,
    retry: Option<u32>,
}

impl Limits {
    fn parse(line: &str) -> Self {
        if line.matches('|').count() != 2 {
            return Self::default();
        }
        let mut fields = line.split('|').map(|s| {
            let s = s.trim();
            s.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| s.parse::<u64>().ok())
                .flatten()
        });
        Self {
            exhausted: fields.next().flatten() == Some(0),
            reset: fields.next().flatten(),
            retry: fields.next().flatten().and_then(|n| u32::try_from(n).ok()),
        }
    }

    fn wait(&self, now: u64) -> Option<u32> {
        let until_reset = self
            .reset
            .filter(|_| self.exhausted)
            .and_then(|at| u32::try_from(at.saturating_sub(now)).ok());
        self.retry.max(until_reset).filter(|&n| n > 0)
    }
}

#[derive(Default)]
struct Outcome {
    limits: Limits,
    launched: bool,
    status: u16,
    tunnel: u16,
    connected: bool,
    redirects: u16,
    used: Option<bool>,
    retries: Option<u32>,
}
impl Outcome {
    fn parse(stderr: &str) -> Self {
        let mut parts = stderr
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("schim "))
            .unwrap_or_default()
            .split_ascii_whitespace();
        let limits = stderr
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("schim-rate "))
            .map(Limits::parse)
            .unwrap_or_default();
        let mut outcome = Self {
            limits,
            launched: true,
            status: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            tunnel: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            connected: parts
                .next()
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|t| t > 0.),
            redirects: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            used: parts
                .next()
                .and_then(|v| v.parse::<u8>().ok())
                .map(|n| n == 1),
            retries: parts.next().and_then(|v| v.parse().ok()),
        };
        // A refused first hop can leave curl's proxy_used at its initial zero.
        // Without a connection or a response this cannot establish a direct
        // transfer. Keep the selected route for both diagnostics and errors.
        if outcome.used == Some(false)
            && !outcome.connected
            && outcome.status == 0
            && outcome.tunnel == 0
            && outcome.redirects == 0
        {
            outcome.used = None;
        }
        outcome
    }

    fn usage(&self, routed: bool) -> &'static str {
        match self.used {
            _ if !self.launched => "not_started",
            Some(true) => "proxy",
            Some(false) => "direct",
            None if routed => "proxy_plan",
            None => "direct_plan",
        }
    }

    fn classify(&self, code: Option<i32>, routed: bool, detail: &str) -> Option<Failure> {
        let status = if self.tunnel >= 300 {
            self.tunnel
        } else {
            self.status
        };
        let via = self.used.unwrap_or(routed);
        let stage = match code {
            _ if status == 407
                || (via
                    && code == Some(97)
                    && detail.to_ascii_lowercase().contains("user was rejected")) =>
            {
                Stage::ProxyAuth
            }
            Some(5) => Stage::ProxyDns,
            Some(6) => Stage::Dns,
            Some(7) if via => Stage::ProxyConnect,
            Some(7) => Stage::Connect,
            Some(28) => Stage::Timeout,
            Some(35 | 51 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 | 98) => {
                Stage::Tls
            }
            Some(63) => Stage::TooLarge,
            _ if self.tunnel >= 300 => Stage::ProxyConnect,
            _ if status == 429
                || (status == 403 && (self.limits.exhausted || self.limits.retry.is_some())) =>
            {
                Stage::RateLimit
            }
            _ if status >= 300 => Stage::Http,
            Some(97) => Stage::ProxyConnect,
            Some(56) if via && detail.to_ascii_lowercase().contains("connect") => {
                Stage::ProxyConnect
            }
            Some(0) if (200..300).contains(&status) => return None,
            _ => Stage::Transfer,
        };
        let retry_after_secs = if stage == Stage::RateLimit {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|now| self.limits.wait(now.as_secs()))
        } else {
            None
        };
        Some(Failure {
            stage,
            status,
            code,
            retry_after_secs,
        })
    }
}

impl<'a> Request<'a> {
    pub fn new(kind: Purpose, url: &'a str, policy: &'a NetworkProxy) -> Self {
        Self {
            kind,
            url,
            policy,
            agent: None,
            seconds: 35,
            password: None,
            basic: None,
            override_proxy: false,
            headers: &[],
            body: None,
        }
    }

    fn target(&self) -> Result<Target<'a>, Failure> {
        let target = Target::parse(self.url).ok_or_else(|| Failure::new(Stage::Config))?;
        let local = target.loopback
            && match self.kind {
                Purpose::Component => std::env::var_os("SCHIM_COMPONENT_ALLOW_LOCALHOST").is_some(),
                Purpose::ProxyTest => false,
                k if k.service() => true,
                _ => std::env::var_os("SCHIM_UPDATE_API_URL").is_some(),
            };
        if !(target.secure
            || local
            || (cfg!(test) && (target.loopback || target.host == "example.invalid")))
        {
            return Err(Failure::new(Stage::Config));
        }
        Ok(target)
    }

    pub fn send(
        &self,
        cancel: &AtomicBool,
        download: Option<Download<'_>>,
    ) -> Result<Vec<u8>, Failure> {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let target = self.target();
        let route = target
            .as_ref()
            .map_err(|e| *e)
            .and_then(|t| Route::resolve(t, self.policy, self.kind.service()));
        let host = target.as_ref().map_or("invalid", |t| t.host);
        let source = route.as_ref().map_or("invalid", |r| r.source);
        let bypass = route.as_ref().is_ok_and(|r| r.bypass);
        let routed = route
            .as_ref()
            .is_ok_and(|r| r.address.is_some() && !r.bypass);
        let probe = matches!(
            self.kind,
            Purpose::ProxyTest | Purpose::TranslationTest | Purpose::Models
        );
        let kind = self.kind;
        let mode = self.policy.mode;
        tracing::debug!(
            id,
            ?kind,
            host,
            ?mode,
            source,
            routed,
            bypass,
            probe,
            service_override = self.override_proxy,
            auto_unsupported = route.as_ref().is_ok_and(|r| r.auto_unsupported),
            "network start"
        );
        let mut outcome = Outcome::default();
        let result = route.and_then(|r| self.run(&r, cancel, download, &mut outcome));
        let ms = started.elapsed().as_millis() as u64;
        let used = outcome.usage(routed);
        let status = outcome.status;
        tracing::debug!(id,?kind,connected=outcome.connected,tunnel=outcome.tunnel,redirects=outcome.redirects,
            retries=?outcome.retries, "network connection");
        match &result {
            Ok(_) if probe || matches!(kind, Purpose::Package | Purpose::Component) => {
                tracing::info!(
                    id,
                    ?kind,
                    ?mode,
                    source,
                    used,
                    bypass,
                    status,
                    ms,
                    host,
                    "network success"
                );
            }
            Ok(_) => tracing::debug!(
                id,
                ?kind,
                ?mode,
                source,
                used,
                bypass,
                status,
                ms,
                host,
                "network success"
            ),
            Err(e) if e.stage == Stage::Cancelled => tracing::info!(
                id,
                ?kind,
                ?mode,
                source,
                used,
                bypass,
                ms,
                host,
                "network cancelled"
            ),
            Err(e) => {
                tracing::warn!(id,?kind,?mode,source,used,bypass,stage=?e.stage,status=e.status,curl=?e.code,retry_in_s=e.retry_after_secs,ms,host,"network failed")
            }
        }
        result
    }

    fn prepare(&self, route: &Route, file: bool) -> Result<(Command, String), Failure> {
        let mut cmd = curl()?;
        let mut data = String::new();
        if let Some(address) = &route.address {
            setting(&mut data, "proxy", address)?;
            setting(&mut data, "noproxy", &route.exceptions)?;
            // HTTPS releases may redirect from an exempt metadata host to
            // a proxied asset host. Curl scopes proxy credentials to the proxy.
            let follows_redirects = !self.kind.service()
                && self.kind != Purpose::ProxyTest
                && self.url.starts_with("https://");
            if self.policy.mode == ProxyMode::Custom && (!route.bypass || follows_redirects) {
                data.push_str(
                    &proxy_config(self.policy, self.password)
                        .map_err(|_| Failure::new(Stage::Credentials))?,
                );
            }
        } else {
            cmd.args(["--proxy", "", "--noproxy", "*"]);
        }
        let secure = self.url.starts_with("https://");
        let mut stats = String::from(
            "%{stderr}\nschim %{http_code} %{http_connect} %{time_connect} %{num_redirects}",
        );
        if *CURL_VERSION >= (8, 7) {
            stats.push_str(" %{proxy_used}");
        }
        if *CURL_VERSION >= (8, 9) {
            stats.push_str(" %{num_retries}");
        }
        if *CURL_VERSION >= (7, 84) {
            stats.push_str("\nschim-rate %header{x-ratelimit-remaining}|%header{x-ratelimit-reset}|%header{retry-after}");
        }
        stats.push('\n');
        cmd.args([
            "-gsS",
            "--fail",
            "--proto",
            if secure { "=https" } else { "=http" },
            "--connect-timeout",
            if file { "15" } else { "10" },
            "--max-time",
            &self.seconds.to_string(),
            "--write-out",
            &stats,
        ]);
        if self.kind.service() {
            cmd.args(["--max-filesize", &SERVICE_LIMIT.to_string()]);
            setting(&mut data, "header", "Content-Type: application/json")?;
            if let Some((user, value)) = self.basic {
                if user.contains(':') || user.is_empty() || value.is_empty() {
                    return Err(Failure::new(Stage::Credentials));
                }
                setting(&mut data, "user", &format!("{user}:{value}"))?;
            }
        } else if self.kind == Purpose::ProxyTest {
            cmd.arg("--head");
        } else {
            // Only follow secure release redirects. Translation headers never follow redirects.
            if secure {
                cmd.args(["--location", "--proto-redir", "=https"]);
            }
            if cfg!(windows) {
                cmd.args(["--retry", "2"]);
            }
            if !file {
                cmd.args(["--max-filesize", &TEXT_LIMIT.to_string()]);
                setting(&mut data, "header", "Cache-Control: no-cache")?;
                setting(&mut data, "header", "Accept: application/vnd.github+json")?;
            }
        }
        if let Some(agent) = self.agent {
            setting(&mut data, "user-agent", agent)?;
        }
        for header in self.headers {
            setting(&mut data, "header", header)?;
        }
        if let Some(body) = self.body {
            if !body.starts_with(['{', '[']) {
                return Err(Failure::new(Stage::Config));
            }
            setting(&mut data, "data-binary", body)?;
        }
        setting(&mut data, "url", self.url)?;
        cmd.args(["--config", "-"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped());
        Ok((cmd, data))
    }

    fn run(
        &self,
        route: &Route,
        cancel: &AtomicBool,
        download: Option<Download<'_>>,
        outcome: &mut Outcome,
    ) -> Result<Vec<u8>, Failure> {
        let cancelled = Failure::new(Stage::Cancelled);
        let failed = Failure::new(Stage::Transfer);
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled);
        }
        let (mut cmd, data) = self.prepare(route, download.is_some())?;
        let mut partial = Partial(None);
        if let Some(d) = &download {
            let file = fs::File::create_new(d.dest).map_err(|_| failed)?;
            partial.0 = Some(d.dest);
            cmd.stdout(Stdio::from(file));
        } else {
            cmd.stdout(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(|_| Failure::new(Stage::Launch))?;
        drop(cmd);
        // Drain both pipes concurrently and bound memory even on older system curl.
        // Large OCR input must never block cancellation or response processing.
        let mut input = child.stdin.take().ok_or(failed)?;
        let writer = thread::spawn(move || input.write_all(data.as_bytes()));
        let limit = if self.kind.service() {
            SERVICE_LIMIT
        } else {
            TEXT_LIMIT
        };
        let reader = child.stdout.take().map(|stream| {
            thread::spawn(move || {
                let mut bytes = vec![];
                stream
                    .take(limit + 1)
                    .read_to_end(&mut bytes)
                    .map(|_| bytes)
            })
        });
        let err = child.stderr.take().ok_or(failed)?;
        let stderr = thread::spawn(move || {
            let mut bytes = vec![];
            err.take(65536).read_to_end(&mut bytes).map(|_| bytes)
        });
        let mut last = 0;
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                break Err(cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status.code()),
                Ok(None) => {}
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(failed);
                }
            }
            if let Some(d) = &download {
                let size = fs::metadata(d.dest).map(|m| m.len()).unwrap_or_default();
                if size != last {
                    (d.progress)(size, d.total);
                    last = size;
                }
            }
            thread::sleep(Duration::from_millis(if download.is_some() {
                100
            } else {
                20
            }));
        };
        let written = writer.join();
        let diagnostics = stderr.join().ok().and_then(Result::ok).unwrap_or_default();
        let detail = String::from_utf8_lossy(&diagnostics);
        *outcome = Outcome::parse(&detail);
        let bytes = reader
            .map(|r| r.join().ok().and_then(Result::ok).ok_or(failed))
            .transpose()?
            .unwrap_or_default();
        let code = status?;
        if bytes.len() as u64 > limit {
            return Err(Failure::new(Stage::TooLarge));
        }
        if let Some(error) =
            outcome.classify(code, route.address.is_some() && !route.bypass, &detail)
        {
            return Err(error);
        }
        written.map_err(|_| failed)?.map_err(|_| failed)?;
        if let Some(d) = download {
            let size = fs::metadata(d.dest).map_err(|_| failed)?.len();
            if size == 0 || (self.kind == Purpose::Package && d.total != 0 && size != d.total) {
                return Err(failed);
            }
            (d.progress)(size, d.total.max(size));
            partial.0 = None;
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_uses_real_http_and_tunnel_codes() {
        use Stage::*;
        for (code, via, stage) in [
            (5, true, ProxyDns),
            (6, true, Dns),
            (7, false, Connect),
            (7, true, ProxyConnect),
            (28, true, Timeout),
            (35, false, Tls),
            (60, true, Tls),
            (63, false, TooLarge),
            (97, true, ProxyConnect),
            (18, false, Transfer),
        ] {
            assert_eq!(
                Outcome::default()
                    .classify(Some(code), via, "")
                    .unwrap()
                    .stage,
                stage
            );
        }
        assert_eq!(Outcome::default().usage(false), "not_started");
        assert_eq!(Outcome::default().usage(true), "not_started");
        let legacy = Outcome::parse("schim 000 000 0 0");
        assert_eq!(legacy.usage(true), "proxy_plan");
        assert_eq!(legacy.usage(false), "direct_plan");
        let m = Outcome::parse("curl: (56) ignored\nschim 000 407 0.012 0 1 2\n");
        assert_eq!(m.classify(Some(56), true, "").unwrap().stage, ProxyAuth);
        assert_eq!(m.usage(false), "proxy");
        assert!(m.connected && m.used == Some(true) && m.retries == Some(2));
        assert_eq!(
            Outcome::parse("schim 503 200 0.02 1")
                .classify(Some(22), false, "")
                .unwrap()
                .status,
            503
        );
    }
    #[test]
    fn refused_first_hop_keeps_the_planned_route_until_curl_has_evidence() {
        let refused = Outcome::parse("schim 000 000 0.000000 0 0 0");
        for (routed, usage, stage) in [
            (true, "proxy_plan", Stage::ProxyConnect),
            (false, "direct_plan", Stage::Connect),
        ] {
            assert_eq!(refused.usage(routed), usage);
            assert_eq!(refused.classify(Some(7), routed, "").unwrap().stage, stage);
        }
        for recorded in [
            "schim 000 000 0.001 0 0",
            "schim 403 000 0 0 0",
            "schim 000 000 0 1 0",
        ] {
            let direct = Outcome::parse(recorded);
            assert_eq!(direct.usage(true), "direct");
        }
        assert_eq!(Outcome::parse("schim 000 000 0 0 1").usage(false), "proxy");
    }

    #[test]
    fn only_numeric_limit_evidence_can_reclassify_forbidden() {
        for (raw, stage, wait) in [
            ("0|1241|", Stage::RateLimit, Some(241)),
            ("0|990|", Stage::RateLimit, None),
            ("|3000|60", Stage::RateLimit, Some(60)),
            ("0|1030|90", Stage::RateLimit, Some(90)),
            ("5|2000|", Stage::Http, None),
            ("||", Stage::Http, None),
            ("n/a||header-sentinel", Stage::Http, None),
            ("0|1000|10|extra", Stage::Http, None),
        ] {
            let result = Outcome::parse(&format!("schim 403 000 1 0 0 0\nschim-rate {raw}\n"));
            assert_eq!(result.limits.wait(1000), wait);
            let failure = result.classify(Some(22), false, "").unwrap();
            assert_eq!(failure.stage, stage);
            assert!(!failure.message().contains("sentinel"));
        }
        let proxy = Outcome::parse("schim 000 403 1 0 1\nschim-rate 0|1241|");
        assert_eq!(
            proxy.classify(Some(22), true, "").unwrap().stage,
            Stage::ProxyConnect
        );
    }

    #[test]
    fn only_private_pipe_gets_proxy_authorization_or_payloads() {
        for mode in [ProxyMode::Direct, ProxyMode::System, ProxyMode::Custom] {
            let mut p = NetworkProxy::custom("http://localhost:7890").unwrap();
            p.mode = mode;
            p.username = "private-name".into();
            let mut req = Request::new(
                Purpose::Translation,
                "https://api.example.org/?key=private-query",
                &p,
            );
            let headers = ["Authorization: Bearer private-header".into()];
            req.headers = &headers;
            req.password = Some("private-password");
            req.body = Some(r#"{"key":"private-body"}"#);
            let route = Route::with_sources(
                &req.target().unwrap(),
                &p,
                false,
                |_| Some("http://private-name:private-password@localhost:7890".into()),
                |_| panic!(),
            )
            .unwrap();
            let (cmd, data) = req.prepare(&route, false).unwrap();
            assert_eq!(cmd.get_args().next().unwrap(), "-q");
            assert_eq!(cmd.get_args().filter(|a| *a == "-q").count(), 1);
            assert!(!format!("{cmd:?}").contains("private-"));
            assert!(cmd.get_envs().all(|(_, v)| v.is_none()));
            for key in ["https_proxy", "http_proxy", "all_proxy", "no_proxy"] {
                assert!(
                    cmd.get_envs()
                        .any(|(k, v)| k.eq_ignore_ascii_case(key) && v.is_none())
                );
            }
            assert_eq!(data.contains("private-password"), mode != ProxyMode::Direct);
            assert!(
                data.contains("private-query")
                    && data.contains("private-header")
                    && data.contains("private-body")
            );
            if mode == ProxyMode::Direct {
                assert!(cmd.get_args().any(|a| a == "--noproxy"));
            }
        }
    }
}

#[cfg(test)]
mod route_execution {
    use super::*;
    use crate::network::route::{parse_registry, parse_scutil};
    use std::net::TcpListener;

    // Give curl only the resolved snapshot. The listener receives a request
    // only if the OS exception, routing and curl arguments all agree.
    #[test]
    fn static_routes_and_exceptions_control_the_actual_connection() {
        let policy = NetworkProxy::default();
        for mac in [true, false] {
            for excluded in [false, true] {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let addr = listener.local_addr().unwrap();
                let url = if excluded {
                    format!("http://{addr}/")
                } else {
                    "http://example.invalid/".into()
                };
                let req = Request::new(Purpose::Notes, &url, &policy);
                let target = req.target().unwrap();
                let port = if excluded { 1 } else { addr.port() };
                let route = Route::with_sources(&target, &policy, false, |_| None, |secure| {
                    if mac {
                        parse_scutil(&format!("HTTPEnable : 1\nHTTPProxy : 127.0.0.1\nHTTPPort : {port}\nExceptionsList : <array> {{\n 0 : 127.0.0.0/8\n}}"),secure)
                    } else {
                        parse_registry(&format!("ProxyEnable REG_DWORD 0x1\nProxyServer REG_SZ 127.0.0.1:{port}\nProxyOverride REG_SZ 127.0.0.1;<local>"),secure)
                    }
                }).unwrap();
                assert_eq!(route.bypass, excluded);
                let server = thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    let (mut sock, _) = listener.accept().unwrap();
                    sock.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
                    let mut input = BufReader::new(&sock);
                    let mut headers = String::new();
                    while !headers.ends_with("\r\n\r\n") {
                        assert_ne!(input.read_line(&mut headers).unwrap(), 0);
                    }
                    let target = if excluded {
                        "GET / HTTP"
                    } else {
                        "GET http://example.invalid/ HTTP"
                    };
                    assert!(headers.starts_with(target));
                    sock.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
                });
                let mut report = Outcome::default();
                let data = req
                    .run(&route, &AtomicBool::new(false), None, &mut report)
                    .unwrap();
                server.join().unwrap();
                assert_eq!(data, b"ok");
                if let Some(used) = report.used {
                    assert_eq!(used, !excluded)
                }
            }
        }
    }
}
