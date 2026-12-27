<p align="center">
  <img src="assets/icons/AppIcon-1024.png" width="128" alt="Schim">
</p>

<h1 align="center">Schim</h1>

<p align="center">
  截图、贴图、识字、录屏、翻译
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS-2B2A2E?style=flat-square" alt="platform: macOS">
  <img src="https://img.shields.io/badge/platform-Windows-2B2A2E?style=flat-square" alt="platform: Windows">
  <img src="https://img.shields.io/badge/Rust-2024-2B2A2E?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPU-wgpu%20%2B%20vello-2B2A2E?style=flat-square" alt="GPU: wgpu + vello">
  <img src="https://img.shields.io/badge/license-Apache--2.0-2B2A2E?style=flat-square" alt="license: Apache-2.0">
</p>

<p align="center">
  <b>简体中文</b> · <a href="README.en.md">English</a>
</p>

---

*Schim* 在荷兰语里是“影子”。按下快捷键即可框选屏幕区域，进行标注、贴图、识字、识码、翻译或录屏。

项目以 Rust 为主（`schim-core` / `schim-render` / `schim-gif` / `schim-pal` / `schim-app`），GPU 渲染走 `wgpu` + `vello`，文本排版走 `parley`。系统能力通过 `schim-pal` 的原生后端调用：**macOS** 使用 AppKit / `ScreenCaptureKit` / `Vision` / `VideoToolbox`，并含 `Translation` 框架的 Swift/ObjC 桥接；**Windows** 使用 Win32 / GDI / WinRT OCR / Media Foundation / WASAPI。没有 WebView 进程，也不捆绑 FFmpeg 或 OCR 模型。

## 平台支持

| 能力 | macOS | Windows |
| :--- | :--- | :--- |
| 截屏与窗口吸附 | `ScreenCaptureKit` + `CGWindowListCopyWindowInfo` | GDI 按显示器抓取 + DWM 窗口边界换算 |
| 标注、贴图与长截屏 | 同一套 `SchimDocument` 与 GPU 渲染 | 同一套 `SchimDocument` 与 GPU 渲染 |
| 离线 OCR | 系统 `Vision.framework` / Live Text 选词 | 系统 WinRT OCR（缺语言包时引导打开语言设置后重试） |
| 录屏与 GIF | `SCRecordingOutput` + `VideoToolbox` 硬编 MP4，GIF 导出 | GDI 采集 + Media Foundation MP4 + WASAPI 音频 + GIF 导出 |
| 中文输入法 | 原生透明 `NSTextView` 挂件 | 原生 Unicode EDIT 子窗口 |
| 剪贴板/托盘/热键 | AppKit + `NSPasteboard` + 菜单栏 | Win32 剪贴板/托盘/热键 |
| 翻译 | Apple 离线（Swift `Translation` 桥，需 macOS 26+ 与语言包）或 Azure / OpenAI | Azure / OpenAI 云端翻译（Windows 系统离线翻译不可用） |

> macOS 打包最低版本为 **15**（`LSMinimumSystemVersion` 与 `MACOSX_DEPLOYMENT_TARGET=15.0`）；录屏用到的 `SCRecordingOutput` 需要 macOS 15 及以上。Apple 离线翻译需要 macOS 26+ SDK 构建、macOS 26+ 系统以及已下载的源语言/目标语言包，否则请使用 Azure / OpenAI 云端引擎。

## 特性

|  |  |
| :--- | :--- |
| **瞬时截图** | macOS `ScreenCaptureKit` / Windows GDI 全屏抓取，按 Z 序识别窗口并自动吸附；按显示器处理混合 DPI |
| **非破坏性标注** | 矩形、椭圆、直/曲线箭头、平滑画笔、荧光笔、递增序号、GPU 马赛克与 Kawase 模糊、支持中文输入法的文字；全部图元可重选、移动、变形、改色，无限撤销/重做 |
| **无损贴图** | 贴图与截图共享同一个 `SchimDocument`，缩放时矢量标注保持锐利；静置时以 `QOI + LZ4` 压缩原图，按 `E` 再次编辑 |
| **长截屏贴图** | 在长截屏面板点击「钉住」打开只读贴图。滚轮或 `+` / `-` 缩放，`0` 恢复原始像素。拖动浏览，按住 `Shift` 拖动窗口，右键或 `Esc` 关闭。 |
| **离线 OCR** | macOS 调用系统 `Vision.framework`，Windows 调用 WinRT OCR；零额外体积，一键提取全文，或像 Live Text 一样在贴图上框选局部文字复制 |
| **硬件录屏** | macOS 使用 `SCRecordingOutput` + `VideoToolbox`（含系统声音）；Windows 使用 Media Foundation + WASAPI；或流式导出 GIF；悬浮控制条对录屏隐身 |
| **原地翻译与截图翻译** | Apple 离线（macOS 26+ 与语言包）或 Azure / OpenAI，支持原文对照与中英双语界面 |
| **双语界面** | 简体中文 / English，默认跟随系统，可在 `config.toml` 中指定 |

## 快速开始

### macOS

需要 macOS 15+ 和 Rust 稳定版工具链。

```bash
cargo build --release
./target/release/schim-app
```

启动后 Schim 常驻在菜单栏。首次截图或录屏时，macOS 会要求授权：在「系统设置 → 隐私与安全性 → 屏幕录制」中勾选 `schim-app`（从终端启动时则勾选终端）。更新后如权限失效，需要删除旧条目并重新添加。配置文件位于 `~/Library/Application Support/Schim/config.toml`。

macOS 打包/安装 DMG 可通过 `scripts/package-macos.sh` 在本机生成，或由 Release 流水线构建 universal DMG；只做 ad-hoc 测试包与 Apple 公证（notarization）的区别见 [docs/MACOS_ROADMAP.md](docs/MACOS_ROADMAP.md)。

### Windows

需要 Windows 10/11、Rust 稳定版 MSVC 工具链；构建安装包还需要 [Inno Setup 6](https://jrsoftware.org/isinfo.php)（如 `choco install innosetup -y` 或 `winget install JRSoftware.InnoSetup`）。

```powershell
cargo build --release
.\target\release\schim-app.exe
```

启动后 Schim 常驻系统托盘。Windows 没有 macOS 的屏幕录制授权面板；OCR 优先使用系统用户语言，缺少对应 Windows OCR 语言包时会提示打开语言设置安装后重试。配置文件位于 `%APPDATA%\Schim\config.toml`。

Windows 打包脚本可生成 x64 / arm64 安装包（`-setup.exe`）、便携版（`.zip`）与 `SHA256SUMS.txt`：

```powershell
# 同时构建并打包 x64 与 arm64（需已安装对应 Rust target 与 Visual Studio MSVC 组件）
.\scripts\package-windows.ps1 -Arch all

# 仅构建单个架构（x64 或 arm64），输出到 dist/windows/
.\scripts\package-windows.ps1 -Arch x64

# 未安装 Inno Setup 时仅生成便携 .zip 与校验文件
.\scripts\package-windows.ps1 -Arch x64 -SkipInstaller
```

#### Windows 无签名阶段：手动下载与校验

当前 Windows 安装包与便携版**尚未进行代码签名**，因此：

- 下载或首次运行时可能触发 Windows SmartScreen 提示；
- **Windows 不启用应用内自动更新**，请前往 [GitHub Releases](https://github.com/JeanAulis/Schim/releases) 手动下载对应架构的 `Schim-<VERSION>-windows-<x64|arm64>-setup.exe` 安装包或 `.zip` 便携版，并对照同版本 `SHA256SUMS.txt` 校验；
- 校验命令示例：

```powershell
Get-ChildItem .\Schim-*-windows-x64-setup.exe | Get-FileHash -Algorithm SHA256
```

将输出哈希与同版本 `SHA256SUMS.txt` 中同名文件行对照（忽略大小写）。**哈希不一致或缺少 `SHA256SUMS.txt` 时请勿运行**，并在 GitHub Release 页面核对资产；旧裸 `.exe` 包名已废止。代码签名后的 Windows 应用内自动升级属于未来规划，详见 [docs/WINDOWS_ROADMAP.md](docs/WINDOWS_ROADMAP.md)。

### 启动参数

| 参数 | 作用 |
| :--- | :--- |
| `--capture` | 启动后立即进入截图 |
| `--settings` | 打开快捷键设置窗口 |
| `--restart` | Windows 重启交接参数（配合单实例锁使用） |
| `--self-test` | 非交互式全链路自检：GPU、显示器、窗口树、贴图再编辑、OCR、GIF |

## 快捷键

所有快捷键都可以在菜单栏/托盘菜单的「快捷键设置…」中重新录制：点击右侧的按键胶囊，直接按下新的组合键或 `F1`–`F12`。冲突会自动检测，修改即时生效。

- **macOS 示例**：`Cmd+Shift+A`（截图）、`Cmd+Shift+O`（OCR）、`Cmd+Shift+R`（录屏）、`Option+Shift+T`（原地翻译）。
- **Windows 示例**：`Ctrl+Shift+A`（截图）、`Ctrl+Shift+O`（OCR）、`Ctrl+Shift+R`（录屏）、`Alt+Shift+T`（原地翻译）。

### 截图、贴图与倒计时

- **多张贴图**。每次框选后按 `T` 新建一张。普通贴图按 `E` 编辑、`X` 关闭。用菜单「关闭所有贴图」或 `Option/Alt+Shift+X` 一次关闭所有普通贴图与长截屏贴图，包括穿透中的窗口。
- **快捷操作**。选区确定后按 `B` 在画笔与选择间切换。「设置 → 快捷键」可分别录制快速编辑和取消截图。默认 `Esc` 会逐层退出当前操作，换成其他按键可直接关闭选区。录制时可单击中键或双击左、中、右键。相同修饰键下的中键单击与双击只能绑定一种。
- **贴图快捷键**。在「设置 → 快捷键 → 贴图」中找到要执行的操作，点击右侧快捷键录入。比如先点「关闭当前贴图」中键单击旁的 ×，再点「编辑贴图」右侧的鼠标快捷键，双击中键。此时单击中键不会关闭贴图，键盘 `E` 仍能编辑。按 `Esc` 取消录入。
- **识码**。框选一个完整的二维码或条形码，保留周围空白，点击工具栏的识码图标。识别在本机读取选区原图，点「复制内容」复制完整结果。不会自动打开网址。按 `Esc` 收起结果，可重选区域。
- **文字水印**。截图或编辑普通贴图时，选好颜色后点击印章图标，修改预填文字，点击输入框外确认。水印可以移动、再次编辑或撤销，复制与保存包含水印。
- **窗口吸附**。在「设置 → 截图与标注 → 自动吸附窗口」中开启或关闭，默认开启。悬停预选当前屏幕上的窗口，单击或按回车确认，拖动可自由框选。只截取冻结时可见的像素。
- **延时**。「截图与标注」和「录屏与路径」分别提供立即、3、5、10 秒。截图先倒计时再框选，录屏先选区再倒计时。倒计时中再次触发同一操作即可取消。独立 OCR 和翻译仍立即启动。

## 原地翻译

按 `Option + Shift + T`（Windows 为 `Alt + Shift + T`）框选，松手翻译一次。也可以先截图，再点工具栏中的翻译图标。默认翻成简体中文，点击语言控件可选择目标语言。点「显示原文」可切回原图，打开「双语对照」后将指针移到文字块可查看对应原文和译文。复制文字用浮栏按钮，复制图片、保存或钉住则保留当前可见图层。翻译失败时可直接重试。Esc 先收起语言选择或双语对照，再退出独立翻译。

打开「设置 → 翻译」，选择引擎和默认目标语言。用 Tab 或 Shift+Tab 切换字段，按 Cmd/Ctrl+A 全选后可以粘贴替换。「测试翻译」用当前草稿翻译一句示例文字。确认后点底栏「保存」或按 Cmd/Ctrl+S。

- **Apple 离线（macOS）**：默认选项，使用 macOS 26 SDK 或更新版本构建，需要 macOS 26 及以上系统，并已下载源语言和目标语言包；整组选区自动判断一种源语言。**Windows 和较旧系统请切换到云端服务**。
- **Azure Translator**：需要 Region 和 Subscription Key。
- **OpenAI 兼容服务**：需要 Base URL、Model 和 API Key。地址包含服务版本路径，如 `https://api.openai.com/v1` 或 `http://127.0.0.1:11434/v1`。服务须支持 Chat Completions 的 JSON 对象响应模式。本地免鉴权服务可以留空密钥。

OCR 在本机执行。云端模式会向所选服务发送识别出的文字，可能产生费用。密钥存放在 macOS 钥匙串或 Windows 凭据管理器，留空保留现有密钥。非密钥设置保存在 `config.toml` 的 `[translation]` 中。若该区段不存在，启动时会读取旧版 `translation.toml`。翻译结果仅在内存中缓存，截图保存和自动保存仍遵循现有设置。

## 网络代理

「设置 → 网络代理」同时控制云端翻译、软件更新和组件下载。跟随系统时优先使用环境变量，再使用系统静态代理。直连模式会忽略系统代理。自定义模式支持 HTTP、HTTPS、SOCKS5 和 SOCKS5H，后者由代理解析域名。

- 分别填写服务器和端口，可选填用户名、密码及以逗号分隔的绕过域名或 IP。翻译服务的 localhost、127.0.0.1 和 [::1] 地址始终直连。
- 「测试连接」使用当前草稿连接 `api.github.com`。自定义模式测试时忽略绕过列表。点「保存」后应用到新请求。
- 密码按代理地址和用户名存入系统凭据库。留空沿用已保存的密码。要删除密码，请点击「清除凭据」再确认。若代理不再需要认证，请同时清空用户名并保存。

## 配置

配置文件路径：

- **macOS**：`~/Library/Application Support/Schim/config.toml`
- **Windows**：`%APPDATA%\Schim\config.toml`

编辑保存后，在菜单栏/托盘菜单点击「重新加载配置文件」即可生效，语言切换也一样，不需要重启。

```toml
# 界面语言："auto"（跟随系统）、"zh-Hans" 或 "en"
language = "auto"

window_snap = true
capture_delay = 0
record_delay = 0

[shortcuts]
# macOS 示例：Cmd+Shift+A / Cmd+Shift+O / Cmd+Shift+R / Alt+Shift+T
# Windows 示例：Ctrl+Shift+A / Ctrl+Shift+O / Ctrl+Shift+R / Alt+Shift+T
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

Windows 上对应配置示例为 `global_capture = "Ctrl+Shift+A"`、`global_ocr = "Ctrl+Shift+O"`、`global_record = "Ctrl+Shift+R"`；应用也支持在设置窗口直接录制并显示平台对应的 Ctrl/Option 等键名。

## 架构

```text
schim-app ──► schim-pal::platform    系统能力（截屏、OCR、录屏、托盘、热键、剪贴板、翻译）
    │           ├─ macos/            ScreenCaptureKit · Vision · VideoToolbox · AppKit · Swift Translation 桥
    │           └─ windows/          GDI · WinRT OCR · Media Foundation · WASAPI · Win32
    ├──────► schim-render            wgpu + vello + parley，GPU 合成与 WGSL 滤镜
    ├──────► schim-gif               流式调色板量化 GIF 编码
    └──────► schim-core              文档模型、几何、历史栈、快捷键、i18n、更新模型
```

`schim-app` 只通过 `schim_pal::platform` 和 `schim_pal::paths` 调用系统能力，原生实现与上层逻辑互相隔离；`schim-pal` 的 `stubs.rs` 只用于其他尚未实现的平台（如未来的 Linux），不用于 macOS/Windows。详细设计见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

| 分支 | 职责 |
| :--- | :--- |
| `main` | 唯一主干，macOS + Windows 共用，所有开发都通过 PR 合入 |
| `vX.Y.x` | 版本维护分支，例如 `v1.0.x`；预发布与正式版完整 SemVer 标签（如 `v1.0.0-alpha.1`、`v1.0.0`）都从这里出 |
| `<类型>/<平台>/<主题>` | 短期开发分支，例如 `feat/mac/menu-bar`、`fix/win/ocr-hang`、`chore/common/release-standards` |

完整的分支管理、完整 SemVer tag 与预发布白名单规则见 [docs/BRANCHING.md](docs/BRANCHING.md)；发版流水线会校验 `docs/releases/v<VERSION>.md` 双语发布说明并使用 `--notes-file` 发布。

## 参与贡献

```bash
cargo test --workspace
```

macOS 测试包含 Metal GPU 离屏合成和 Vision OCR 实机用例；常规 PR CI 的 `fmt` job 运行在 `ubuntu-latest`；Windows 的无头 CI（`windows-latest`）运行 `clippy -D warnings` 与单测，但会跳过 `vision_ocr` 以及 7 个依赖离屏 GPU/Metal 的用例（`overflowing_render_is_redone_with_larger_scratch_buffers`、`export_pipeline_renders_annotations_mosaic_blur_and_cjk_text_to_png`、`composite_reproduces_base_pixels_exactly_for_any_crop_and_layer`、`translation_only_export_respects_crop_scale_and_visibility`、`mosaic_only_touches_its_region_and_matches_between_full_and_cropped_layers`、`expanding_filter_cache_preserves_pixels_at_offset_and_block_edges`、`shapes_macos_modifier_symbols_and_cjk_without_tofu`）。WARP DX12 在无物理 GPU 的托管 runner 上会触发访问冲突，真实设备可运行完整用例；Windows 真机验收清单见 [docs/WINDOWS_ROADMAP.md](docs/WINDOWS_ROADMAP.md)。

仓库静态规范门禁可在本地运行：

```bash
bash scripts/check-standards.sh
```

新增界面文案时，请在 [`crates/schim-core/src/i18n.rs`](crates/schim-core/src/i18n.rs) 的 `catalog!` 表中同时写入中文和英文。漏写任何一种语言都会编译失败；生产代码禁止在 `i18n` 之外硬编码中文（存量白名单由门禁严格限制）。

## 许可证

[Apache-2.0](LICENSE)。
