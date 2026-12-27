use super::route::{Route, System, Target, parse_registry, parse_scutil};
use super::*;
use std::fs;
use std::{io::Write, net::TcpListener, thread, time::Duration};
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
            parse_scutil(&input, true).address.unwrap(),
            "socks5h://[::1]:1080"
        );
    }
    for host in ["::1", "[::1]"] {
        assert_eq!(
            parse_scutil(
                &format!("HTTPSEnable : 1\nHTTPSProxy : {host}\nHTTPSPort : 80"),
                true
            )
            .address
            .unwrap(),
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
        let input = format!("ProxyEnable REG_DWORD 0x1\r\n ProxyServer    REG_SZ    {servers}  ");
        assert_eq!(parse_registry(&input, true).address.unwrap(), expected);
        assert!(
            parse_registry(&input.replace("0x1", "0x0"), true)
                .address
                .is_none()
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
    let mut req = Request::new(Purpose::TranslationTest, "http://example.invalid/", &policy);
    req.seconds = 5;
    req.password = Some("pass");
    let bytes = req.send(&AtomicBool::new(false), None).unwrap();
    server.join().unwrap();
    assert_eq!(bytes, b"ok");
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
    let mut req = Request::new(Purpose::TranslationTest, "http://example.invalid/", &p);
    req.seconds = 5;
    req.password = Some("pass");
    let bytes = req.send(&AtomicBool::new(false), None).unwrap();
    server.join().unwrap();
    assert_eq!(bytes, b"ok");
}

fn direct() -> NetworkProxy {
    let mut p = NetworkProxy::default();
    p.mode = ProxyMode::Direct;
    p
}

#[test]
fn environment_priority_system_static_pac_and_exceptions() {
    let target = Target::parse("https://api.github.com/repos").unwrap();
    let mac = "HTTPEnable : 1\nHTTPProxy : plain\nHTTPPort : 80\nHTTPSEnable : 1\nHTTPSProxy : secure\nHTTPSPort : 9999\nProxyAutoDiscoveryEnable : 1\nExceptionsList : <array> {\n 0 : *.github.com\n}";
    let sys = NetworkProxy::default();
    let route = Route::with_sources(
        &target,
        &sys,
        false,
        |_| None,
        |secure| parse_scutil(mac, secure),
    )
    .unwrap();
    assert!(route.auto_unsupported && route.bypass);
    assert_eq!(route.address.as_deref(), Some("http://secure:9999"));
    assert_eq!(
        parse_scutil(mac, false).address.as_deref(),
        Some("http://plain:80")
    );
    for (names, expected) in [
        (
            vec!["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"],
            "https_proxy",
        ),
        (vec!["HTTPS_PROXY", "all_proxy", "ALL_PROXY"], "HTTPS_PROXY"),
        (vec!["all_proxy", "ALL_PROXY"], "all_proxy"),
        (vec!["ALL_PROXY"], "ALL_PROXY"),
    ] {
        let route = Route::with_sources(
            &target,
            &sys,
            false,
            |key| names.contains(&key).then(|| format!("http://{key}:8999")),
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(route.address.unwrap(), format!("http://{expected}:8999"));
        assert!(!route.bypass);
    }
    for (host, rule, expected) in [
        ("api.github.com", ".github.com", true),
        ("badgithub.com", "github.com", false),
        ("api.test", "*", true),
        ("10.1.1.2", "10.0.0.0/8", true),
        ("[::1]", "::1", true),
        ("10.0.0.1", "0.1", false),
    ] {
        let url = format!("https://{host}/");
        let target = Target::parse(&url).unwrap();
        for n in ["no_proxy", "NO_PROXY"] {
            let route = Route::with_sources(
                &target,
                &sys,
                false,
                |key| (key == n).then(|| rule.into()),
                |_| System {
                    address: Some("http://proxy:7890".into()),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(route.bypass, expected, "{host}");
        }
    }
    let win = parse_registry(
        "ProxyEnable REG_DWORD 0x1\nProxyServer REG_SZ host:123\nAutoConfigURL REG_SZ https://example.invalid\nProxyOverride REG_SZ *.internal;<local>",
        true,
    );
    assert!(win.auto && win.simple);
    assert_eq!(win.bypass, ["*.internal"]);
    let pac = parse_scutil("ProxyAutoConfigEnable : 1", true);
    assert!(pac.auto && pac.address.is_none());
}

#[test]
fn direct_custom_and_loopback_never_fall_through_to_inherited_settings() {
    let endpoint = Target::parse("https://api.github.com").unwrap();
    let mut custom = NetworkProxy::custom("https://gateway.example:9300").unwrap();
    custom.bypass = "example.org,::1".into();
    custom.username = "proxy user".into();
    let direct = direct();
    let resolve = |t: &Target<'_>, p: &NetworkProxy| {
        Route::with_sources(
            t,
            p,
            true,
            |_| panic!("unexpected environment"),
            |_| panic!("unexpected system settings"),
        )
        .unwrap()
    };
    assert!(resolve(&endpoint, &direct).address.is_none());
    assert!(resolve(&endpoint, &custom).address.is_some());
    for uri in [
        "http://localhost:9999/v1",
        "http://[::1]:9123/v1",
        "http://127.0.0.1:8000/v1",
    ] {
        let t = Target::parse(uri).unwrap();
        for p in [&direct, &custom, &NetworkProxy::default()] {
            let route = resolve(&t, p);
            assert!(route.bypass && route.address.is_none());
        }
    }
    for raw in [
        "https://user:password@host/v1",
        "http://localhost.evil",
        "http://127.0.0.1.evil/",
        "http://localhost:80@elsewhere",
        "https://a\nb",
        "file:///x",
    ] {
        assert!(!secure_url(raw, true), "{raw}");
    }
    assert_eq!(
        proxy_config(&custom, Some("a:\"x\\y")).unwrap(),
        "proxy-anyauth\nproxy-user = \"proxy user:a:\\\"x\\\\y\"\n"
    );
    assert!(proxy_config(&custom, Some("bad\nvalue")).is_err());
    custom.mode = ProxyMode::System;
    assert!(proxy_config(&custom, Some("secret")).unwrap().is_empty());
    assert!(proxy_config(&direct, None).unwrap().is_empty());
}

fn one_server(code: u16, body: &'static str) -> (String, thread::JoinHandle<()>) {
    server_with_headers(code, body, "")
}

fn server_with_headers(
    code: u16,
    body: &'static str,
    headers: &'static str,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        use std::io::Read;
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut data = Vec::new();
        let mut b = [0];
        while !data.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut b).unwrap();
            data.push(b[0]);
        }
        write!(
            stream,
            "HTTP/1.1 {code} fixture\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (format!("http://{addr}/"), server)
}

#[test]
fn curl_reads_limit_evidence_on_403_without_forwarding_other_headers() {
    let (url, server) = server_with_headers(
        403,
        "private",
        "X-RateLimit-Remaining: 0\r\nRetry-After: 121\r\nSet-Cookie: private\r\n",
    );
    let failure = Request::new(Purpose::ProxyTest, &url, &direct())
        .send(&AtomicBool::new(false), None)
        .unwrap_err();
    server.join().unwrap();
    assert_eq!(failure.status, 403);
    assert!(!failure.message().contains("private"));
    if *transfer::CURL_VERSION >= (7, 84) {
        assert_eq!(failure.stage, Stage::RateLimit);
        assert_eq!(failure.retry_after_secs, Some(121));
        let text = i18n::fill(i18n::t().network_rate_wait, &[&3]);
        assert_eq!(failure.message(), format!("{text} (HTTP 403)"));
    } else {
        assert_eq!(failure.stage, Stage::Http);
    }
}

#[test]
fn curl_22_reports_http_not_just_connection_failure() {
    for code in [403, 404, 407, 429, 500] {
        let (url, server) = one_server(code, "this-body-is-private");
        let p = direct();
        let failure = Request::new(Purpose::Translation, &url, &p)
            .send(&AtomicBool::new(false), None)
            .unwrap_err();
        assert_eq!(failure.code, Some(22));
        assert_eq!(failure.status, code);
        assert_eq!(
            failure.stage,
            match code {
                407 => Stage::ProxyAuth,
                429 => Stage::RateLimit,
                _ => Stage::Http,
            }
        );
        assert!(failure.message().contains(&format!("HTTP {code}")));
        assert!(!failure.message().contains("private"));
        server.join().unwrap();
    }
}

#[test]
fn metadata_and_downloads_all_go_through_the_same_proxy() {
    for kind in [
        Purpose::Update,
        Purpose::Notes,
        Purpose::Checksum,
        Purpose::Package,
        Purpose::Component,
        Purpose::Models,
        Purpose::Translation,
        Purpose::TranslationTest,
        Purpose::ProxyTest,
    ] {
        let (url, server) = one_server(200, "fixture");
        let p = NetworkProxy::custom(url.trim_end_matches('/')).unwrap();
        let req = Request::new(kind, "http://example.invalid/", &p);
        let temp = std::env::temp_dir().join(format!("schim-net-{}-{kind:?}", std::process::id()));
        let file = matches!(kind, Purpose::Package | Purpose::Component);
        let bytes = req
            .send(
                &AtomicBool::new(false),
                file.then_some(Download {
                    dest: &temp,
                    total: 7,
                    progress: &|_, _| {},
                }),
            )
            .unwrap();
        if file {
            assert_eq!(fs::read(&temp).unwrap(), b"fixture");
            fs::remove_file(temp).unwrap();
        } else if kind != Purpose::ProxyTest {
            assert_eq!(bytes, b"fixture");
        }
        server.join().unwrap();
    }
}

#[test]
fn incomplete_and_cancelled_transfers_do_not_leave_partial_files() {
    let tmp = std::env::temp_dir().join(format!("schim-net-part-{}", std::process::id()));
    let download = || {
        Some(Download {
            dest: &tmp,
            total: 500,
            progress: &|_, _| {},
        })
    };
    let (url, server) = one_server(200, "short");
    let p = direct();
    let req = Request::new(Purpose::Package, &url, &p);
    assert_eq!(
        req.send(&AtomicBool::new(true), download())
            .unwrap_err()
            .stage,
        Stage::Cancelled
    );
    assert!(!tmp.exists());
    assert!(req.send(&AtomicBool::new(false), download()).is_err());
    server.join().unwrap();
    assert!(!tmp.exists());
    fs::File::create_new(&tmp)
        .unwrap()
        .write_all(b"existing")
        .unwrap();
    assert!(req.send(&AtomicBool::new(false), download()).is_err());
    assert_eq!(fs::read(&tmp).unwrap(), b"existing");
    fs::remove_file(tmp).unwrap();
}

#[test]
fn real_environment_and_translation_overrides_are_isolated() {
    // Never edit process-wide environment or POLICY during parallel tests.
    const CHILD: &str = "SCHIM_ROUTE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        for name in [
            "http_proxy",
            "HTTP_PROXY",
            "HtTp_PrOxY",
            "https_proxy",
            "HTTPS_PROXY",
            "hTTps_pRoXy",
            "all_proxy",
            "ALL_PROXY",
            "All_Proxy",
        ] {
            child.env(name, "http://127.0.0.1:1");
        }
        child.args([
            "--exact",
            "network::tests::real_environment_and_translation_overrides_are_isolated",
        ]);
        for excluded in ["", "127.0.0.1"] {
            let status = child
                .env(CHILD, "yes")
                .env("no_proxy", excluded)
                .env("NO_PROXY", excluded)
                .status()
                .unwrap();
            assert!(status.success());
        }
        return;
    }
    let stop = AtomicBool::new(false);
    if std::env::var("no_proxy").unwrap_or_default().is_empty() {
        let (url, server) = one_server(200, "no proxy");
        let failure = Request::new(Purpose::Notes, &url, &NetworkProxy::default())
            .send(&stop, None)
            .unwrap_err();
        assert_eq!(failure.stage, Stage::ProxyConnect);
        let body = Request::new(Purpose::Notes, &url, &direct())
            .send(&stop, None)
            .unwrap();
        assert_eq!(body, b"no proxy");
        server.join().unwrap();
        return;
    }
    let (url, server) = one_server(200, "origin");
    assert_eq!(
        Request::new(Purpose::Notes, &url, &NetworkProxy::default())
            .send(&stop, None)
            .unwrap(),
        b"origin"
    );
    server.join().unwrap();
    for kind in [
        Purpose::Translation,
        Purpose::Models,
        Purpose::TranslationTest,
    ] {
        let (url, server) = one_server(200, "saved");
        let global = NetworkProxy::custom(url.trim_end_matches('/')).unwrap();
        set_proxy(&global);
        let send = |override_policy: Option<&NetworkProxy>| {
            ServiceRequest {
                kind,
                url: "http://example.invalid/",
                headers: &[],
                body: None,
                proxy: override_policy,
                password: override_policy.is_none().then_some("removed-draft"),
                basic: None,
            }
            .send(&stop)
            .unwrap()
        };
        let (private_url, private_server) = one_server(200, "service");
        let private = NetworkProxy::custom(private_url.trim_end_matches('/')).unwrap();
        assert_eq!(send(Some(&private)), b"service");
        private_server.join().unwrap();
        assert_eq!(proxy(), global);
        assert_eq!(send(None), b"saved");
        server.join().unwrap();
    }
    let (url, server) = one_server(200, "notes");
    let global = NetworkProxy::custom(url.trim_end_matches('/')).unwrap();
    set_proxy(&global);
    let actual = fetch_text_url(
        Purpose::Notes,
        "http://example.invalid/",
        "Schim unit test",
        4,
    )
    .unwrap();
    assert_eq!(actual, "notes");
    server.join().unwrap();
}

#[test]
fn in_flight_cancellation_stops_the_transfer_and_removes_only_its_own_file() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let tmp = std::env::temp_dir().join(format!("schim-cancelled-{}", std::process::id()));
    let server = thread::spawn(move || {
        use std::io::Read;
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut buf = [0; 1024];
        assert!(stream.read(&mut buf).unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n\r\npartial")
            .unwrap();
        signal.store(true, Ordering::Release);
        while let Ok(n) = stream.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
    });
    let url = format!("http://{addr}/");
    let error = Request::new(Purpose::Package, &url, &direct())
        .send(
            &stop,
            Some(Download {
                dest: &tmp,
                total: 40,
                progress: &|_, _| {},
            }),
        )
        .unwrap_err();
    server.join().unwrap();
    assert_eq!(error.stage, Stage::Cancelled);
    assert!(!tmp.exists());
}

#[test]
fn real_curl_separates_an_unresponsive_origin_from_an_http_failure() {
    let stalled = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/models", stalled.local_addr().unwrap());
    let policy = NetworkProxy::default();
    let mut request = Request::new(Purpose::Models, &url, &policy);
    request.seconds = 1;
    let failure = request.send(&AtomicBool::new(false), None).unwrap_err();
    assert_eq!(failure.stage, Stage::Timeout);
    assert_eq!(failure.status, 0);
    assert_eq!(failure.code, Some(28));
}

#[cfg(target_os = "macos")]
#[test]
fn native_curl_requires_tls_for_both_https_origins_and_https_proxies() {
    use std::io::Read;
    for proxy in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}", server.local_addr().unwrap());
        let endpoint = if proxy {
            "https://example.invalid/"
        } else {
            &url
        };
        let policy = if proxy {
            NetworkProxy::custom(&url).unwrap()
        } else {
            direct()
        };
        let task = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut frame = [0; 5];
            socket.read_exact(&mut frame).unwrap();
            assert_eq!(frame[0], 22); // TLS handshake, before HTTP or proxy CONNECT
            let size = u16::from_be_bytes([frame[3], frame[4]]);
            socket.read_exact(&mut vec![0; size as usize]).unwrap();
            // End the local handshake with a fatal handshake_failure alert.
            socket.write_all(&[21, 3, 3, 0, 2, 2, 40]).unwrap();
        });
        let request = Request::new(Purpose::ProxyTest, endpoint, &policy);
        let failure = request.send(&AtomicBool::new(false), None).unwrap_err();
        assert_eq!(failure.stage, Stage::Tls);
        assert_eq!(failure.status, 0);
        task.join().unwrap();
    }
}
