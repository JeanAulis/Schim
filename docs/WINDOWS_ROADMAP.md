# Schim — `feat/Windows` 平台分支开发蓝图

本分支专注 **Windows 10 (1903+) / Windows 11 原生平台层 (`crates/schim-pal/src/windows/*`) 实现**。所有纯核心与 UI 逻辑均已通过 `schim_pal::platform` 和 `schim_pal::paths` 解耦并托管于 `main` 分支。

## 当前实现

默认用 `Ctrl+Shift+A` 发起截图，或左键单击托盘图标。选区确认后按 Enter 复制，按 T 贴图。`Ctrl+Shift+U` 解除所有贴图的鼠标穿透。托盘右键菜单可以修改快捷键，已有 `config.toml` 的绑定优先生效。

| 功能 | 实现与状态 |
| --- | --- |
| 单次截图与窗口吸附 | 通过 GDI 按显示器依次抓取，在原缓冲区将 BGRX 转为 RGBA。DWM 窗口边界按显示器裁剪后换算到逻辑坐标。 |
| 贴图与剪贴板 | 支持置顶、透明度和点击穿透。截图写入 `CF_DIBV5`，文本写入 `CF_UNICODETEXT`，已有 PNG 字节可直接写入注册的 PNG 格式。 |
| 快捷键与托盘 | 通过 `RegisterHotKey` 和 `Shell_NotifyIconW` 接入 winit 的消息循环。截图和解除穿透的快捷键支持热重载。 |
| 图标 | `build.rs` 用纯 Rust 把 `assets/icons/Schim.ico` 转成 `.res` 交给链接器，exe 带应用图标，不依赖 `rc.exe`。托盘图标为单色字形，按任务栏深浅色和 DPI 选择白色或黑色版本，切换主题后自动更新。设置窗口的标题栏和任务栏按钮使用应用图标。 |
| 文字标注 | 使用原生 Unicode EDIT 子窗口接收多行文本及系统输入法。 |
| OCR | 待接入 WinRT `Windows.Media.Ocr`。 |
| 录屏 | 待接入 Windows Graphics Capture、Media Foundation、WASAPI 和 GIF 编码。 |

纯托盘状态延迟初始化字体和 GPU。关闭最后一个截图、贴图或设置窗口后释放渲染资源，下次打开窗口时重新初始化。预览与取色共享截图像素，直接复制无标注选区可跳过 GPU 导出。

可在其他系统运行 `cargo check --locked --workspace --all-targets --target x86_64-pc-windows-msvc` 做静态检查。混合 DPI 实屏坐标、输入法、不同应用的粘贴效果和进程工作集仍待 Windows 实机验证。

## 分支同步与合入规范

1. 在 Windows 实机开发时，**仅修改** `crates/schim-pal/src/windows/*`、`crates/schim-pal/Cargo.toml`（`[target.'cfg(target_os = "windows")'.dependencies]`）及 Windows 打包脚本。
2. 定期从 `main` 同步跨平台更新：

```sh
git fetch origin
git rebase origin/main
```

3. 完成阶段验收后通过 Pull Request 将 `feat/Windows` 合入 `main`。
