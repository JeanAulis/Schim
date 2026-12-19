# Windows 平台差距与并行计划 · v0.6.0-rc.2

`feat/windows/v0.6.0` 基于 `origin/main` 的 `ff973cb`，移植自 `87de2da`，共同基线为 `381327f`。以下状态按源码和交叉检查判定，尚未进行 Windows 实机测试。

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

## 与 macOS 的功能差距

下表中 W 代表 `crates/schim-pal/src/windows`，PAL 代表其父目录，App 代表 `crates/schim-app/src`。未实现的服务由 PAL/platform.rs 选择 PAL/stubs.rs，或由 Windows 提供者直接返回 `PalError::UnsupportedPlatform`。

| 能力 | Windows 状态与限制 | 文件 |
| --- | --- | --- |
| ScreenCapturer | 部分实现。多屏、窗口层级可用，鼠标合成、优先屏预览、FreezeLayer 和指针定位缺失。排除浮层依赖系统显示亲和性，未实现逐窗口过滤 | W/capture.rs、window.rs，PAL/platform.rs |
| RegionCapturer、长截图 | 仅桩。拼接和滚动会话共享，区域采集和边框不可用 | PAL/stubs.rs，App/scroll_session.rs |
| ClipboardProvider | 部分实现。文本、PNG、RGBA 和序列号已接入，录屏文件复制仅桩 | W/clipboard.rs |
| OcrProvider | 仅桩。截图与贴图 OCR 均不可用，后台任务直接调用平台提供者，Vision 子进程仅限 macOS | W/mod.rs，App/main.rs、ocr_job.rs |
| MediaRecorder | 仅桩。区域录制、系统音频、麦克风、暂停恢复、视频及 GIF 输出、录制框、完成 HUD 均待接入 | W/mod.rs，PAL/stubs.rs，App/recording_session.rs |
| 贴图、标注、编辑器滚轮、IME | 已实现共享编辑逻辑与原生窗口、输入法，滚轮和触控板手感待测 | W/window.rs、ime.rs，App/capture_session.rs、pin_window.rs |
| 快捷键、托盘与图标 | 部分实现。缺 OCR、录制、切换光标的全局键。左键固定截图，菜单缺录制、光标、更新入口及贴图状态联动 | W/hotkey.rs、tray.rs、icon.rs，schim-core/src/shortcut.rs |
| 设置、语言、日志 | 部分实现。配置和组件目录用 APPDATA，日志用 LOCALAPPDATA。语言取环境变量，时间回退到 UTC 时分秒，双击间隔用默认值 | PAL/paths.rs、platform.rs，App/settings_window.rs、logging.rs |
| 自动保存、导出、打开文件 | 部分实现。共享写入、清理和目录去重，原生文件打开已接入。目录与另存为对话框返回 None，警告、状态提示和浏览器入口仅桩 | App/auto_save.rs，W/window.rs，PAL/stubs.rs |
| 可选组件 | 仅桩。共享状态机已保留，探测、提示、下载、安装均不可用 | App/components.rs，PAL/stubs.rs |
| 更新与新版说明 | 部分实现。共享弹窗和已读记录保留，远端检查、下载、安装、重启仅桩，Windows 发布包规则缺失 | App/updater.rs、whats_new_window.rs，PAL/stubs.rs |
| GPU 和内存 | 部分实现。沿用主线空闲释放和 Windows MemoryUsage 提示，缺少 macOS 专属堆回收及内存统计 | App/main.rs、large_alloc.rs，schim-render/src/context.rs，PAL/platform.rs |

## 并行工作包

四包均须通过下方四项检查。建议集成者统一合并 PAL/Cargo.toml 的目标依赖、Cargo.lock、W/mod.rs 和 PAL/platform.rs 导出，各包提交独立模块和测试，保持 macOS 分派不变。

1. **截图与长截图**。负责 W/capture.rs、window.rs、新增 region.rs 及 App/scroll_session.rs。复用 windows-sys GDI、DWM 和 HiDPI，补光标、区域复用、边框和排除策略。测试负坐标、缩放、裁剪及拼接，实机检查双屏跨 DPI、边框不入图、持续滚动内存和旧版 Windows 的显示亲和性。
2. **OCR 与组件**。负责新增 W/ocr.rs、components.rs 和 App/components.rs、ocr_job.rs。引入 windows 的 Media_Ocr、Graphics_Imaging、Globalization 等特性，区分系统语言包和应用组件，约定使用第 4 包的下载接口，先用模拟下载测试。验收中英文位置映射、无语言包、取消、校验失败与重试，实机验证 WinRT 初始化和识别结果。
3. **录屏与剪贴板**。负责新增 W/recording.rs、录制浮层、W/clipboard.rs、App/recording_session.rs。评估 Graphics Capture、D3D11、Media Foundation、WASAPI 和已有 schim-gif，接入文件复制。测试时间戳、暂停恢复、停止清理和剪贴板变更保护，实机验收音画同步、权限拒绝、视频播放、GIF 和资源管理器粘贴。
4. **桌面集成和更新**。负责 W/tray.rs、hotkey.rs、新增 dialogs.rs、update.rs、App/updater.rs、settings_window.rs 和 PAL/paths.rs。补菜单状态、热键、文件选择、提示、本地语言时间、共享下载及 Windows 安装策略。按需启用 Shell、COM、WinHTTP，先约定发布资产和签名校验，禁止复用 DMG 安装路径。测试菜单映射、冲突、下载失败及回滚，实机验证 Explorer 重启、主题切换、保存路径、自更新和重启。

## 验证记录

代码提交 `b816ecd`，主机为 Apple Silicon macOS。

| 命令 | 最终结果 |
| --- | --- |
| `cargo fmt --all --check` | 通过 |
| `cargo check --workspace --all-targets --locked --target x86_64-pc-windows-msvc` | 通过，无警告。首次失败源于 Unix 文件描述符和 libc，已隔离 Vision 子进程 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过。已修复 items_after_test_module |
| `cargo test --workspace --locked -- --skip vision_ocr` | 171 通过，0 失败，1 忽略，1 过滤。沙箱中显示器列表为空且独立 NSPasteboard 返回 NULL，获准在沙箱外执行同一命令后通过 |

交叉检查没有链接或执行 Windows 二进制。除各包验收项外，仍需实机检查 MSVC 资源嵌入、GPU 冷启动与反复释放、中文输入法候选框、字体、透明贴图穿透和不同目标应用粘贴。内置 `--self-test` 依赖 OCR，当前不能作为 Windows 成功标准。
