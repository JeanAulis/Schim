<p align="center">
  <img src="assets/icons/AppIcon-1024.png" width="128" alt="Schim">
</p>

<h1 align="center">Schim</h1>

<p align="center">
  Capture, pin, OCR, record and translate
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS-2B2A2E?style=flat-square" alt="platform: macOS">
  <img src="https://img.shields.io/badge/platform-Windows-2B2A2E?style=flat-square" alt="platform: Windows">
  <img src="https://img.shields.io/badge/Rust-2024-2B2A2E?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPU-wgpu%20%2B%20vello-2B2A2E?style=flat-square" alt="GPU: wgpu + vello">
  <img src="https://img.shields.io/badge/license-Apache--2.0-2B2A2E?style=flat-square" alt="license: Apache-2.0">
</p>

<p align="center">
  <a href="README.md">简体中文</a> · <b>English</b>
</p>

---

*Schim* is Dutch for "shade". Select part of your screen to annotate it, pin it, read text or codes, translate, or record.

The project is primarily Rust (`schim-core` / `schim-render` / `schim-gif` / `schim-pal` / `schim-app`), with GPU rendering through `wgpu` + `vello` and text shaping through `parley`. System features are called through native `schim-pal` backends: **macOS** uses AppKit / `ScreenCaptureKit` / `Vision` / `VideoToolbox` plus a Swift/ObjC bridge to the `Translation` framework; **Windows** uses Win32 / GDI / WinRT OCR / Media Foundation / WASAPI. There is no WebView process, and no bundled FFmpeg or OCR model.

## Platform support

| Capability | macOS | Windows |
| :--- | :--- | :--- |
| Capture & window snapping | `ScreenCaptureKit` + `CGWindowListCopyWindowInfo` | GDI per-display capture + DWM window bounds mapped to logical coordinates |
| Annotation, pins & scrolling capture | Shared `SchimDocument` + GPU rendering | Shared `SchimDocument` + GPU rendering |
| Offline OCR | System `Vision.framework` / Live Text word selection | System WinRT OCR (prompts to open Language settings when the language pack is missing) |
| Recording & GIF | `SCRecordingOutput` + `VideoToolbox` hardware H.264 MP4; GIF export | GDI capture + Media Foundation MP4 + WASAPI audio + GIF export |
| CJK IME | Native transparent `NSTextView` overlay | Native Unicode EDIT child window |
| Clipboard / tray / hotkeys | AppKit + `NSPasteboard` + menu bar | Win32 clipboard / tray / hotkeys |
| Translation | Apple Offline via the Swift `Translation` bridge (macOS 26+ and language packs) or cloud providers | Cloud and compatible translation services (system offline translation is unavailable on Windows) |

> The minimum macOS packaging version is **15** (`LSMinimumSystemVersion` and `MACOSX_DEPLOYMENT_TARGET=15.0`); recording through `SCRecordingOutput` requires macOS 15 or later. Apple Offline translation requires building with the macOS 26+ SDK, macOS 26+ and downloaded source/target language packs; otherwise use a cloud service.

## Features

|  |  |
| :--- | :--- |
| **Instant capture** | macOS `ScreenCaptureKit` / Windows GDI full-display capture with Z-ordered window detection and snapping; mixed-DPI aware |
| **Non-destructive annotation** | Rectangles, ellipses, straight and curved arrows, smoothed pen, highlighter, step counters, GPU mosaic and Kawase blur, and IME-aware text. Every shape can be reselected, moved, reshaped and recolored, with unlimited undo/redo |
| **Lossless pins** | Pins share one `SchimDocument` with the capture, so vector annotations stay sharp at any zoom. Idle pins compress their source with `QOI + LZ4`. Press `E` to resume editing |
| **Scrolling capture pins** | Select **Pin** to open a read-only view. Zoom with the wheel or `+` / `-`, and press `0` for native pixels. Drag to pan, hold `Shift` and drag to move the window, and right-click or press `Esc` to close. |
| **Offline OCR** | Uses system `Vision.framework` on macOS and WinRT OCR on Windows at zero extra size. Copy all text at once, or drag over part of a pin to copy it, Live Text style |
| **Hardware recording** | macOS uses `SCRecordingOutput` + `VideoToolbox` (system audio included); Windows uses Media Foundation + WASAPI; or streamed GIF export. The floating control bar is hidden from the recording |
| **In-place & screenshot translation** | Apple Offline (macOS 26+ with language packs) or cloud providers, with source comparison and a bilingual UI |
| **Bilingual UI** | Simplified Chinese and English, following the system by default or set in `config.toml` |

## Getting started

### macOS

You need macOS 15+ and a stable Rust toolchain.

```bash
cargo build --release
./target/release/schim-app
```

Schim then lives in the menu bar. The first capture or recording triggers a macOS permission prompt: enable `schim-app` under System Settings → Privacy & Security → Screen Recording (or your terminal, if you launched it from one). If permissions stop working after an update, remove the old entry and add it again. The config file lives at `~/Library/Application Support/Schim/config.toml`.

Local DMG packaging is available through `scripts/package-macos.sh`, and the Release workflow builds the universal DMG; see [docs/MACOS_ROADMAP.md](docs/MACOS_ROADMAP.md) for the difference between ad-hoc test packages and Apple notarization.

### Windows

You need Windows 10/11, a stable Rust MSVC toolchain, and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for installers (`choco install innosetup -y` or `winget install JRSoftware.InnoSetup`).

```powershell
cargo build --release
.\target\release\schim-app.exe
```

Schim then lives in the system tray. Windows has no macOS-style screen-recording permission panel. OCR prefers the system user language and prompts to open Language settings to install the needed Windows OCR language pack, then retry. The config file lives at `%APPDATA%\Schim\config.toml`.

The Windows packaging script produces x64 / arm64 installers (`-setup.exe`), portable `.zip` archives, and `SHA256SUMS.txt`:

```powershell
# Build and package both x64 and arm64 (requires matching Rust targets and MSVC build tools)
.\scripts\package-windows.ps1 -Arch all

# Build a single architecture (x64 or arm64) into dist/windows/
.\scripts\package-windows.ps1 -Arch x64

# Generate only portable .zip archives and checksums when Inno Setup is not installed
.\scripts\package-windows.ps1 -Arch x64 -SkipInstaller
```

#### Windows unsigned stage: manual download and verification

Windows installers and portable archives are **not code signed yet**, so:

- Downloading or first running them may trigger Windows SmartScreen warnings.
- **In-app auto-update is disabled on Windows.** Download new versions manually from [GitHub Releases](https://github.com/JeanAulis/Schim/releases), choosing the matching `Schim-<VERSION>-windows-<x64|arm64>-setup.exe` installer or `.zip` portable package, and verify against the same version's `SHA256SUMS.txt`.
- Example verification command:

```powershell
Get-ChildItem .\Schim-*-windows-x64-setup.exe | Get-FileHash -Algorithm SHA256
```

Compare the output hash with the matching filename line in `SHA256SUMS.txt` for that version (case-insensitive). **Do not run the file if the hash differs or `SHA256SUMS.txt` is missing**; check the assets on the GitHub Release page instead. Old bare `.exe` package names are retired. Code-signed in-app auto-updates on Windows remain future work; see [docs/WINDOWS_ROADMAP.md](docs/WINDOWS_ROADMAP.md).

### Flags

| Flag | What it does |
| :--- | :--- |
| `--capture` | Start a capture right after launch |
| `--settings` | Open the keyboard shortcuts window |
| `--restart` | Windows restart handoff flag used with the single-instance lock |
| `--self-test` | Non-interactive end-to-end check: GPU, displays, window tree, pin re-editing, OCR, GIF |

## Keyboard shortcuts

Every shortcut can be re-recorded from the menu bar / tray menu under Keyboard Shortcuts…: click a key pill on the right and press the new combination or `F1`–`F12`. Conflicts are detected automatically and changes apply instantly.

- **macOS examples**: `Cmd+Shift+A` (capture), `Cmd+Shift+O` (OCR), `Cmd+Shift+R` (record), `Option+Shift+T` (in-place translation).
- **Windows examples**: `Ctrl+Shift+A` (capture), `Ctrl+Shift+O` (OCR), `Ctrl+Shift+R` (record), `Alt+Shift+T` (in-place translation).

### Capture, pins and timers

- **Snap to windows**. In Settings → Capture & OCR, toggle Snap to windows (on by default). Hover to preview, click or press Enter to select, or drag for a custom area. Only visible pixels on the current frozen display are included.
- **Capture popovers on macOS**. Open a menu or card and press the capture shortcut. Schim freezes each display before giving keyboard focus to the selection. If the other app intercepts the shortcut or dismisses the menu early, start a timed capture first and then open the menu. [See the sequence and limitations](docs/design/capture-popovers.md)
- **Multiple pins**. Press `T` after each selection to add a pin. Use `E` to edit a regular pin and `X` to close it. Close All Pins or `Option/Alt+Shift+X` dismisses all regular and scrolling pins, including click-through windows.
- **Capture shortcuts**. Press `B` to switch between pen and select. In Settings → Shortcuts, rebind quick edit or cancel capture. The default `Esc` backs out one step at a time. A custom cancel binding closes the selection directly. Record a key, middle click or double-click with any of the three buttons. Single and double middle clicks with the same modifiers are mutually exclusive.
- **Pin shortcuts**. Find the action in Settings → Shortcuts → Pins. To edit with a double middle-click, remove Middle Click using × on Close current pin. Click the mouse shortcut beside Edit pin and double-click the middle button. A single click no longer closes the pin. `E` still works. Press `Esc` to cancel recording.
- **Scan codes**. Select one QR code or barcode with a clear margin. Click the scan icon to decode the original selection locally. Copy result copies the full text. Links never open automatically. Press `Esc` to dismiss the result and adjust your selection.
- **Text watermark**. In a screenshot or a regular pin editor, choose a color and click the stamp. Edit the suggested text and click outside to confirm. Move, edit or undo the watermark before copying or saving.
- **Countdown**. Set independent delays of 0, 3, 5 or 10 seconds in Capture and Recording. Screenshots count down before selection. Recordings count down after selection. Trigger the same action again to cancel. Standalone OCR and translation start immediately.

## In-place translation

Press `Option + Shift + T` on macOS (or `Alt + Shift + T` on Windows) and select an area; releasing translates once. You can also capture first and click the translate icon in the toolbar. It translates into Simplified Chinese by default; click the language control to choose another target. Click Show original to switch back to the source image, or enable Compare and hover a block to see source and translation side by side. The floating bar copies text; copying images, saving or pinning keeps the currently visible layers. Retry a failed request directly. Esc dismisses the language picker or comparison before exiting standalone translation.

In Settings → Translation, add a service, give it a name and choose a target language. Enter the endpoint and model, or fetch the models available to your account. Tab and Shift+Tab move between fields. Use Cmd/Ctrl+A before pasting to replace a field. Test translation sends a sample sentence. Choose Save & use to activate the new service. The list below lets you switch, edit or delete services. Editing an inactive service keeps the current selection.

- **Apple Offline** is the macOS default. It requires the macOS 26+ SDK at build time, macOS 26+ at runtime and both language packs. On Windows and earlier versions of macOS, choose a cloud service.
- **Cloud providers** include DeepSeek, Kimi / Moonshot, OpenAI, Gemini, Qwen, Zhipu GLM and Azure Translator. Azure needs a region and subscription key. Enter a model ID manually for GLM or when discovery is unavailable. Qwen accepts workspace endpoints. Choose a chat-capable model.
- **OpenAI-compatible** accepts a custom HTTPS base URL including its version path. The endpoint must support Chat Completions JSON object mode. Local services such as `http://127.0.0.1:11434/v1` can run without a key.

OCR runs locally. Cloud providers receive recognized text and may charge for requests, including sample tests. Results are cached in memory only. Each service inherits the **saved** global proxy unless you choose Direct, System or Custom for that service. Overrides affect only its translations, tests and model queries. Deleting the active cloud service returns to the local option to avoid silently sending text to another provider.

## Network proxy

Settings → Network Proxy governs Schim’s update checks, release notes, in-app package and checksum transfers, component downloads and cloud services using the global policy. Feedback and manual download pages open in the external browser, which manages its own connections. Schim leaves system settings unchanged.

- **Direct** ignores static system proxies and proxy environment variables.
- **System** uses protocol-specific environment variables first, then static macOS or Windows proxy settings. It honors bypass rules including `NO_PROXY`. Without a matching proxy, requests connect directly. PAC and automatic proxy discovery are unavailable.
- **Custom** supports HTTP, HTTPS, SOCKS5 and SOCKS5H. Enter a host and port, optionally adding a username, password and comma-separated bypass hosts or IP addresses. SOCKS5H resolves names on the proxy. Loopback translation services always connect directly.

Test connection probes `api.github.com` with the current draft. In Custom mode the probe ignores the custom bypass list. Click Save or press Cmd/Ctrl+S to apply changes to new requests. A red dot marks each page with unsaved edits. Switching pages keeps drafts. Closing, reloading or switching services offers a choice to save, discard or cancel.

API keys and proxy logins use macOS Keychain or Windows Credential Manager. Blank fields keep existing credentials for the same identity. Enter credentials again after changing endpoints. Confirm Clear credential or Remove proxy login, then save to delete. `config.toml` uses `[network_proxy]` for the global policy, `[translation]` for the active service and `[[translation_services]]` for other services, with opaque references to secure storage. Older `translation.toml` data is migrated when applicable. If access is denied, check permissions and reload settings.

If release notes are rate limited, wait for the suggested interval. For HTTP 407, check the proxy login. In Logs, select Debug and repeat the operation. Follow the request ID to see route, HTTP status, failure stage and duration. See the [workflow diagrams and diagnostic examples](docs/design/services-and-capture.md).

## Configuration

Config file locations:

- **macOS**: `~/Library/Application Support/Schim/config.toml`
- **Windows**: `%APPDATA%\Schim\config.toml`

After saving, click Reload Config File in the menu bar / tray menu to apply it. That includes switching the language, so there's no need to restart.

```toml
# UI language: "auto" (follow the system), "zh-Hans" or "en"
language = "auto"

window_snap = true
capture_delay = 0
record_delay = 0

[shortcuts]
# macOS examples: Cmd+Shift+A / Cmd+Shift+O / Cmd+Shift+R / Alt+Shift+T
# Windows examples: Ctrl+Shift+A / Ctrl+Shift+O / Ctrl+Shift+R / Alt+Shift+T
global_capture = "Cmd+Shift+A"
global_ocr = "Cmd+Shift+O"
global_translate = "Alt+Shift+T"
global_record = "Cmd+Shift+R"
global_close_pins = "Alt+Shift+X"
global_unlock_pins = "Cmd+Shift+U"
local_pin = "T"
capture_edit = "B"
local_close_pin = "X"
local_edit_pin = "E"
local_ocr = "O"
local_passthrough = "P"
local_copy_color = "C"

[shortcuts.pin_mouse]
close = ["MouseMiddle"]
edit = ["DoubleClickLeft"]
passthrough = []
```

The corresponding Windows example is `global_capture = "Ctrl+Shift+A"`, `global_ocr = "Ctrl+Shift+O"`, `global_record = "Ctrl+Shift+R"`; shortcuts can also be recorded directly in Settings, which displays platform-specific Ctrl/Option key names.

## Architecture

```text
schim-app ──► schim-pal::platform    System features (capture, OCR, recording, tray, hotkeys, clipboard, translation)
    │           ├─ macos/            ScreenCaptureKit · Vision · VideoToolbox · AppKit · Swift Translation bridge
    │           └─ windows/          GDI · WinRT OCR · Media Foundation · WASAPI · Win32
    ├──────► schim-render            wgpu + vello + parley, GPU compositing and WGSL filters
    ├──────► schim-gif               Streaming palette-quantized GIF encoder
    └──────► schim-core              Document model, geometry, history, shortcuts, i18n, update model
```

`schim-app` reaches the system only through `schim_pal::platform` and `schim_pal::paths`, which keeps the native backends isolated from the rest. `schim-pal`'s `stubs.rs` is only for other unimplemented platforms (such as future Linux), not macOS/Windows. The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (Chinese).

| Branch | Role |
| :--- | :--- |
| `main` | The only trunk, shared by macOS + Windows; all work lands here through PRs |
| `vX.Y.x` | Version maintenance branch, e.g. `v1.0.x`; full SemVer pre-release and stable tags (such as `v1.0.0-alpha.1`, `v1.0.0`) are cut from it |
| `<type>/<platform>/<topic>` | Short-lived work branches, e.g. `feat/mac/menu-bar`, `fix/win/ocr-hang`, `chore/common/release-standards` |

See [docs/BRANCHING.md](docs/BRANCHING.md) (Chinese) for the full branching rules, complete SemVer tag rules and the seven pre-release markers. The release workflow validates `docs/releases/v<VERSION>.md` bilingual notes and passes `--notes-file` when publishing.

## Contributing

```bash
cargo test --workspace
```

On macOS the suite includes Metal GPU offscreen compositing and Vision OCR on-device tests. The regular PR CI `fmt` job runs on `ubuntu-latest`. On the headless Windows CI runner (`windows-latest`), `clippy -D warnings` and unit tests run, but `vision_ocr` and seven offscreen GPU/Metal-only tests are skipped (`overflowing_render_is_redone_with_larger_scratch_buffers`, `export_pipeline_renders_annotations_mosaic_blur_and_cjk_text_to_png`, `composite_reproduces_base_pixels_exactly_for_any_crop_and_layer`, `translation_only_export_respects_crop_scale_and_visibility`, `mosaic_only_touches_its_region_and_matches_between_full_and_cropped_layers`, `expanding_filter_cache_preserves_pixels_at_offset_and_block_edges`, `shapes_macos_modifier_symbols_and_cjk_without_tofu`). WARP DX12 crashes with an access violation on hosted runners without a physical GPU; physical machines can run the full suite. See [docs/WINDOWS_ROADMAP.md](docs/WINDOWS_ROADMAP.md) for the Windows on-device checklist.

Run the static repository standards gate locally with:

```bash
bash scripts/check-standards.sh
```

When you add UI text, put both the Chinese and English strings in the `catalog!` table in [`crates/schim-core/src/i18n.rs`](crates/schim-core/src/i18n.rs). A missing language fails the build; production code must not hard-code Chinese outside `i18n` (legacy exceptions are capped by the standards gate).

## License

[Apache-2.0](LICENSE).
