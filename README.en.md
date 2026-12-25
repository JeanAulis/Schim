<p align="center">
  <img src="assets/icons/AppIcon-1024.png" width="128" alt="Schim">
</p>

<h1 align="center">Schim</h1>

<p align="center">
  Capture, pin, OCR and record
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS-2B2A2E?style=flat-square" alt="platform: macOS">
  <img src="https://img.shields.io/badge/Rust-2024-2B2A2E?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPU-wgpu%20%2B%20vello-2B2A2E?style=flat-square" alt="GPU: wgpu + vello">
  <img src="https://img.shields.io/badge/license-Apache--2.0-2B2A2E?style=flat-square" alt="license: Apache-2.0">
</p>

<p align="center">
  <a href="README.md">简体中文</a> · <b>English</b>
</p>

---

*Schim* is Dutch for "shade". Press a shortcut and the screen freezes within a frame; the area you select can be annotated, pinned to your desktop, read as text, or recorded.

It's written entirely in Rust. Rendering runs on the GPU through `wgpu` (Metal) and `vello`, and system features call the native frameworks directly. There's no WebView process, and no bundled FFmpeg or OCR model.

## Features

|  |  |
| :--- | :--- |
| **Instant capture** | `ScreenCaptureKit` capture with Z-ordered window detection via `CGWindowListCopyWindowInfo` for snapping; a single shared GPU context freezes the screen on keypress |
| **Non-destructive annotation** | Rectangles, ellipses, straight and curved arrows, smoothed pen, highlighter, step counters, GPU mosaic and Kawase blur, and IME-aware text. Every shape can be reselected, moved, reshaped and recolored, with unlimited undo/redo |
| **Lossless pins** | Pins share one `SchimDocument` with the capture, so vector annotations stay sharp at any zoom. Idle pins compress their source with `QOI + LZ4` (about 70% less memory) and return to editing in under 2 ms with `E` |
| **Scrolling capture pins** | Select **Pin** to open a read-only view. Zoom with the wheel or `+` / `-`, and press `0` for native pixels. Drag to pan, hold `Shift` and drag to move the window, and right-click or press `Esc` to close. |
| **Offline OCR** | Uses the system `Vision.framework` at zero extra size. Copy all text at once, or drag over part of a pin to copy it, Live Text style |
| **Hardware recording** | H.264 MP4 through `SCRecordingOutput` + `VideoToolbox`, system audio included, or streamed GIF export. The floating control bar is hidden from the recording |
| **Bilingual UI** | Simplified Chinese and English, following the system by default or set in `config.toml` |

## Getting started

You need macOS and a stable Rust toolchain. Screen recording uses `SCRecordingOutput`, which requires macOS 15 or later.

```bash
cargo build --release
```

```bash
./target/release/schim-app
```

Schim then lives in the menu bar. Flags jump straight to a feature:

| Flag | What it does |
| :--- | :--- |
| `--capture` | Start a capture right after launch |
| `--settings` | Open the keyboard shortcuts window |
| `--self-test` | Non-interactive end-to-end check: GPU, displays, window tree, pin re-editing, Vision OCR, GIF |

> [!NOTE]
> The first capture or recording triggers a macOS permission prompt. Enable `schim-app` under System Settings → Privacy & Security → Screen Recording (or your terminal, if you launched it from one).
>
> Remove the app from the permissions section and add it again when update.

### Building and packaging on Windows

With a stable Rust MSVC toolchain and [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`choco install innosetup -y` or `winget install JRSoftware.InnoSetup`), run the packaging script to produce x64 / arm64 installers (`.exe`), portable `.zip` archives, and `SHA256SUMS.txt`:

```powershell
# Build and package both x64 and arm64 (requires matching Rust targets and MSVC build tools)
.\scripts\package-windows.ps1 -Arch all

# Build a single architecture (x64 or arm64) into dist/windows/
.\scripts\package-windows.ps1 -Arch x64

# Generate only portable .zip archives and checksums when Inno Setup is not installed
.\scripts\package-windows.ps1 -Arch x64 -SkipInstaller
```

## Keyboard shortcuts

Every shortcut can be re-recorded from the menu bar under Keyboard Shortcuts…: click a key pill on the right and press the new combination or `F1`–`F12`. Conflicts are detected automatically and changes apply instantly.

## Configuration

The config file lives at `~/Library/Application Support/Schim/config.toml`. After saving, click Reload Config File in the menu bar to apply it. That includes switching the language, so there's no need to restart.

```toml
# UI language: "auto" (follow the system), "zh-Hans" or "en"
language = "auto"

[shortcuts]
global_capture = "Cmd+Shift+A"
global_ocr = "Cmd+Shift+O"
global_record = "Cmd+Shift+R"
global_unlock_pins = "Cmd+Shift+U"
local_pin = "T"
local_edit_pin = "E"
local_ocr = "O"
local_passthrough = "P"
local_copy_color = "C"
```

## Architecture

```text
schim-app ──► schim-pal::platform    System features (capture, OCR, recording, tray, hotkeys)
    │           └─ macos/            ScreenCaptureKit · Vision · VideoToolbox · AppKit
    ├──────► schim-render            wgpu + vello + parley, GPU compositing and WGSL filters
    ├──────► schim-gif               Streaming palette-quantized GIF encoder
    └──────► schim-core              Document model, geometry, history, shortcuts, i18n
```

`schim-app` reaches the system only through `schim_pal::platform` and `schim_pal::paths`, which keeps the native backend isolated from the rest. The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (Chinese).

| Branch | Role |
| :--- | :--- |
| `main` | The only trunk; all work lands here through PRs |
| `vX.Y.x` | Release branch per version; `-pre` and stable tags go here |
| `<type>/<platform>/<topic>` | Short-lived work branches, e.g. `feat/mac/menu-bar` |

See [docs/BRANCHING.md](docs/BRANCHING.md) for the full branching rules (Chinese).

## Contributing

```bash
cargo test --workspace
```

The suite includes Metal GPU offscreen compositing and Vision OCR tests, so it needs to run on macOS.

When you add UI text, put both the Chinese and English strings in the `catalog!` table in [`crates/schim-core/src/i18n.rs`](crates/schim-core/src/i18n.rs). A missing language fails the build.

## License

[Apache-2.0](LICENSE).
