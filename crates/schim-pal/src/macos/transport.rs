//! Read the current network service snapshot without changing system settings.
use std::process::Command;

pub(crate) fn curl() -> Option<Command> {
    Some(Command::new("/usr/bin/curl"))
}

pub(crate) fn proxy_settings() -> Option<String> {
    let out = Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
