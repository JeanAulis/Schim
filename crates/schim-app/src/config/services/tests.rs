use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
};

#[derive(Default)]
struct Memory {
    entries: RefCell<HashMap<String, (String, String, String)>>,
    deny: Cell<bool>,
    deny_delete: Cell<bool>,
}
fn key(location: Location<'_>) -> String {
    match location {
        Location::Current(id) => id.into(),
        Location::LegacyService(name) => format!("service:{name}"),
        Location::LegacyProxy(name) => format!("proxy:{name}"),
    }
}
impl Vault for Memory {
    fn read(&self, location: Location<'_>) -> std::result::Result<Option<Record>, Error> {
        if self.deny.get() {
            return Err(Error::Denied);
        }
        Ok(self
            .entries
            .borrow()
            .get(&key(location))
            .cloned()
            .map(|(scope, username, value)| Record {
                scope,
                username,
                value,
            }))
    }
    fn create(&self, id: &str, item: &Record) -> std::result::Result<(), Error> {
        if self.deny.get() {
            return Err(Error::Denied);
        }
        assert!(
            self.entries
                .borrow_mut()
                .insert(
                    id.into(),
                    (
                        item.scope.clone(),
                        item.username.clone(),
                        item.value.clone()
                    )
                )
                .is_none()
        );
        Ok(())
    }
    fn remove(&self, location: Location<'_>) -> std::result::Result<(), Error> {
        if self.deny_delete.get() {
            return Err(Error::Denied);
        }
        self.entries.borrow_mut().remove(&key(location));
        Ok(())
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("schim-service-{}", credentials::new_id().unwrap()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.join("config.toml")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn migration_secure_restart_backup_with_inline_auth_and_nested_proxy() {
    let files = Fixture::new();
    let vault = Memory::default();
    let path = files.path();
    let raw = r#"
jpeg_quality=82
[network_proxy]
mode="custom"
address="socks5h://old%40account:very%3Aprivate@proxy.invalid:1080"
[translation]
engine=2
url="https://translate.invalid/v1?api_key=test-token"
model="available"
[translation.proxy]
mode="custom"
address="http://other.invalid:7890"
username="separate-name"
password="sample-password"
[[translation_services]]
id=1
engine=2
url="https://basic:auth%23hidden@other.invalid/v1"
model="another"
"#;
    fs::write(&path, raw).unwrap();
    let original = load_with(&path, true, &vault).unwrap();
    let cfg = load_with(&path, true, &vault).unwrap();
    assert_eq!(original.translation, cfg.translation);
    assert_eq!(cfg.jpeg_quality, 82);
    assert_eq!(vault.entries.borrow().len(), 4);
    let proxy = &cfg.network_proxy;
    let stored = credentials::read(&vault, &proxy.credential_id, &proxy.scope()).unwrap();
    assert!(stored.username == "old@account" && stored.value == "very:private");
    let backup = cfg.backup(&files.0).unwrap();
    for out in [
        fs::read_to_string(&path).unwrap(),
        fs::read_to_string(backup).unwrap(),
        format!("{cfg:?}"),
    ] {
        for needle in [
            "old%40",
            "old@account",
            "private",
            "test-token",
            "separate-name",
            "sample-password",
            "auth%23",
            "hidden",
            "basic:",
        ] {
            assert!(!out.contains(needle));
        }
    }
    let mut other = cfg.translation.clone();
    other.url = "https://elsewhere.invalid".into();
    assert!(matches!(
        credentials::read(&vault, &other.credential_id, &other.scope()),
        Err(Error::Invalid)
    ));
}

#[test]
fn legacy_separate_file_and_os_entries_migrate_once() {
    let files = Fixture::new();
    let vault = Memory::default();
    let old = files.0.join("translation.toml");
    fs::write(
        &old,
        "engine=1\nregion='test'\nproxy='http://account@host:80'\n",
    )
    .unwrap();
    for k in ["service:Azure", "proxy:http://host:80|account"] {
        vault
            .create(
                k,
                &Record {
                    scope: String::new(),
                    username: String::new(),
                    value: "fake-legacy-key".into(),
                },
            )
            .unwrap();
    }
    let cfg = load_with(&files.path(), false, &vault).unwrap();
    assert_eq!(cfg.translation.engine, 1);
    assert!(credentials::valid_id(&cfg.translation.credential_id));
    assert!(credentials::valid_id(&cfg.network_proxy.credential_id));
    assert_eq!(vault.entries.borrow().len(), 2);
    assert!(!fs::read_to_string(old).unwrap().contains("account"));
    vault.deny.set(true);
    assert!(load_with(&files.path(), true, &vault).is_ok());
}

#[test]
fn disabled_vault_bad_toml_and_ambiguous_auth_preserve_original() {
    let files = Fixture::new();
    let vault = Memory::default();
    vault.deny.set(true);
    let path = files.path();
    for raw in [
        "[translation]\nengine=1\napi_key='sensitive-example'",
        "field='sensitive-example",
        "[translation]\nurl='https://token@host?key=sensitive-example'",
        "[network_proxy]\naddress='https://user:sensitive-example@host:0'",
        "[[translation_services]]\nid=0",
        "service_config_version=99",
    ] {
        fs::write(&path, raw).unwrap();
        let err = load_with(&path, true, &vault).unwrap_err();
        assert!(!err.contains("sensitive-example"));
        assert!(fs::read_to_string(&path).unwrap() == raw);
        assert!(vault.entries.borrow().is_empty());
    }
}

#[test]
fn failed_write_or_cancel_roll_back_new_entries_then_edit_and_remove() {
    let files = Fixture::new();
    let vault = Memory::default();
    let mut current = AppConfig::default();
    let mut next = current.clone();
    next.translation.engine = 1;
    next.translation.region = "west".into();
    let mut changes = Changes::new(&vault);
    changes.service(&mut next.translation, "initial").unwrap();
    changes.commit(&mut current, next, &files.path()).unwrap();
    let initial = current.translation.clone();
    for cancel in [true, false] {
        let mut changed = current.clone();
        let mut changes = Changes::new(&vault);
        changes
            .service(&mut changed.translation, "another")
            .unwrap();
        if cancel {
            drop(changes);
        } else {
            assert!(changes.commit(&mut current, changed, &files.0).is_err());
        }
        assert_eq!(initial, current.translation);
        assert_eq!(vault.entries.borrow().len(), 1);
    }
    let mut next = current.clone();
    let mut changes = Changes::new(&vault);
    changes.service(&mut next.translation, "changed").unwrap();
    changes.commit(&mut current, next, &files.path()).unwrap();
    assert_ne!(initial.credential_id, current.translation.credential_id);
    assert_eq!(vault.entries.borrow().len(), 1);
    let next = AppConfig::default();
    assert!(
        Changes::new(&vault)
            .commit(&mut current, next, &files.path())
            .unwrap()
    );
    assert!(vault.entries.borrow().is_empty());
}

#[test]
fn password_only_edit_preserves_user_and_denied_cleanup_is_reported() {
    let files = Fixture::new();
    let vault = Memory::default();
    let mut current = AppConfig::default();
    let mut next = current.clone();
    next.network_proxy = NetworkProxy::custom("http://proxy.test:7890").unwrap();
    next.network_proxy.username = "demo-user".into();
    assert!(next.serialized().is_err());
    for value in ["one", "two"] {
        let mut changes = Changes::new(&vault);
        changes.proxy(&mut next.network_proxy, value).unwrap();
        assert!(next.network_proxy.username.is_empty());
        changes
            .commit(&mut current, next.clone(), &files.path())
            .unwrap();
        let proxy = &current.network_proxy;
        let stored = credentials::read(&vault, &proxy.credential_id, &proxy.scope()).unwrap();
        assert!(stored.username == "demo-user" && stored.value == value);
    }
    vault.deny_delete.set(true);
    assert!(
        !Changes::new(&vault)
            .commit(&mut current, AppConfig::default(), &files.path())
            .unwrap()
    );
    assert!(current.network_proxy.credential_id.is_empty());
}

#[test]
fn independent_profiles_preserve_active_service_and_scope_across_restart() {
    let files = Fixture::new();
    let vault = Memory::default();
    let mut current = AppConfig::default();
    let id = current.next_service_id();
    for i in 0..2 {
        let mut next = current.clone();
        let mut service = Config {
            engine: 3,
            id: next.next_service_id(),
            name: format!("Service {i}"),
            model: format!("model-{i}"),
            url: "https://api.deepseek.com".into(),
            ..Default::default()
        };
        let mut changes = Changes::new(&vault);
        changes.service(&mut service, "test-credential").unwrap();
        if i == 0 {
            let mut policy = NetworkProxy::custom("socks5h://service.invalid:7890").unwrap();
            policy.username = "demo".into();
            changes.proxy(&mut policy, "pass").unwrap();
            service.proxy = Some(policy);
        }
        next.store_service(service, true).unwrap();
        changes.commit(&mut current, next, &files.path()).unwrap();
    }
    assert_eq!(vault.entries.borrow().len(), 3);
    let mut next = load_with(&files.path(), true, &vault).unwrap();
    assert!(next.translation.proxy.is_none());
    let mut edit = next.services().find(|s| s.id == id).unwrap().clone();
    edit.name = "new name".into();
    next.store_service(edit, false).unwrap();
    assert_ne!(next.translation.id, id);
    next.activate_service(id).unwrap();
    assert_eq!(next.translation.name, "new name");
    assert!(next.translation.proxy.is_some());
    assert!(next.network_proxy.address().is_empty());
    Changes::new(&vault)
        .commit(&mut current, next, &files.path())
        .unwrap();
    let mut next = load_with(&files.path(), true, &vault).unwrap();
    assert_eq!(next.translation.id, id);
    next.delete_service(id).unwrap();
    assert_eq!(next.translation.engine, 0);
    Changes::new(&vault)
        .commit(&mut current, next, &files.path())
        .unwrap();
    assert_eq!(vault.entries.borrow().len(), 1);
}

#[test]
fn mixed_legacy_sources_secure_both_files_without_shadowing_explicit_settings() {
    for saved_global in [false, true] {
        let files = Fixture::new();
        let path = files.path();
        let separate = files.0.join("translation.toml");
        let vault = Memory::default();
        let global = if saved_global {
            "[network_proxy]\nmode='system'\n"
        } else {
            ""
        };
        fs::write(
            &path,
            format!("{global}[translation]\nengine=0\nname='Active'\n"),
        )
        .unwrap();
        fs::write(&separate, "engine=2\nmodel='retained'\nurl='https://example.org/v1'\napi_key='old-private'\nproxy='https://old-user:old-pass@host:7890'").unwrap();
        let config = load_with(&path, true, &vault).unwrap();
        assert_eq!(config.translation.name, "Active");
        assert_eq!(config.network_proxy.address().is_empty(), saved_global);
        let protected = fs::read_to_string(&separate).unwrap();
        assert!(!protected.contains("old-"));
        assert!(!fs::read_to_string(&path).unwrap().contains("old-"));
        let old: Config = toml::from_str(&protected).unwrap();
        assert_eq!(old.model, "retained");
        assert!(
            credentials::read(&vault, &old.credential_id, &old.scope())
                .unwrap()
                .value
                == "old-private"
        );
        // Simulate interruption after the sidecar replacement, before the
        // primary replacement. Do not allocate another pair of vault items.
        fs::write(&path, "theme='light'").unwrap();
        let resumed = load_with(&path, true, &vault).unwrap();
        assert_eq!(resumed.translation.model, "retained");
        assert!(resumed.translation.proxy.is_none());
        assert_eq!(resumed.network_proxy.address(), "https://host:7890");
        assert_eq!(vault.entries.borrow().len(), 2);
    }
}

#[test]
fn separate_import_rolls_back_when_credentials_cannot_be_saved() {
    let files = Fixture::new();
    let path = files.path();
    let separate = files.0.join("translation.toml");
    let vault = Memory::default();
    vault.deny.set(true);
    let old = "engine=1\nregion='test'\nkey='fixture-secret'";
    fs::write(&separate, old).unwrap();
    assert!(load_with(&path, false, &vault).is_err());
    assert!(!path.exists());
    assert!(fs::read_to_string(separate).unwrap() == old);
    assert!(vault.entries.borrow().is_empty());
}

/// Exercise the production vault without opening the user's config or looking
/// up a legacy account. The only endpoint is the listener owned by this test.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn temporary_native_vault_service_lifecycle() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::atomic::AtomicBool,
        time::Duration,
    };
    if std::env::var_os("SCHIM_TEST_NATIVE_VAULT").is_none() {
        return;
    }
    struct Cleanup(Vec<String>);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for id in &self.0 {
                let _ = System.remove(Location::Current(id));
            }
        }
    }
    let files = Fixture::new();
    let path = files.path();
    let mut guard = Cleanup(Vec::new());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let [key, user, password, rotated] = std::array::from_fn(|_| credentials::new_id().unwrap());
    fs::write(
        &path,
        format!(
            r#"
service_config_version=1
[network_proxy]
mode="custom"
address="http://{user}:{password}@127.0.0.1:7890"
[translation]
engine=2
url="http://{endpoint}/v1"
api_key="{key}"
model="fixture"
"#
        ),
    )
    .unwrap();
    let imported = load_with(&path, true, &System).unwrap();
    guard
        .0
        .extend(imported.references().into_iter().map(str::to_owned));
    drop(imported);
    assert_eq!(guard.0.len(), 2);
    let mut current = load_with(&path, true, &System).unwrap();
    let config = fs::read_to_string(&path).unwrap();
    assert!(
        [&key, &user, &password]
            .iter()
            .all(|s| !config.contains(s.as_str()))
    );
    let proxy = &current.network_proxy;
    let auth = credentials::read(&System, &proxy.credential_id, &proxy.scope()).unwrap();
    assert!(auth.username == user && auth.value == password);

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
        assert!(header.starts_with("GET /v1/models HTTP/"));
        assert!(header.contains(&format!("Authorization: Bearer {key}")));
        assert!(!header.contains("Proxy-Authorization:"));
        let body = format!(r#"{{"data":[{{"id":"fixture"}},{{"id":"echo/{key}"}}]}}"#);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let ids = current
        .translation
        .models("", None, &AtomicBool::new(false))
        .unwrap();
    server.join().unwrap();
    assert!(ids == ["fixture"]);
    let mut next = current.clone();
    let mut changes = Changes::new(&System);
    changes.service(&mut next.translation, &rotated).unwrap();
    changes.proxy(&mut next.network_proxy, &rotated).unwrap();
    guard
        .0
        .extend(next.references().into_iter().map(str::to_owned));
    assert!(changes.commit(&mut current, next, &path).unwrap());
    assert!(!fs::read_to_string(&path).unwrap().contains(&rotated));
    for id in &guard.0[..2] {
        assert!(System.read(Location::Current(id)).unwrap().is_none());
    }
    let mut current = load_with(&path, true, &System).unwrap();
    for id in current.references() {
        assert!(System.read(Location::Current(id)).unwrap().unwrap().value == rotated);
    }
    let mut next = current.clone();
    next.delete_service(next.translation.id).unwrap();
    next.network_proxy = NetworkProxy::default();
    assert!(
        Changes::new(&System)
            .commit(&mut current, next, &path)
            .unwrap()
    );
    assert!(
        load_with(&path, true, &System)
            .unwrap()
            .references()
            .is_empty()
    );
    for id in &guard.0 {
        assert!(System.read(Location::Current(id)).unwrap().is_none());
    }
    guard.0.clear();
}
