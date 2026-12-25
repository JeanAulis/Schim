<p align="center">
  <img src="assets/icons/AppIcon-1024.png" width="128" alt="Schim">
</p>

<h1 align="center">Schim</h1>

<p align="center">
  截图、贴图、识字、录屏
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS-2B2A2E?style=flat-square" alt="platform: macOS">
  <img src="https://img.shields.io/badge/Rust-2024-2B2A2E?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPU-wgpu%20%2B%20vello-2B2A2E?style=flat-square" alt="GPU: wgpu + vello">
  <img src="https://img.shields.io/badge/license-Apache--2.0-2B2A2E?style=flat-square" alt="license: Apache-2.0">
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
| **长截屏贴图** | 在长截屏面板点击「钉住」打开只读贴图。滚轮或 `+` / `-` 缩放，`0` 恢复原始像素。拖动浏览，按住 `Shift` 拖动窗口，右键或 `Esc` 关闭。 |
| **离线 OCR** | 调用系统 `Vision.framework`，零额外体积；一键提取全文，或像 Live Text 一样在贴图上框选局部文字复制 |
| **硬件录屏** | `SCRecordingOutput` + `VideoToolbox` 硬件编码 H.264 MP4（含系统声音），或流式导出 GIF；悬浮控制条对录屏隐身 |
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
>
> 更新后需要删除掉应用重新添加

### Windows 构建与打包

在 Windows 上安装 Rust 稳定版工具链（MSVC）与 [Inno Setup 6](https://jrsoftware.org/isinfo.php)（如 `choco install innosetup -y` 或 `winget install JRSoftware.InnoSetup`）后，可使用打包脚本构建 x64 / arm64 安装包（`.exe`）、便携版（`.zip`）与 `SHA256SUMS.txt`：

```powershell
# 同时构建并打包 x64 与 arm64（需已安装对应 Rust target 与 Visual Studio MSVC 组件）
.\scripts\package-windows.ps1 -Arch all

# 仅构建单个架构（x64 或 arm64），输出到 dist/windows/
.\scripts\package-windows.ps1 -Arch x64

# 未安装 Inno Setup 时仅生成便携 .zip 与校验文件
.\scripts\package-windows.ps1 -Arch x64 -SkipInstaller
```

## 快捷键

所有快捷键都可以在菜单栏「快捷键设置…」中重新录制：点击右侧的按键胶囊，直接按下新的组合键或 `F1`–`F12`。冲突会自动检测，修改即时生效。

## 原地翻译

按 `Option + Shift + T`（Windows 为 `Alt + Shift + T`）框选，松手翻译一次。也可以先截图，再点工具栏中的翻译图标。默认翻成简体中文，点击语言代码可选择其他目标语言。点「显示原文」可切回原图，打开「双语对照」后将指针移到文字块可查看对应原文和译文。复制文字用浮栏按钮，复制图片、保存或钉住则保留当前可见图层。独立翻译按 Esc 退出。

在设置的「翻译 / Translation」中点击引擎切换，编辑字段后点击「保存翻译设置」。粘贴会替换整个字段。

- Apple 离线为默认选项。使用 macOS 26 SDK 或更新版本构建，在 macOS 26 及以上系统使用已下载的源语言和目标语言包。整组选区自动判断一种源语言。Windows 和较旧系统请切换到云端服务。
- Azure Translator 需要 Region 和 Subscription Key。
- OpenAI 兼容服务需要 Base URL、Model 和 API Key。地址包含服务版本路径，如 `https://api.openai.com/v1` 或 `http://127.0.0.1:11434/v1`。服务须支持 Chat Completions 的 JSON 对象响应模式。本地免鉴权服务可填自定的非空占位值。

OCR 在本机执行。云端模式会向所选服务发送识别出的文字，可能产生费用。密钥存放在 macOS 钥匙串或 Windows 凭据管理器，留空保留现有密钥。非密钥设置保存在配置目录的 `translation.toml`。翻译结果仅在内存中缓存，截图保存和自动保存仍遵循现有设置。网络请求使用系统 curl，遵循通用设置中的全局代理策略。尚未配置全局代理时，旧版翻译的合法自定义代理会迁移为全局代理。回环地址直连。

## 配置

配置文件位于 `~/Library/Application Support/Schim/config.toml`。编辑保存后，在菜单栏点击「重新加载配置文件」即可生效，语言切换也一样，不需要重启。

```toml
# 界面语言："auto"（跟随系统）、"zh-Hans" 或 "en"
language = "auto"

[shortcuts]
global_capture = "Cmd+Shift+A"
global_ocr = "Cmd+Shift+O"
global_translate = "Alt+Shift+T"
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
    │           └─ macos/            ScreenCaptureKit · Vision · VideoToolbox · AppKit
    ├──────► schim-render            wgpu + vello + parley，GPU 合成与 WGSL 滤镜
    ├──────► schim-gif               流式调色板量化 GIF 编码
    └──────► schim-core              文档模型、几何、历史栈、快捷键、i18n
```

`schim-app` 只通过 `schim_pal::platform` 和 `schim_pal::paths` 调用系统能力，原生实现与上层逻辑互相隔离。详细设计见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

| 分支 | 职责 |
| :--- | :--- |
| `main` | 唯一主干，所有开发都通过 PR 合入 |
| `vX.Y.x` | 版本发布分支，`-pre` 预发布和正式版标签都打在这里 |
| `<类型>/<平台>/<主题>` | 短期开发分支，例如 `feat/mac/menu-bar` |

完整的分支管理规范见 [docs/BRANCHING.md](docs/BRANCHING.md)。

## 参与贡献

```bash
cargo test --workspace
```

测试包含 Metal GPU 离屏合成和 Vision OCR 的实机用例，需要在 macOS 上运行。

新增界面文案时，请在 [`crates/schim-core/src/i18n.rs`](crates/schim-core/src/i18n.rs) 的 `catalog!` 表中同时写入中文和英文。漏写任何一种语言都会编译失败。

## 许可证

[Apache-2.0](LICENSE)。
