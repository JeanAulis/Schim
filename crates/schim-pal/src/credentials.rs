//! Only opaque IDs are visible outside the OS vault. Old account names are
//! read during migration only. Never format entries, raw errors or records.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Denied,
    Invalid,
    Unsupported,
    Missing,
}

pub struct Record {
    pub scope: String,
    pub username: String,
    pub value: String,
}

pub enum Location<'a> {
    Current(&'a str),
    LegacyProxy(&'a str),
    LegacyService(&'a str),
}

pub trait Vault {
    fn read(&self, location: Location<'_>) -> Result<Option<Record>, Error>;
    fn create(&self, id: &str, record: &Record) -> Result<(), Error>;
    fn remove(&self, location: Location<'_>) -> Result<(), Error>;
}

pub struct System;

pub fn new_id() -> Result<String, Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Denied)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Reject a stale or manually copied reference before sending anything.
pub fn read(vault: &impl Vault, id: &str, scope: &str) -> Result<Record, Error> {
    if !valid_id(id) {
        return Err(Error::Invalid);
    }
    let record = vault.read(Location::Current(id))?.ok_or(Error::Missing)?;
    if record.scope != scope {
        return Err(Error::Invalid);
    }
    Ok(record)
}

#[cfg(any(target_os = "macos", windows))]
impl Location<'_> {
    fn entry(&self) -> Result<keyring::Entry, Error> {
        let (service, account) = match self {
            Self::Current(id) if valid_id(id) => ("Schim.Credentials.v1", *id),
            Self::Current(_) => return Err(Error::Invalid),
            Self::LegacyProxy(name) => ("Schim.Proxy", *name),
            Self::LegacyService(name) => ("Schim.Translator", *name),
        };
        keyring::Entry::new(service, account).map_err(|_| Error::Denied)
    }
}

#[cfg(any(target_os = "macos", windows))]
impl Vault for System {
    fn read(&self, location: Location<'_>) -> Result<Option<Record>, Error> {
        let entry = location.entry()?;
        let result = if matches!(location, Location::Current(_)) {
            entry.get_secret().map(|bytes| {
                let (scope, username, value) =
                    serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
                Ok(Record {
                    scope,
                    username,
                    value,
                })
            })
        } else {
            // Windows legacy passwords were stored as UTF-16, not raw bytes.
            entry.get_password().map(|value| {
                Ok(Record {
                    scope: String::new(),
                    username: String::new(),
                    value,
                })
            })
        };
        match result {
            Ok(record) => record.map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(Error::Denied),
        }
    }

    fn create(&self, id: &str, record: &Record) -> Result<(), Error> {
        let entry = Location::Current(id).entry()?;
        if !matches!(entry.get_secret(), Err(keyring::Error::NoEntry)) {
            return Err(Error::Denied);
        }
        let bytes = serde_json::to_vec(&(&record.scope, &record.username, &record.value))
            .map_err(|_| Error::Invalid)?;
        entry.set_secret(&bytes).map_err(|_| Error::Denied)
    }

    fn remove(&self, location: Location<'_>) -> Result<(), Error> {
        match location.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(Error::Denied),
        }
    }
}

// keyring's fallback backend is in-memory. Do not report a successful save on
// targets where no secure persistent backend has been configured.
#[cfg(not(any(target_os = "macos", windows)))]
impl Vault for System {
    fn read(&self, _: Location<'_>) -> Result<Option<Record>, Error> {
        Err(Error::Unsupported)
    }
    fn create(&self, _: &str, _: &Record) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn remove(&self, _: Location<'_>) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_validation_guards_entry_namespace() {
        let first = new_id().unwrap();
        assert!(valid_id(&first));
        assert_ne!(first, new_id().unwrap());
        for bad in ["", "../", "account", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"] {
            assert!(!valid_id(bad));
            assert!(matches!(read(&System, bad, "x"), Err(Error::Invalid)));
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn temporary_native_vault_roundtrip() {
        // A headless runner may not have a login keychain. Opt in on a test
        // machine; operate on one random entry created by this test only.
        if std::env::var_os("SCHIM_TEST_NATIVE_VAULT").is_none() {
            return;
        }
        const CHILD: &str = "SCHIM_TEST_VAULT_READ_ID";
        let sample = Record {
            scope: "test|localhost".into(),
            username: "unit-test".into(),
            value: "dummy-only-123".into(),
        };
        if let Ok(id) = std::env::var(CHILD) {
            let stored = read(&System, &id, &sample.scope).unwrap();
            assert!(sample.username == stored.username && sample.value == stored.value);
            return;
        }
        let id = new_id().unwrap();
        System.create(&id, &sample).unwrap();
        // Reopen from another instance of this signed test executable. Only
        // the opaque ID crosses the process boundary, never the credential.
        let restart = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "credentials::tests::temporary_native_vault_roundtrip",
            ])
            .env(CHILD, &id)
            .status();
        let stored = read(&System, &id, &sample.scope);
        let other = read(&System, &id, "test|elsewhere");
        let collision = System.create(&id, &sample);
        System.remove(Location::Current(&id)).unwrap();
        assert!(matches!(
            read(&System, &id, &sample.scope),
            Err(Error::Missing)
        ));
        assert!(restart.unwrap().success());
        assert!(matches!(other, Err(Error::Invalid)));
        assert!(collision.is_err());
        let stored = stored.unwrap();
        assert!(sample.username == stored.username && sample.value == stored.value);
    }
}
