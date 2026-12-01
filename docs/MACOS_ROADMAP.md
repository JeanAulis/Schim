# Schim — `feat/macOS` 平台分支开发与维护指南

本分支专注 **macOS 原生平台后端与系统集成**，所有平台无关逻辑保留在 `main` 干线的 `schim-core` / `schim-render` / `schim-gif` / `schim-app` 中。

## 分支职责边界

- **专属开发目录**：
  - `crates/schim-pal/src/macos/*`（`capture.rs`, `window.rs`, `ime.rs`, `clipboard.rs`, `hotkey.rs`, `tray.rs`, `ocr.rs`, `recorder.rs`, `permissions.rs`）
  - macOS `.app` Bundle 构建脚本、`Info.plist` / Entitlements 与 DMG 安装包配置
- **禁止在本分支直接耦合**：
  - 禁止在 `schim-app` 中直接引用 `schim_pal::macos::*`；若需新增跨平台接口，先在 `main` 的 `schim-pal` Trait 与 `platform.rs` 中定义并同步。

## 后续 macOS 专项规划

1. **`.app` 打包与权限签名**：生成 `Schim.app`（`LSUIElement = true`、高分屏 Retina manifest、`Screen Recording` TCC 稳定签名、DMG 拖拽安装与公证流水线）。
2. **开机自启动与系统集成**：通过 `ServiceManagement` (`SMAppService.mainApp`) 提供原生“登录时启动”开关与菜单栏图标自适应（浅色/深色主题）。
3. **零拷贝 `IOSurface` / Metal 纹理直通**：优化多 5K 显示器截屏显存峰值，绕过中间 RGBA CPU 拷贝直接绑定 `CVPixelBuffer`/`IOSurface`。
4. **拖放导出**：为贴图添加 `NSDraggingSession` 原生文件拖拽导出（直接把无损合成 PNG 拖入微信/Figma/Finder）。

## 同步与发布规范

本分支只保留 macOS 实现，与 `main` 之间不要整体合并或变基；需要共享的改动逐个挑选：

```sh
git fetch origin
git cherry-pick <commit>
```

发布时将 `feat/macOS` 合入 `release/macOS`，在该分支上打与 `Cargo.toml` 版本一致的 `v<version>` 标签，触发打包与发布流水线。
