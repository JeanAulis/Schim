//! Only use system executables. Never resolve a command against the working directory.
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

fn system(name: &str) -> Option<Command> {
    let root = PathBuf::from(std::env::var_os("SystemRoot")?);
    if !root.is_absolute() {
        return None;
    }
    let mut cmd = Command::new(root.join("System32").join(name));
    cmd.creation_flags(0x08000000);
    Some(cmd)
}

pub(crate) fn curl() -> Option<Command> {
    system("curl.exe")
}

pub(crate) fn proxy_settings() -> Option<String> {
    let out = system("reg.exe")?
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
        ])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
