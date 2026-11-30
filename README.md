<p align="center">
  <img src="assets/icons/AppIcon-1024.png" width="128" alt="Schim">
</p>

<h1 align="center">Schim</h1>

<p align="center">
  截图、贴图、识字、录屏，一个 7 MB 的纯 Rust 二进制。
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS-2B2A2E?style=flat-square" alt="platform: macOS">
  <img src="https://img.shields.io/badge/Rust-2024-2B2A2E?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPU-wgpu%20%2B%20vello-2B2A2E?style=flat-square" alt="GPU: wgpu + vello">
  <img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-2B2A2E?style=flat-square" alt="license: MIT / Apache-2.0">
</p>

<p align="center">
  <b>简体中文</b> · <a href="README.en.md">English</a>
</p>

---

*Schim* 在荷兰语里是“影子”。按下快捷键，屏幕在一帧之内定格；框出来的那一块，可以标注、贴在桌面上、提取文字，或者直接录下来。

全部由 Rust 写成，GPU 渲染走 `wgpu`（Metal）+ `vello`，系统能力直接调用原生框架。没有 WebView 进程，也不捆绑 FFmpeg 或 OCR 模型。

## 特性

|  |  |
| :--- | :--- |
| **瞬时截图** | `ScreenCaptureKit` 截屏，配合 `CGWindowListCopyWindowInfo` 按 Z 序识别窗口并自动吸附；全局单例 GPU 上下文，按下即冻结 |
| **非破坏性标注** | 矩形、椭圆、直/曲线箭头、平滑画笔、荧光笔、递增序号、GPU 马赛克与 Kawase 模糊、支持中文输入法的文字；全部图元可重选、移动、变形、改色，无限撤销/重做 |
| **无损贴图** | 贴图与截图共享同一个 `SchimDocument`，缩放时矢量标注保持锐利；静置时以 `QOI + LZ4` 压缩原图（约省 70% 内存），按 `E` 可在 2 ms 内回到编辑态 |
| **离线 OCR** | 调用系统 `Vision.framework`，零额外体积；一键提取全文，或像 Live Text 一样在贴图上框选局部文字复制 |
| **硬件录屏** | `SCRecordingOutput` + `VideoToolbox` 硬件编码 H.264 MP4（含系统声音），或流式导出 GIF；悬浮控制条对录屏隐身 |
| **轻量** | Thin-LTO Release 单二进制约 **7 MB** |
| **双语界面** | 简体中文 / English，默认跟随系统，可在 `config.toml` 中指定 |

## 快速开始

需要 macOS 和 Rust 稳定版工具链。录屏用到的 `SCRecordingOutput` 需要 macOS 15 及以上。

```bash
cargo build --release
```

```bash
./target/release/schim-app
```

启动后 Schim 常驻在菜单栏。也可以加参数直接进入某个功能：

| 参数 | 作用 |
| :--- | :--- |
| `--capture` | 启动后立即进入截图 |
| `--settings` | 打开快捷键设置窗口 |
| `--self-test` | 非交互式全链路自检：GPU、显示器、窗口树、贴图再编辑、Vision OCR、GIF |

> [!NOTE]
> 首次截图或录屏时，macOS 会要求授权：在「系统设置 → 隐私与安全性 → 屏幕录制」中勾选 `schim-app`（从终端启动时则勾选终端）。

## 快捷键

所有快捷键都可以在菜单栏「快捷键设置…」中重新录制：点击右侧的按键胶囊，直接按下新的组合键或 `F1`–`F12`。冲突会自动检测，修改即时生效。

| 场景 | 快捷键 | 功能 |
| :--- | :--- | :--- |
| 全局 | `⇧⌘A` | 区域截图 / 窗口吸附 |
| 全局 | `⇧⌘O` | 选区 OCR 并复制 |
| 全局 | `⇧⌘R` | 开始 / 停止区域录屏 |
| 全局 | `⇧⌘U` | 解除所有贴图的鼠标穿透 |
| 截图编辑 | `↩` / `⌘C` / 双击选区 | 以 1:1 Retina 分辨率复制到剪贴板 |
| 截图编辑 | `⌘S` | 保存 PNG 到 `~/Pictures/Schim/` |
| 截图编辑 | `T` / `O` | 转为贴图 / 进入实况识字 |
| 取色器 | `C` / `⇧` | 复制色值 / 切换 `HEX · RGB · HSL · OKLCH` |
| 贴图 | 滚轮 / `⌥` + 滚轮 | 缩放 / 调节透明度 |
| 贴图 | `E` / `Space` / 双击 | 进入二次编辑 |
| 贴图 | `O` / `P` / `S` | 识字 / 鼠标穿透 / 切换阴影 |
| 编辑通用 | `⌘Z` / `⇧⌘Z` / `⌫` | 撤销 / 重做 / 删除选中标注 |

## 配置

配置文件位于 `~/Library/Application Support/Schim/config.toml`。编辑保存后，在菜单栏点击「重新加载配置文件」即可生效，语言切换也一样，不需要重启。

```toml
# 界面语言："auto"（跟随系统）、"zh-Hans" 或 "en"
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

## 架构

```text
schim-app ──► schim-pal::platform    系统能力（截屏、OCR、录屏、托盘、热键）
    │           ├─ macos/            ScreenCaptureKit · Vision · VideoToolbox · AppKit
    │           └─ windows/          WGC · Windows.Media.Ocr · Media Foundation（规划中）
    ├──────► schim-render            wgpu + vello + parley，GPU 合成与 WGSL 滤镜
    ├──────► schim-gif               流式调色板量化 GIF 编码
    └──────► schim-core              文档模型、几何、历史栈、快捷键、i18n
```

`schim-app` 只通过 `schim_pal::platform` 和 `schim_pal::paths` 调用系统能力，各平台实现互相隔离。详细设计见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

| 分支 | 职责 |
| :--- | :--- |
| `main` | 跨平台公共主干与已合入的稳定版本 |
| `feat/macOS` | macOS 原生增强，`.app` 与 DMG 打包 |
| `feat/Windows` | Windows 10/11 原生接入 |

## 参与贡献

```bash
cargo test --workspace
```

测试包含 Metal GPU 离屏合成和 Vision OCR 的实机用例，需要在 macOS 上运行。

新增界面文案时，请在 [`crates/schim-core/src/i18n.rs`](crates/schim-core/src/i18n.rs) 的 `catalog!` 表中同时写入中文和英文。漏写任何一种语言都会编译失败。

## 许可证

MIT 或 Apache-2.0，任选其一。
