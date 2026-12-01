# Schim — macOS 平台开发与维护指南

macOS 原生平台后端与系统集成的开发规划。macOS 代码和公共代码都在 `main` 上开发（见 [BRANCHING.md](BRANCHING.md)），平台无关逻辑放在 `schim-core` / `schim-render` / `schim-gif` / `schim-app` 中。

## 分支职责边界

- **专属开发目录**：
  - `crates/schim-pal/src/macos/*`（`capture.rs`, `window.rs`, `ime.rs`, `clipboard.rs`, `hotkey.rs`, `tray.rs`, `ocr.rs`, `recorder.rs`, `permissions.rs`）
  - macOS `.app` Bundle 构建脚本、`Info.plist` / Entitlements 与 DMG 安装包配置
- **禁止直接耦合**：
  - 禁止在 `schim-app` 中直接引用 `schim_pal::macos::*`；若需新增跨平台接口，先在 `schim-pal` 的 Trait 与 `platform.rs` 中定义并同步。

## 后续 macOS 专项规划

1. **`.app` 打包与权限签名**：生成 `Schim.app`（`LSUIElement = true`、高分屏 Retina manifest、`Screen Recording` TCC 稳定签名、DMG 拖拽安装与公证流水线）。
2. **开机自启动与系统集成**：通过 `ServiceManagement` (`SMAppService.mainApp`) 提供原生“登录时启动”开关与菜单栏图标自适应（浅色/深色主题）。
3. **零拷贝 `IOSurface` / Metal 纹理直通**：优化多 5K 显示器截屏显存峰值，绕过中间 RGBA CPU 拷贝直接绑定 `CVPixelBuffer`/`IOSurface`。
4. **拖放导出**：为贴图添加 `NSDraggingSession` 原生文件拖拽导出（直接把无损合成 PNG 拖入微信/Figma/Finder）。

## 同步与发布规范

见 [BRANCHING.md](BRANCHING.md)。
