# Windows 平台实现、发布与验收状态

> **状态说明**：Windows 与 macOS 现为同一 `main` 上的双 Tier 1 平台（开发分支使用 `feat/win/*`、`fix/win/*` 等，见 [BRANCHING.md](BRANCHING.md)）。**Windows 真机安装与运行的完整验收尚未完成**；本文档中的实现状态来自源码与双端 CI/交叉检查，不构成真机实测结论。

## 历史阶段（已废止的旧约定）

- 早期的 `feat/windows/v0.6.0` 独立移植分支、`v0.6.0-rc.4` 预发布，以及“本次预发布仅提供 macOS 安装包 / Windows 暂停或冻结维护”的说法，均只代表**历史阶段**，不再适用于当前 `main`。
- 旧版以裸 `.exe` 作为 Windows 发布包、依赖应用内自动替换/自动升级验收的方案已废止；当前发布物与更新方式见下文。代码签名后的 Windows 应用内自动升级仅列为**未来规划**。

## 当前实现（`main`）

默认用 `Ctrl+Shift+A` 发起截图，或使用托盘菜单。选区确认后按 Enter 复制，按 T 贴图。`Ctrl+Shift+U` 解除所有贴图的鼠标穿透。`Alt+Shift+X` 关闭全部普通和长截图贴图。托盘右键菜单可以修改快捷键，已有 `config.toml` 的绑定优先生效。

| 功能 | 实现与状态 |
| --- | --- |
| 单次截图与窗口吸附 | 通过 GDI 按显示器依次抓取，在原缓冲区将 BGRX 转为 RGBA。DWM 窗口边界按显示器裁剪后换算到逻辑坐标。 |
| 贴图与剪贴板 | 支持置顶、透明度和点击穿透。截图写入 `CF_DIBV5`，文本写入 `CF_UNICODETEXT`，已有 PNG 字节可直接写入注册的 PNG 格式。 |
| 快捷键与托盘 | 通过 `RegisterHotKey` 和 `Shell_NotifyIconW` 接入 winit 的消息循环。截图、OCR、翻译、录制与解除穿透等快捷键支持热重载。 |
| 图标 | `build.rs` 用纯 Rust 把 `assets/icons/Schim.ico` 转成 `.res` 交给链接器，exe 带应用图标，不依赖 `rc.exe`。托盘图标为单色字形，按任务栏深浅色和 DPI 选择白色或黑色版本，切换主题后自动更新。设置窗口的标题栏和任务栏按钮使用应用图标。 |
| 文字标注 | 使用原生 Unicode EDIT 子窗口接收多行文本及系统输入法。 |
| 截图与长截图 | 指针屏优先预览、光标合成、冻结层、区域抓取、滚动边框与共享拼接。 |
| OCR | 截图和贴图使用 WinRT OCR。缺语言包时询问是否打开 Windows 语言设置，安装后重试。 |
| 录屏与文件复制 | GDI 区域采集、Media Foundation MP4、WASAPI 音频、GIF、暂停恢复、录制边框和完成 HUD，文件通过 CF_HDROP 复制。 |
| 桌面 | OCR、录制和翻译快捷键，托盘操作与状态联动、单实例、文件与目录对话框、提示、浏览器、本地语言时间及双击间隔。 |
| 应用组件 | 探测本地文件，缺失时由用户选择下载、打开设置或稍后处理。共享 HTTPS 下载器写入临时目录，估算大小仅用于进度，SHA-256 通过后替换。取消或失败保留旧文件。当前 `ComponentRegistry::builtin` 为空，不分发额外组件。 |
| 更新 | 无签名阶段固定走**手动下载与校验**：`windows_update` 按版本精确匹配 `Schim-<VERSION>-windows-<x64|arm64>-setup.exe`、`.zip` 与 `SHA256SUMS.txt`，生成 `ManualDownload`；设置页只展示 `OpenReleasePage`（不展示 `InstallUpdate`）和未签名/校验指引；`can_auto_install` 在 `main` 与 `run_install` 首行共同阻断自动覆盖。**不启用应用内自动更新或自动替换/重启**；PAL 中的 Windows 签名校验、替换与回滚代码保留用于未来签名版本，不作为当前发布入口。 |

## 限制与发布要求

- GDI 采集依赖系统显示亲和性排除浮层，旧系统及受保护内容的表现可能不同。Windows 无 macOS 屏幕授权面板，权限查询默认允许，打开该面板为空操作。未移植 macOS 专属堆回收、内存统计与 Vision 子进程。
- 当前 Release 产物包含：
  - `Schim-<VERSION>-windows-x64-setup.exe` / `Schim-<VERSION>-windows-arm64-setup.exe`（Inno Setup 安装包）
  - `Schim-<VERSION>-windows-x64.zip` / `Schim-<VERSION>-windows-arm64.zip`（便携版）
  - 与 macOS DMG 合并生成的统一 `SHA256SUMS.txt`
- 当前安装包与便携版**未进行代码签名**，下载或首次运行可能触发 Windows SmartScreen 提示。用户需手动前往 GitHub Release 下载对应架构资产，并使用 PowerShell 校验：

```powershell
Get-ChildItem .\Schim-*-windows-x64-setup.exe | Get-FileHash -Algorithm SHA256
```

将输出哈希与同版本 `SHA256SUMS.txt` 同名文件行对照（忽略大小写）。**哈希不符或缺少清单时请勿运行**，请回 GitHub Release 核对资产。旧裸 `.exe` 包名不再发布。
- **未来规划（尚未实现/未验证）**：完成 Windows 代码签名后，再启用并验证带签名校验、替换失败回滚与 `--restart` 重开的应用内自动升级；在此之前不将自动升级纳入验收或宣称已完成。
- 验证安装目录可写、系统 `curl.exe` 与 PowerShell 可用。系统 OCR 语言由 Windows 管理，不纳入应用组件。

## Windows 真机验收清单（待执行）

> 以下清单**尚未在真实 Windows 设备上完成**，不得在发布说明或文档中宣称已完成真机实测。

1. MSVC 链接、图标、单实例、Explorer 重启、主题和热键冲突，检查文件对话框、中文输入法、贴图穿透、GPU 冷启动与空闲释放。
2. 双屏负坐标和混合 DPI 下核对指针、窗口吸附、滚动接缝、边框排除和持续滚动内存。
3. 缺包引导、中英文识别与位置映射。用测试组件检查用户选择、断网、取消、校验失败和重试。
4. 检查音频设备拒绝访问、系统音与麦克风同步、暂停恢复、停止清理、视频播放、GIF、HUD 排除及资源管理器粘贴。
5. 手动更新流程：下载 `-setup.exe` 与 `.zip`，按同版本 `SHA256SUMS.txt` 校验；验证哈希不符/清单缺失时拦截提示、SmartScreen 提示及手动安装结果。代码签名与自动升级相关项仅在未来签名阶段另行验收。

## 集成与 CI 验证

- 常规 PR CI（[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)）运行 `fmt`（`ubuntu-latest`）、`clippy + test (macOS)`、`clippy + test (Windows x64)`，并在 `ubuntu-latest` 运行 `standards` 静态门禁；**常规 PR CI 不执行 Windows 打包**。
- Windows x64 CI 仅运行 `clippy -D warnings` 与测试；无头 runner 上跳过 `vision_ocr` 以及 7 个依赖离屏 GPU/Metal 的用例（WARP DX12 访问冲突），其余 CPU/Windows PAL 用例运行。
- Release 流水线（[`.github/workflows/release.yml`](../.github/workflows/release.yml)）构建 macOS universal DMG 与 Windows x64/arm64 `-setup.exe`/`.zip`，并校验双语文档与统一 `SHA256SUMS.txt`；**Windows x64 与 arm64 双架构打包均在 `release.yml` 中完成**，不属于常规 PR CI 覆盖范围。
- 上述 CI/交叉检查**不等同于 Windows 真机实测**；真机安装、更新与回滚仍需按上方清单执行。

## Windows 设置与 OCR 语言

设置页隐藏 Dock 和 Vision 精度选项，WinRT 不提供同等精度开关。默认优先使用系统用户语言，失败时尝试首个已安装的 OCR 语言。调用方明确指定语言列表时只按列表顺序尝试，全部不可用或系统无识别语言时提示打开 Windows 语言设置。单次识别使用一个引擎。

## 历史评审与待验收记录（rc.4 阶段）

以下条目为 `v0.6.0-rc.4` 历史阶段记录，其中关于“仅提供 macOS 安装包 / 旧更新替换流程”的表述已被当前双端维护与手动更新策略取代；保留供追踪，不视为当前真机验证结论：

- 录屏边框创建失败时报告系统错误并销毁已建窗口。旧版 Windows 和远程桌面上若无法排除边框或 HUD，记录警告并继续，需确认浮层是否入镜。
- 更新和回滚 PAL 代码带 `--restart`；当前无签名阶段不调用自动替换入口。未来签名阶段需用含空格和特殊字符的路径验证锁释放重试、签名拒绝、只读目录与替换失败回滚，并确认换证/未签名时提示手动安装且保留旧程序。
- 默认音源初始化失败时停止启动并提示检查设备、权限或关闭对应音源重试，以免丢失用户要求的音轨。需验证两类设备拒绝访问以及高 DPI 下 HALFTONE 缩放后的 GIF 文字。
- 从进程路径提取不含扩展名的应用名。检查跨屏窗口和受保护进程，查询失败时仍保留窗口，应用名留空。
