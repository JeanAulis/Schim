//! Embeds the Windows application icon into `schim-app.exe`.
//!
//! The `.ico` file is converted into a compiled resource (`.res`) right here, in Rust, and
//! handed to the linker: MSVC `link.exe` and `lld-link` accept `.res` inputs directly, so
//! the build needs neither `rc.exe` nor any C/C++ tooling. Other targets are untouched.

use std::path::{Path, PathBuf};
use std::{env, fs};

const ICON: &str = "../../assets/icons/Schim.ico";

/// `RT_ICON` / `RT_GROUP_ICON` from `winuser.h`.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// The group's ordinal; Explorer uses the lowest-numbered group as the file icon.
const GROUP_ID: u16 = 1;
/// `MOVEABLE | DISCARDABLE` and `MOVEABLE | PURE | DISCARDABLE`, as `rc.exe` writes them.
const ICON_FLAGS: u16 = 0x1010;
const GROUP_FLAGS: u16 = 0x1030;
/// LANG_NEUTRAL / SUBLANG_NEUTRAL.
const LANGUAGE: u16 = 0;

fn main() {
    translation();
    println!("cargo:rerun-if-changed={ICON}");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || target_env != "msvc" {
        return;
    }
    let ico = fs::read(ICON).unwrap_or_else(|e| panic!("reading {ICON}: {e}"));
    let res = ico_to_res(&ico).unwrap_or_else(|e| panic!("{ICON}: {e}"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("schim-icon.res");
    fs::write(&out, res).unwrap_or_else(|e| panic!("writing {}: {e}", out.display()));
    link_res(&out);
}

fn link_res(res: &Path) {
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Converts an `.ico` file into a `.res` holding one `RT_ICON` per image plus the
/// `RT_GROUP_ICON` directory that ties them together.
fn ico_to_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    let u16_at = |at: usize| -> Result<u16, String> {
        ico.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| "truncated icon directory".to_string())
    };
    let u32_at = |at: usize| -> Result<u32, String> {
        ico.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "truncated icon directory".to_string())
    };
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return Err("not an .ico file".into());
    }
    let count = u16_at(4)?;
    if count == 0 {
        return Err("icon has no images".into());
    }

    let mut res = Vec::new();
    // Every .res file starts with an empty entry that marks it as 32-bit.
    push_entry(&mut res, 0, 0, 0, &[]);

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&count.to_le_bytes());
    for i in 0..count {
        let entry = 6 + usize::from(i) * 16;
        let len = u32_at(entry + 8)? as usize;
        let offset = u32_at(entry + 12)? as usize;
        let image = ico
            .get(offset..offset + len)
            .ok_or_else(|| format!("image {i} lies outside the file"))?;
        let id = i + 1;
        push_entry(&mut res, RT_ICON, id, ICON_FLAGS, image);
        // GRPICONDIRENTRY: the ICONDIRENTRY fields with the file offset replaced by the id.
        group.extend_from_slice(&ico[entry..entry + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    push_entry(&mut res, RT_GROUP_ICON, GROUP_ID, GROUP_FLAGS, &group);
    Ok(res)
}

/// Appends one `RESOURCEHEADER` (ordinal type and name) and its DWORD-padded data.
fn push_entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    const HEADER_SIZE: u32 = 32;
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]);
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]);
    res.extend_from_slice(&name.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // data version
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&LANGUAGE.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // version
    res.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    res.extend_from_slice(data);
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}

fn translation() {
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let deployment = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.0".into());
    println!("cargo:rustc-check-cfg=cfg(apple_translate)");
    println!("cargo:rerun-if-changed=Translation.swift");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    let out = env::var("OUT_DIR").unwrap();
    let result = std::process::Command::new("xcrun")
        .args([
            "swiftc",
            "-Xfrontend",
            "-disable-autolink-framework",
            "-Xfrontend",
            "Translation",
            "-module-cache-path",
            &format!("{out}/swift-cache"),
            "-module-name",
            "SchimLocal",
            "-parse-as-library",
            "-target",
            &format!("{arch}-apple-macos{deployment}"),
            "-emit-object",
            "Translation.swift",
            "-o",
            &format!("{out}/Translation.o"),
        ])
        .status();
    if result.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-cfg=apple_translate");
        println!("cargo:rustc-link-arg={out}/Translation.o");
        println!("cargo:rustc-link-search=native=/usr/lib/swift");
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    } else {
        println!("cargo:warning=Apple offline translation requires SDK 26+")
    }
}
