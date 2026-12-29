//! Diagnostics must never require a list of the user's actual credentials.
//! Drop classified fields before formatting and scrub unexpected free-form
//! values before they reach any sink. UI hints never reveal a complete secret.
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

/// Keep character offsets stable in the editor. Hide short values entirely.
pub fn mask(value: &str) -> String {
    let n = value.chars().count();
    value
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if n >= 9 && (i < 2 || i >= n - 2) && !c.is_control() {
                c
            } else {
                '•'
            }
        })
        .collect()
}

/// Field names come from tracing metadata, never from user input.
pub fn private_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.replace('-', "_");
    matches!(
        name.as_str(),
        "key"
            | "auth"
            | "pwd"
            | "pass"
            | "bearer"
            | "passphrase"
            | "identity"
            | "user_id"
            | "proxy_login"
            | "session_id"
            | "user"
            | "account"
            | "login"
            | "url"
            | "uri"
            | "query"
            | "text"
            | "translation"
            | "title"
            | "image"
            | "screenshot"
            | "prompt"
            | "content"
            | "request"
            | "response"
            | "payload"
            | "config"
            | "path"
            | "dir"
    ) || [
        "password",
        "passwd",
        "secret",
        "token",
        "credential",
        "cookie",
        "username",
        "user_name",
        "authorization",
        "api_key",
        "access_key",
        "accesskey",
        "private_key",
        "privatekey",
        "subscriptionkey",
        "session_cookie",
        "request_url",
        "request_uri",
        "base_url",
        "response_text",
        "input_text",
        "proxyurl",
        "proxy_url",
        "apikey",
        "proxy_user",
        "subscription_key",
        "header",
        "body",
        "window_title",
        "ocr_text",
        "translated_text",
        "endpoint_url",
    ]
    .iter()
    .any(|part| name.contains(part))
}

// Discard a complete header or sensitive assignment, including quoted spaces
// and embedded punctuation. Prefer losing the rest of an untrusted error line
// to keeping a suffix of an unknown credential. Network diagnostics use typed
// codes and do not include stderr, headers, request data or response bodies.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?ix)(?:\b(?:[a-z0-9_-]*?(?:(?:api|subscription|access|private)[-_ ]?key|secret(?:[-_]?key)?|token|password|passwd|passphrase|authorization|cookie|credential|user[-_]?name|proxy[-_]?(?:login|user)|session[-_]?id)|key|user|login|account|auth|pwd|pass|body|headers?|payload|prompt|translated[-_]text|ocr[-_]text)\b[\\"']*\s*[:=]\s*|--(?:proxy-user|user|header|proxy-header|oauth2-bearer)[=\s]+|\b(?:bearer|basic)\s+)[^\r\n]*"#
).expect("valid private assignment pattern")
});
static VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)(?:[a-z][a-z0-9+.-]*://|\?[^\s=]+=)[^\s<>"']+|[^\s/@:]+:[^\s/@]+@[^\s/]+|(?:sk-|sk_|AIza|gh[pousr]_|github_pat_|eyJ)[a-zA-Z0-9_.+/=-]{6,}"#
).expect("valid private value pattern")
});

pub fn scrub(text: &str) -> Cow<'_, str> {
    let clean = ASSIGNMENT.replace_all(text, "[redacted]");
    let clean = match VALUE.replace_all(&clean, "[redacted]") {
        Cow::Borrowed(_) => clean,
        Cow::Owned(value) => Cow::Owned(value),
    };
    if clean.chars().any(char::is_control) {
        Cow::Owned(clean.replace(char::is_control, " "))
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_fields_and_unicode_hints_never_reveal_short_values() {
        for name in [
            "API_KEY",
            "ProxyURL",
            "session_id",
            "x-access-key",
            "passphrase",
            "pwd",
            "user_id",
            "privateKey",
            "x-subscription-key",
            "request_uri",
            "request_body",
            "proxy-user",
            "X-Goog-Api-Key",
            "cookie",
            "accessToken",
            "URL",
            "username",
            "secret",
            "ocr_text",
            "window_title",
            "subscription_key",
        ] {
            assert!(private_field(name), "{name}");
        }
        for name in [
            "request_id",
            "host",
            "source",
            "stage",
            "status",
            "attempt",
            "elapsed_ms",
        ] {
            assert!(!private_field(name));
        }
        assert_eq!(mask("abc"), "•••");
        assert_eq!(mask("用户abcdefg12"), "用户•••••••12");
        assert!(mask("a\nbcdefgh").chars().all(|c| !c.is_control()));
    }

    #[test]
    fn defensive_scrub_handles_headers_urls_escaped_json_and_unexpected_errors() {
        for sample in [
            "failed https://someone:private42@test.invalid/p?a=private42",
            "invalid address socks5h://private42:p@localhost:8080",
            "malformed proxy someone:private42@host",
            "request /v1/query?value=private42",
            "Authorization: Bearer private42",
            "proxy-Authorization: Basic private42",
            "x-goog-api-key: private42",
            "Ocp-Apim-Subscription-Key: private42",
            "Cookie: id=1; other=private42",
            "Set-Cookie: session=private42; Secure",
            "apiKey=private42",
            "api_key: private42",
            "username = 'multiple private42 words'",
            "failed sk-proj-private42",
            "error AIzaprivate42",
            "ghp_private42",
            r#"error {"access_token":"private42"}"#,
            r#"error {\"password\":\"private42\"}"#,
            "unexpected: Bearer private42\nusername=private42",
            "--proxy-user someone:private42",
            "--proxy-user=someone:private42",
            "accessKey=private42",
            "proxyLogin: private42",
            "session_id=private42",
            "passphrase='private42'",
            "private_key : private42",
            "clientSecretKey=private42",
            "Authorization:\r\n  private42",
            "--proxy-header=private42",
            "user_name=private42",
        ] {
            assert!(!scrub(sample).contains("private42"), "{sample}");
        }
        let safe = "network id=32 host=api.github.com mode=direct status=429 stage=http ms=30";
        assert_eq!(scrub(safe), safe);
    }
}
