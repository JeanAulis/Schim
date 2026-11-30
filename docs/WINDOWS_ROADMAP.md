# Schim — `feat/Windows` 平台分支开发蓝图

本分支专注 **Windows 10 (1903+) / Windows 11 原生平台层 (`crates/schim-pal/src/windows/*`) 实现**。所有纯核心与 UI 逻辑均已通过 `schim_pal::platform` 和 `schim_pal::paths` 解耦并托管于 `main` 分支。

## 已有骨架映射（可直接填充 `windows` crate 实现）

`crates/schim-pal/src/windows/mod.rs` 已就位以下与 macOS 等价的契约类型：

| 模块契约 | Windows 原生 API 实现方案（`windows` crate） |
| :--- | :--- |
| `WindowsScreenCapturer` | `EnumDisplayMonitors` + `GetDpiForMonitor` 混杂 DPI 拓扑；`Windows.Graphics.Capture` / `DXGI Desktop Duplication` 截屏；`EnumWindows` + `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 精确窗口吸附 |
| `configure_capture_overlay_window` / `place_and_configure_pin_window` | `PerMonitorV2` DPI Manifest + `WM_DPICHANGED` 处理；`SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` 录屏隐身；`WS_EX_LAYERED \| WS_EX_TRANSPARENT` 贴图鼠标点击穿透；`DwmSetWindowAttribute` 圆角与阴影控制 |
| `WindowsClipboard` | `OpenClipboard` / `EmptyClipboard` / `SetClipboardData`（`CF_UNICODETEXT` 文本 + 注册 `"PNG"` 与 `CF_DIBV5` 无损图像） |
| `WindowsOcrProvider` | WinRT `Windows.Media.Ocr.OcrEngine` 离线识别（返回与 macOS `Vision` 一致的左上原点 `OcrDocument` 四边形热区） |
| `WindowsMediaRecorder` | `Windows.Graphics.Capture` + `Media Foundation`（NVENC/QuickSync/VCE H.264 硬件编码 MP4）+ `WASAPI` 系统声卡环回内录，并复用公共 `schim-gif` 流式调色板量化 GIF |
| `WindowsGlobalHotkeys` | Win32 `RegisterHotKey` / `UnregisterHotKey` + 隐藏消息窗口循环，支持 `config.toml` 与 GUI 设置面板无重启热重载 |
| `WindowsStatusBar` | Win32 `Shell_NotifyIconW` 系统托盘图标与动态快捷键菜单同步 |
| `WindowsImeSession` | 透明无边框 Win32 `RICHEDIT50W` 临时输入挂件 + `ImmSetCompositionWindow`，保障中文拼音/五笔候选框精准跟随 |

## 分支同步与合入规范

1. 在 Windows 实机开发时，**仅修改** `crates/schim-pal/src/windows/*`、`crates/schim-pal/Cargo.toml`（`[target.'cfg(target_os = "windows")'.dependencies]`）及 Windows 打包脚本。
2. 定期从 `main` 同步跨平台更新：

```sh
git fetch origin
git rebase origin/main
```

3. 完成阶段验收后通过 Pull Request 将 `feat/Windows` 合入 `main`。
