//! Read-only discovery uses the same snapshot, auth and transport as previews.
use super::*;
use schim_core::translation::{Directory, PROVIDERS};

fn model_url(base: &str, directory: Directory) -> Result<String> {
    let base = base.trim_end_matches('/');
    match directory {
        Directory::Compatible => Ok(format!("{base}/models")),
        Directory::DashScope => {
            let host = base
                .strip_suffix("/compatible-mode/v1")
                .ok_or(TranslateError::Manual)?;
            Ok(format!("{host}/api/v1/models?page_no=1&page_size=20"))
        }
        Directory::Manual => Err(TranslateError::Manual),
    }
}

fn model_ids(response: &Value, directory: Directory) -> Result<Vec<String>> {
    let (items, field) = match directory {
        Directory::Compatible => (&response["data"], "id"),
        Directory::DashScope => (&response["output"]["models"], "model"),
        Directory::Manual => return Err(TranslateError::Manual),
    };
    let mut ids: Vec<_> = items
        .as_array()
        .ok_or(TranslateError::Models)?
        .iter()
        .filter_map(|item| item[field].as_str())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 240
                && id
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-._:/+@".contains(c))
                && schim_core::privacy::scrub(id) == **id
        })
        .map(str::to_owned)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids.truncate(1000);
    if ids.is_empty() {
        return Err(TranslateError::Models);
    }
    Ok(ids)
}

impl Config {
    pub fn models(
        &self,
        key: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<String>> {
        let directory = PROVIDERS
            .get(self.engine)
            .ok_or(TranslateError::Manual)?
            .directory;
        let url = model_url(&self.url, directory)?;
        self.validate(key)?;
        if !valid_endpoint(&self.url) {
            return Err(TranslateError::Endpoint);
        }
        let (user, key) = self.auth(key)?;
        let headers = bearer(&user, &key);
        let response = request(
            ServiceRequest {
                kind: Purpose::Models,
                url: &url,
                headers: &headers,
                body: None,
                proxy: self.proxy.as_ref(),
                password,
                basic: (!user.is_empty()).then_some((&user, &key)),
            },
            cancel,
        )
        .map_err(|err| match err {
            TranslateError::Bad | TranslateError::Request => TranslateError::Models,
            other => other,
        })?;
        let mut ids = model_ids(&response, directory)?;
        ids.retain(|id| !reflects_auth(id, &user, &key));
        if ids.is_empty() {
            return Err(TranslateError::Models);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn discovery_uses_authenticated_get_before_any_model_is_chosen() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = Config {
            engine: 2,
            url: format!("http://{}/v1", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let server = std::thread::spawn(move || {
            for status in [200, 401, 403, 404, 429] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut header = String::new();
                while !header.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                }
                assert!(header.starts_with("GET /v1/models HTTP/"));
                assert!(header.contains("Authorization: Bearer test-only"));
                let body = r#"{"data":[{"id":"z-custom"},{"id":"test/a"},{"id":"z-custom"},{"id":"test-only"},{"id":"echo/test-only"}]}"#;
                write!(stream, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        let cancelled = AtomicBool::new(false);
        assert_eq!(
            service.models("test-only", None, &cancelled).unwrap(),
            ["test/a", "z-custom"]
        );
        for expected in [
            TranslateError::Auth,
            TranslateError::Auth,
            TranslateError::Models,
            TranslateError::Rate,
        ] {
            assert_eq!(service.models("test-only", None, &cancelled), Err(expected));
        }
        server.join().unwrap();
        assert_eq!(
            service.models("test-only", None, &AtomicBool::new(true)),
            Err(TranslateError::Cancelled)
        );
    }

    #[test]
    fn cloud_presets_query_their_model_directory_or_offer_manual_entry() {
        for (engine, path, expected) in [
            (3, "", "/models"),
            (4, "/v1", "/v1/models"),
            (5, "/v1", "/v1/models"),
            (6, "/v1beta/openai", "/v1beta/openai/models"),
            (
                7,
                "/compatible-mode/v1",
                "/api/v1/models?page_no=1&page_size=20",
            ),
            (8, "/api/paas/v4", ""),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let config = Config {
                engine,
                url: format!("http://{}{path}", listener.local_addr().unwrap()),
                ..Default::default()
            };
            let cancel = AtomicBool::new(false);
            if expected.is_empty() {
                assert_eq!(
                    config.models("test-only", None, &cancel),
                    Err(TranslateError::Manual)
                );
                continue;
            }
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut header = String::new();
                while !header.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                }
                assert!(header.starts_with(&format!("GET {expected} HTTP/")));
                assert!(header.contains("Authorization: Bearer test-only"));
                let body = if engine == 7 {
                    r#"{"output":{"models":[{"model":"fixture"}]}}"#
                } else {
                    r#"{"data":[{"id":"fixture"}]}"#
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            });
            assert_eq!(
                config.models("test-only", None, &cancel).unwrap(),
                ["fixture"]
            );
            server.join().unwrap();
        }
    }

    #[test]
    fn provider_directories_use_documented_routes_or_manual_input() {
        for (index, provider) in PROVIDERS.iter().enumerate().skip(3) {
            let c = Config {
                engine: index,
                url: provider.base.into(),
                model: "chosen".into(),
                ..Default::default()
            };
            assert!(c.validate_provider("draft").is_ok());
            let url = model_url(provider.base, provider.directory);
            match provider.directory {
                Directory::Manual => assert_eq!(url, Err(TranslateError::Manual)),
                Directory::Compatible => {
                    assert_eq!(url.unwrap(), format!("{}/models", provider.base))
                }
                Directory::DashScope => assert_eq!(
                    url.unwrap(),
                    "https://dashscope.aliyuncs.com/api/v1/models?page_no=1&page_size=20"
                ),
            }
        }
        assert_eq!(
            model_ids(
                &json!({"output":{"models":[{"model":"q-test"}]}}),
                Directory::DashScope
            )
            .unwrap(),
            ["q-test"]
        );
        for response in [
            json!({}),
            json!({"data":[]}),
            json!({"data":[{"id":"bad\nid"},{"id":"sk-not-a-real-secret"},{"id":"https://test.invalid/"}]}),
        ] {
            assert_eq!(
                model_ids(&response, Directory::Compatible),
                Err(TranslateError::Models)
            );
        }
    }
}
