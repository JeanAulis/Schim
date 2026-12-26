# Schim — macOS 平台开发与维护指南

macOS 原生平台后端与系统集成的开发规划。macOS 与 Windows 同为 `main` 上的 Tier 1 平台（见 [BRANCHING.md](BRANCHING.md)），平台无关逻辑放在 `schim-core` / `schim-render` / `schim-gif` / `schim-app` 中。

## 分支职责边界

- **专属开发目录**：
  - `crates/schim-pal/src/macos/*`（`capture.rs`, `window.rs`, `ime.rs`, `clipboard.rs`, `hotkey.rs`, `tray.rs`, `ocr.rs`, `recorder.rs`, `permissions.rs`, `updater.rs`, `components.rs`, `translation.rs`）
  - Swift/ObjC 桥接文件 `crates/schim-pal/src/macos/Translation.swift` 与 `crates/schim-pal/build.rs` 中的 `swiftc` / `xcrun ar` 编译逻辑
  - macOS `.app` Bundle 打包脚本 `scripts/package-macos.sh`、`Info.plist` / DMG 与 Release 签名打包步骤
- **禁止直接耦合**：
  - 禁止在 `schim-app` 中直接引用 `schim_pal::macos::*`（包括 `schim_pal::{macos}` 分组导入）、`/usr/bin/pbpaste`、`osascript`、`libc` / `std::os` / `winit::platform` 等新增跨层调用；若需新增跨平台接口，先在 `schim-pal` 的 Trait 与 `platform.rs` 中定义并同步 macOS/Windows 两端。存量 macOS 专属调用（如 `large_alloc.rs`、`ocr_worker.rs`、`main.rs` macOS 扩展、`scroll_pin.rs` 扩展）由 `scripts/check-standards.sh` 按精确文件/模式/次数白名单严格限制。

## 已实现能力与现状

- **核心系统集成**：`ScreenCaptureKit` 截屏/录屏、`Vision` OCR（含 Live Text 实况选词）、`VideoToolbox` H.264 硬编、`SCRecordingOutput` 内录与 `SCStream` 麦克风输出（非 `AVAudioEngine` 混流）、AppKit 透明 `NSPanel` / `NSTextView` IME / `NSPasteboard` 剪贴板（进程内互斥与 autoreleasepool 保护）/ 菜单栏托盘 / 全局热键。
- **Translation Swift 桥接**：`crates/schim-pal/src/macos/Translation.swift` 与 `translation.rs` 通过 `#available(macOS 26, *)` 调用系统 Translation 框架；`crates/schim-pal/build.rs` 探测 macOS SDK 26+，用 `swiftc` 编译并 `xcrun ar rcs` 生成静态库，`rustc-cfg=apple_translate` 控制启用；产物通过弱链接（`-Wl,-weak_framework,Translation`、`rpath=/usr/lib/swift`）接入，绝不强链接。SDK 不足时回退为 `LocalTranslationError::Unavailable`；系统离线翻译需要 macOS 26+ 与已下载语言包，或切换 Azure / OpenAI 云端。
- **本地/流水线打包（已实现）**：
  - `scripts/package-macos.sh` 生成 `Schim.app`（`LSUIElement = true`、Retina 高分屏声明、TCC 用途说明、`LSMinimumSystemVersion = 15.0`）、拖拽安装用 DMG 与 `SHA256SUMS.txt`；无签名身份时进行 ad-hoc 签名（测试用途），提供签名身份时可用 Developer ID 证书签名并 `codesign --verify --strict`。
  - Release 流水线（`.github/workflows/release.yml`）在 macOS 15 runner 上构建 `aarch64-apple-darwin` + `x86_64-apple-darwin` 并 `lipo` 成 universal 二进制，按触发方式产出 ad-hoc 或证书签名的 universal DMG；发布前校验双语 Release Notes 并附带统一 `SHA256SUMS.txt`。
- **Apple 公证（尚未实现，规划项）**：当前流水线只做到 Developer ID/证书签名，不含 Apple 公证（notarization）、stapling 与 Gatekeeper 分发验证；需要 Apple Developer 账号与公证凭据后作为后续工作接入。

## 后续 macOS 专项规划

1. **Apple 公证与分发硬化**：在现有签名打包基础上增加 `notarytool` 提交、stapling 与 Gatekeeper 校验，并明确本地 ad-hoc 测试包与正式公证包的区别。
2. **开机自启动与系统集成**：通过 `ServiceManagement` (`SMAppService.mainApp`) 提供原生“登录时启动”开关与菜单栏图标自适应（浅色/深色主题）。
3. **零拷贝 `IOSurface` / Metal 纹理直通**：优化多 5K 显示器截屏显存峰值，绕过中间 RGBA CPU 拷贝直接绑定 `CVPixelBuffer`/`IOSurface`。
4. **拖放导出（规划中，尚未实现）**：为贴图添加 `NSDraggingSession` 原生文件拖拽导出（直接把无损合成 PNG 拖入微信/Figma/Finder）。

## 同步与发布规范

macOS 与 Windows 共用同一套分支、完整 SemVer `tag == v$VERSION`、七类预发布白名单（`dev` / `nightly` / `canary` / `alpha` / `beta` / `rc` / `preview`）、版本号 + `Cargo.lock` 同步提交与双端 CI 验收规范，统一见 [BRANCHING.md](BRANCHING.md)。每次预发布/正式/补丁发布前先在版本维护分支提交同步版本，转正式必须另提交去后缀复验，严禁同提交换 tag；发布说明与产物契约见该规范 §3。
