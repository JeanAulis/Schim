use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    println!("cargo:rerun-if-changed=src/macos/Translation.swift");
    println!("cargo:rustc-check-cfg=cfg(apple_translate)");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    translation();
    mp4_writer();
}

fn sdk_supports_translation() -> bool {
    let Ok(output) = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-version"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let version = String::from_utf8_lossy(&output.stdout);
    version
        .trim()
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 26)
}

fn translation() {
    if !sdk_supports_translation() {
        println!("cargo:warning=Apple offline translation requires SDK 26+");
        return;
    }
    let deployment = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.0".into());
    let arch = if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let source = "src/macos/Translation.swift";
    let object = out.join("Translation.o");
    let output = Command::new("xcrun")
        .args([
            "swiftc",
            "-Xfrontend",
            "-disable-autolink-framework",
            "-Xfrontend",
            "Translation",
            "-module-cache-path",
            &format!("{}/swift-cache", out.display()),
            "-module-name",
            "SchimLocal",
            "-parse-as-library",
            "-target",
            &format!("{arch}-apple-macos{deployment}"),
            "-emit-object",
            source,
            "-o",
        ])
        .arg(&object)
        .output();
    match &output {
        Ok(o) if o.status.success() => {}
        Ok(o) => panic!(
            "Apple offline translation compilation failed: {}",
            String::from_utf8_lossy(&o.stderr)
        ),
        Err(e) => panic!("failed to run xcrun swiftc: {e}"),
    }
    let archive = out.join("libschim_translation.a");
    let status = Command::new("xcrun")
        .args(["ar", "rcs"])
        .arg(&archive)
        .arg(&object)
        .status()
        .unwrap_or_else(|e| panic!("failed to run xcrun ar: {e}"));
    assert!(status.success(), "failed to archive libschim_translation.a");
    println!("cargo:rustc-cfg=apple_translate");
    println!("cargo:apple_translate=1");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=schim_translation");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

fn mp4_writer() {
    let src = "src/macos/mp4_writer.m";
    println!("cargo:rerun-if-changed={src}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let obj = out.join("mp4_writer.o");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let arch = if arch == "aarch64" { "arm64" } else { &arch };
    assert!(
        Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-arch",
                arch,
                "-fobjc-arc",
                "-fblocks",
                "-Wall",
                "-c",
                src,
                "-o"
            ])
            .arg(&obj)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("xcrun")
            .args(["ar", "rcs"])
            .arg(out.join("libschim_mp4.a"))
            .arg(obj)
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=schim_mp4");
    for framework in [
        "AVFoundation",
        "CoreMedia",
        "ScreenCaptureKit",
        "Foundation",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
