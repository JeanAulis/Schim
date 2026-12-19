# Windows 平台集成与验收 · v0.6.0-rc.4

`feat/windows/v0.6.0` 基于 `origin/main` 的 `ff973cb`，移植自 `87de2da`，共同基线为 `381327f`。以下状态按源码和交叉检查判定，尚未进行 Windows 实机测试。

## 当前实现

默认用 `Ctrl+Shift+A` 发起截图，或使用托盘菜单。选区确认后按 Enter 复制，按 T 贴图。`Ctrl+Shift+U` 解除所有贴图的鼠标穿透。托盘右键菜单可以修改快捷键，已有 `config.toml` 的绑定优先生效。

| 功能 | 实现与状态 |
| --- | --- |
| 单次截图与窗口吸附 | 通过 GDI 按显示器依次抓取，在原缓冲区将 BGRX 转为 RGBA。DWM 窗口边界按显示器裁剪后换算到逻辑坐标。 |
| 贴图与剪贴板 | 支持置顶、透明度和点击穿透。截图写入 `CF_DIBV5`，文本写入 `CF_UNICODETEXT`，已有 PNG 字节可直接写入注册的 PNG 格式。 |
| 快捷键与托盘 | 通过 `RegisterHotKey` 和 `Shell_NotifyIconW` 接入 winit 的消息循环。截图和解除穿透的快捷键支持热重载。 |
| 图标 | `build.rs` 用纯 Rust 把 `assets/icons/Schim.ico` 转成 `.res` 交给链接器，exe 带应用图标，不依赖 `rc.exe`。托盘图标为单色字形，按任务栏深浅色和 DPI 选择白色或黑色版本，切换主题后自动更新。设置窗口的标题栏和任务栏按钮使用应用图标。 |
| 文字标注 | 使用原生 Unicode EDIT 子窗口接收多行文本及系统输入法。 |
| 截图与长截图 | 指针屏优先预览、光标合成、冻结层、区域抓取、滚动边框与共享拼接。 |
| OCR | 截图和贴图使用 WinRT OCR。缺语言包时询问是否打开 Windows 语言设置，安装后重试。 |
| 录屏与文件复制 | GDI 区域采集、Media Foundation MP4、WASAPI 音频、GIF、暂停恢复、录制边框和完成 HUD，文件通过 CF_HDROP 复制。 |
| 桌面 | OCR、录制和光标快捷键，托盘操作与状态联动、单实例、文件与目录对话框、提示、浏览器、本地语言时间及双击间隔。 |
| 应用组件 | 探测本地文件，缺失时由用户选择下载、打开设置或稍后处理。共享 HTTPS 下载器写入临时目录，估算大小仅用于进度，SHA-256 通过后替换。取消或失败保留旧文件。当前 ComponentRegistry::builtin 为空，不分发额外组件。 |
| 更新 | 检查 GitHub Release、下载、校验、暂存、退出后替换并重启。 |

## 限制与发布要求

- GDI 采集依赖系统显示亲和性排除浮层，旧系统及受保护内容的表现可能不同。Windows 无 macOS 屏幕授权面板，权限查询默认允许，打开该面板为空操作。未移植 macOS 专属堆回收、内存统计与 Vision 子进程。
- 发布便携版 `Schim-windows-<arch>.exe`，例如 `Schim-windows-x86_64.exe`，提供 SHA256SUMS.txt 或 GitHub 资产摘要。新旧程序都须有有效 Authenticode 签名且证书指纹一致。换证或未签名开发版需手动更新。
- 验证安装目录可写、系统 curl.exe 和 PowerShell 可用。系统 OCR 语言由 Windows 管理，不纳入应用组件。

## Windows 实机验收

1. MSVC 链接、图标、单实例、Explorer 重启、主题和热键冲突，检查文件对话框、中文输入法、贴图穿透、GPU 冷启动与空闲释放。
2. 双屏负坐标和混合 DPI 下核对指针、窗口吸附、滚动接缝、边框排除和持续滚动内存。
3. 缺包引导、中英文识别与位置映射。用测试组件检查用户选择、断网、取消、校验失败和重试。
4. 检查音频设备拒绝访问、系统音与麦克风同步、暂停恢复、停止清理、视频播放、GIF、HUD 排除及资源管理器粘贴。
5. 用签名测试包检查更新、签名拒绝、只读目录、替换失败回滚及重启。

## 集成验证

Apple Silicon macOS 上通过以下检查。交叉检查未链接或执行 Windows 程序。

- `cargo fmt --all --check`
- `cargo check --workspace --all-targets --locked --target x86_64-pc-windows-msvc`，无警告。
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked -- --skip vision_ocr`，沙箱内显示器列表为空、NSPasteboard 返回 NULL，评审修复后沙箱外复跑 183 通过、0 失败、1 忽略、1 过滤。包含组件模拟下载、几何、录制数据等测试。

## Windows 设置与 OCR 语言

设置页隐藏 Dock 和 Vision 精度选项，WinRT 不提供同等精度开关。默认优先使用系统用户语言，失败时尝试首个已安装的 OCR 语言。调用方明确指定语言列表时只按列表顺序尝试，全部不可用或系统无识别语言时提示打开 Windows 语言设置。单次识别使用一个引擎。

## rc.4 Windows 评审修复与待验收项

本次预发布只提供 macOS 安装包。以下 Windows 改动已通过 MSVC 目标交叉检查，仍需实机验证。

- 录屏边框创建失败时报告系统错误并销毁已建窗口。旧版 Windows 和远程桌面上若无法排除边框或 HUD，记录警告并继续，需确认浮层是否入镜。
- 更新和回滚都带 `--restart`。用含空格和特殊字符的路径验证锁释放重试，并确认未签名或换证时提示手动安装，旧程序保留。
- 默认音源初始化失败时停止启动并提示检查设备、权限或关闭对应音源重试，以免丢失用户要求的音轨。验证两类设备拒绝访问以及高 DPI 下 HALFTONE 缩放后的 GIF 文字。
- 从进程路径提取不含扩展名的应用名。检查跨屏窗口和受保护进程，查询失败时仍保留窗口，应用名留空。
