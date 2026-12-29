# Schim 系统架构与技术设计（macOS + Windows 双端）

> **文档状态**：v0.1 初版草案保留为历史设计基线；当前实现已从单 macOS 扩展为 **macOS + Windows 双 Tier 1**，并在下文就地标注现状。
> **技术路线**：Rust 为主 + 薄封装原生 PAL + 全局单例 `wgpu` + `vello` / `parley` + 原生透明输入控件（IME）+ 系统原生 OCR / 硬件录屏（macOS 另含 Swift/ObjC 桥接 `Translation` 框架）。

### 历史设计与当前现状对照

| 维度 | v0.1 历史草案 | 当前实现（现状） |
| :--- | :--- | :--- |
| 平台层级 | 仅 macOS Tier 1，Linux Tier 2 | **macOS + Windows 双 Tier 1**（共用 `main`），Linux 仍为 Tier 2 远期规划 |
| 系统绑定 | 仅 macOS Objective-C/AppKit 生态 | macOS `objc2`/Swift/ObjC 桥接 + Windows Win32/WinRT/Media Foundation/WASAPI |
| OCR / 录屏 | 仅 `Vision` / `ScreenCaptureKit` 单端 | macOS `Vision` + `SCRecordingOutput`/`VideoToolbox`；Windows WinRT OCR + GDI/Media Foundation/WASAPI |
| 翻译 | 初版未下沉，应用层集中处理 | 平台能力已下沉到 `schim-pal`：`macos/Translation.swift` + `macos/translation.rs` 弱链接 Translation 框架，统一走 `platform::translate_local` |
| 发布 | 单端预发布约定 | `docs/BRANCHING.md` 统一完整 SemVer + 七类预发布白名单；macOS universal DMG + Windows x64/arm64 `-setup.exe`/`.zip` + 统一 `SHA256SUMS.txt` + 双语 Release Notes |

---

## 1. 项目定位与核心性能指标（SLO）

### 1.1 产品定位
**Schim** 是一款面向桌面效率用户的超轻量级开源屏幕工具集，整合以下核心工作流：
- **瞬时截屏与窗口自动识别吸附**（macOS `ScreenCaptureKit`，Windows GDI + DWM）
- **非破坏性矢量二次编辑**（标注、马赛克、高斯模糊、递增序号、文字等）
- **无损贴图（Pin）与贴图原地二次编辑**
- **多模态快速复制**（高清图像、色值；原生文件拖拽导出为后续规划项）
- **零体积膨胀的离线 OCR 与“贴图实况选词”**（macOS `Vision`，Windows WinRT OCR）
- **零 FFmpeg 捆绑的原生硬件加速录屏与 GIF 导出**（macOS `SCRecordingOutput`/`VideoToolbox`，Windows Media Foundation + WASAPI）
- **原地翻译与截图翻译**（Apple 离线仅限 macOS 26+，或多厂商云端）

### 截图与贴图的回归检查

| 范围 | 保留的行为 | 变更时验证 |
| --- | --- | --- |
| 快捷键 | 旧配置优先，贴图与选区分别处理鼠标操作 | 旧绑定占用新增默认键、单击与双击冲突、按页恢复 |
| 多贴图 | 普通贴图和只读长截图分别持有窗口 | 关闭单张保留其他贴图，全部关闭释放窗口与滤镜资源 |
| 截图与录屏 | 默认立即执行，独立 OCR 与翻译沿用各自入口 | 选区前截图倒计时、选区后录屏倒计时、取消与退出 |
| 识码 | 仅主动点击时启动离线解码，关闭结果不写剪贴板 | 带偏移选区、空白、裁切、复制失败、过期结果 |
| 文字水印 | 使用可编辑文字图元与原有撤销、导出路径 | 透明度、位置、修改、撤销、贴图和导出 |

快捷键与配置兼容性测试位于 `shortcut.rs` 和 `config.rs`。识码与定时逻辑分别在 `barcode.rs`、`countdown.rs`。设置控件和工具栏的命中检查位于 `schim-render`。合并前按 [分支规范](BRANCHING.md) 运行双平台 CI，真机验证范围单独记录。

### 1.2 核心性能基线（SLO）
下表记录最初的设计目标。安装包实际大小以对应版本发布页为准，性能测量应注明平台、显示器和构建版本。截图延迟仅计算立即截图路径。

| 指标项 | 目标基线 (SLO) | 核心实现保障 |
| :--- | :--- | :--- |
| **安装包体积** | **`< 8 MB`** | 零 WebView 运行时、零捆绑 FFmpeg、零内置大模型 |
| **静默常驻内存** | **`10 ~ 18 MB`**，待机 **`0% CPU / 0% GPU`** | 无后台浏览器进程，纯事件驱动休眠；贴图静置 `QOI + LZ4` 压缩 |
| **快捷键到画面冻结延迟** | **`< 12 ms`**（120Hz 屏幕 1 帧内响应） | 预抓取屏幕帧、共享 GPU 上下文、无边框透明遮罩首帧展示 |
| **贴图窗口弹出延迟** | **`< 5 ms`**（选区原地零闪烁无缝浮起） | 共享全局 `wgpu::Device` 与复用文档/纹理 |
| **多贴图内存占用** | 同时贴 **20 张**常规参考图总增量 **`< 50 MB`** | 全局单例 GPU 上下文 + 静置贴图原图 `QOI/LZ4` 内存压缩 |

### 1.3 平台支持策略（现状）

- **Tier 1（正式支持，双端共用 `main`）**：
  - **macOS 15+**：`ScreenCaptureKit` 截屏/录屏、`Vision` OCR、`VideoToolbox` 硬编、AppKit 界面；打包最低系统版本 15（`LSMinimumSystemVersion` / `MACOSX_DEPLOYMENT_TARGET=15.0`）。Translation 框架通过 Swift/ObjC 桥接弱链接，系统离线翻译要求 macOS 26+ SDK / macOS 26+ 系统与已下载语言包。
  - **Windows 10/11（x64 / arm64）**：GDI 截屏、WinRT OCR、Media Foundation 录屏、WASAPI 音频、Win32 剪贴板/托盘/热键/对话框/单实例；发布 `-setup.exe` 安装包与 `.zip` 便携版。无签名阶段固定走手动下载与校验指引，不启用应用内自动覆盖更新；Windows 真机安装与运行的完整验收仍待完成。
- **Tier 2（架构预留，远期）**：
  - **Linux**：Wayland（优先）与 X11，通过 `schim-pal` Trait 隔离，后续接入 `XDG Desktop Portal` + `PipeWire` + 按需下载的 `RapidOCR` 插件；当前由 `stubs.rs` 承载未实现平台。

---

## 2. 整体技术栈选型清单（现状）

| 层级 | 选型方案 | 选型理由与职责边界 |
| :--- | :--- | :--- |
| **语言与工程管理** | **Rust (Edition 2024)** / Cargo Workspace | 零 GC 停顿、内存安全、Workspace 分离核心逻辑与平台实现；macOS 原生桥含少量 Swift/ObjC |
| **原生窗口与系统 PAL** | **自研薄封装 `schim-pal`**（`platform.rs` 统一门面 + `macos/` / `windows/`） | 不依赖通用 GUI 黑盒窗口，精准控制跨全屏遮罩层级、混杂 DPI、鼠标穿透与录屏隐身 |
| **macOS 绑定** | `objc2` 生态（AppKit / `ScreenCaptureKit` / `Vision` / `VideoToolbox` / `IOSurface`）+ `Translation.framework` 的 Swift 桥接 | 现代化安全 Rust Objective-C 绑定；翻译桥接见 `crates/schim-pal/src/macos/Translation.swift` 与 `translation.rs` |
| **Windows 绑定** | `windows-sys` / Win32、WinRT OCR、Media Foundation、WASAPI | GDI 抓取、DWM 窗口边界、Win32 剪贴板/托盘/热键/对话框、WinRT 语言包引导 |
| **GPU 抽象层** | **全局单例 `wgpu`**（Metal / DX12 / Vulkan，软渲染 WARP 仅测试受限） | 全应用共享唯一 `Instance + Device + Queue`，支持多窗口低开销 `Surface` 渲染与离屏合成 |
| **2D 矢量与 UI 绘制** | **`vello`** | 基于 GPU Compute Shader 的高性能 2D 矢量渲染引擎，负责选区、悬浮工具栏、设置面板与各类标注图元 |
| **文本排版引擎** | **`parley`**（底层 `swash` / `fontique`） | 高质量中英日韩 Emoji Font Fallback 与多行富文本几何排版 |
| **自研像素滤镜** | **WGSL Compute / Fragment Shaders** | 实时局部像素马赛克、双通道 Kawase 高斯模糊、像素级放大镜 |
| **CJK 输入法（IME）** | **静态 `parley+vello` + 编辑态原生透明输入挂件** | macOS 挂载透明 `NSTextView`；Windows 使用原生 Unicode EDIT 子窗口，均由系统 IME 处理候选窗与选词 |
| **OCR** | macOS `Vision` / Windows WinRT OCR | 零额外模型体积；Windows 缺语言包时引导打开语言设置 |
| **GIF 量化编码** | `schim-gif`（`gif` / `color_quant`） | 针对小区域演示提供高画质调色板量化 GIF 导出 |

### CJK 中文输入法（IME）设计
纯 Rust 自绘 GUI 的痛点是在无边框置顶窗下输入法候选框位置错乱。Schim 采用 **“展示与输入分离”**：
1. **非编辑态**：文字作为 `AnnotationNode::Text` 由 `parley` 完成多语言回退排版并交给 `vello` 渲染。
2. **激活打字 / 重编辑态**：隐藏静态文字渲染，在文本框对应屏幕逻辑坐标处挂载**操作系统原生的输入控件**——macOS 为透明 `NSTextView`，Windows 为原生 Unicode `EDIT` 子窗口——并临时处理焦点/层次；输入期间完全使用系统 IME 的候选窗、Emoji 面板与快捷键选词。失焦或确认后提取最终字符串写回 `AnnotationNode::Text`，销毁输入控件并恢复 `parley + vello` 渲染。

---

## 3. 系统分层架构与 Cargo Workspace 目录设计

### 3.1 系统分层架构图（现状）

```mermaid
flowchart TB
    App["schim-app (进程生命周期 / 托盘 / 全局热键 / 更新协调 / 事件调度)"]

    subgraph CoreRender["核心业务与渲染层 (平台无关)"]
        Core["schim-core (SchimDocument / 几何与混合 DPI / Undo 栈 / 快捷键 / i18n / 更新模型)"]
        Render["schim-render (单例 wgpu / vello 矢量 / parley 排版 / WGSL 滤镜 / 设置与导出 UI)"]
        Gif["schim-gif (帧采样 / 调色板量化编码)"]
    end

    subgraph PAL["schim-pal (平台抽象层 Traits + 原生实现)"]
        Traits["统一门面 platform.rs / paths.rs / 共享网络与更新策略"]
        Mac["macos/ (NSPanel / ScreenCaptureKit / Vision / VideoToolbox / NSTextView / Swift Translation 桥)"]
        Win["windows/ (GDI / WinRT OCR / Media Foundation / WASAPI / Win32 / Inno Setup 打包)"]
        Stubs["stubs.rs / linux 预留 (仅其他未实现平台)"]
    end

    App --> Core
    App --> Render
    App --> Gif
    Render --> Core
    App --> Traits
    Traits --> Mac
    Traits --> Win
    Traits -.-> Stubs
```

### 3.2 Cargo Workspace 目录规划（现状）

```text
Schim/
├── Cargo.toml                  # Workspace 根配置 (Edition 2024, workspace.package.version, 统一依赖与 LTO Release)
├── .github/workflows/
│   ├── ci.yml                  # fmt + macOS + Windows x64 + standards 静态门禁
│   └── release.yml             # 完整 SemVer tag 校验、macOS universal + Windows x64/arm64 打包与双语发布说明发布
├── docs/
│   ├── ARCHITECTURE.md         # 系统架构与技术设计文档
│   ├── BRANCHING.md            # 分支、完整 SemVer tag、预发布白名单与发版规范
│   ├── MACOS_ROADMAP.md        # macOS 平台维护与待规划项
│   ├── WINDOWS_ROADMAP.md      # Windows 平台实现、手动校验与待验收项
│   └── releases/vX.Y.Z-*.md    # 每个发布版本的双语 Release Notes
├── scripts/
│   ├── package-macos.sh        # macOS .app/DMG 打包（ad-hoc 或签名身份）
│   ├── package-windows.ps1     # Windows x64/arm64 -setup.exe / .zip / SHA256SUMS.txt 打包
│   ├── check-standards.sh      # 只读规范门禁入口（支持 --notes-only）
│   ├── check_standards.py      # 纯标准库 Python 静态检查实现
│   └── tests/test_standards.py # 门禁脚本单元测试
└── crates/
    ├── schim-app/              # 二进制入口：托盘菜单、全局快捷键、窗口协调、更新协调、配置持久化
    │   ├── build.rs            # 弱链接 Translation/rpath 与 Windows 图标资源
    │   └── src/                # main.rs / capture_session.rs / updater.rs / translate.rs / translation_ui.rs ...
    ├── schim-core/             # 纯核心逻辑：SchimDocument、图元 Schema、HistoryStack、OCR/翻译数据、快捷键、i18n、更新模型与 SHA-256
    ├── schim-render/           # 单例 wgpu 上下文、vello 场景构建、parley 排版、WGSL Shaders、设置/更新/关于窗口、离屏导出
    │   └── shaders/            # mosaic.wgsl, kawase_blur.wgsl, loupe.wgsl
    ├── schim-pal/              # 平台抽象层定义与各 OS 原生实现
    │   ├── build.rs            # macOS Swift Translation 编译/ar 归档与 SDK 探测
    │   └── src/
    │       ├── lib.rs          # Trait 定义与跨平台通用数据结构
    │       ├── platform.rs     # 统一门面（唯一允许跨层调用入口）
    │       ├── network.rs / paths.rs
    │       ├── macos/          # capture, window, ime, ocr, recorder, clipboard, tray, hotkey, updater, permissions, Translation.swift, translation.rs
    │       ├── windows/        # capture, ocr, recorder, clipboard, tray, hotkey, dialogs, components, updater ...
    │       ├── stubs.rs        # 其他未实现平台桩（不用于 macOS/Windows）
    │       └── linux/          # [远期规划] Linux 后端
    └── schim-gif/              # 轻量级 GIF 抽帧、去重与调色板量化编码器
```

---

## 4. 核心数据模型与业务模块（macOS + Windows 现状）

### 4.1 瞬时截屏与混合 DPI 坐标体系
- **统一数据模型**：`LogicalPoint` / `LogicalRect` 用于跨屏鼠标轨迹、选区与贴图窗口定位；`PhysicalPixel` / `PhysicalRect` 绑定 `DisplayId` 与 `scale_factor`，用于 GPU 纹理采样、放大镜取色与 1:1 导出。跨屏移动或拖拽时通过 `MonitorTopology` 重新投影坐标。
- **macOS**：`ScreenCaptureKit` 抓取全屏帧，`CGWindowListCopyWindowInfo` 按 Z 序采集窗口并换算逻辑坐标；透明 `NSPanel` 覆盖各显示器实现首帧冻结。
- **Windows**：GDI 按显示器抓取并经 BGRX→RGBA 转换；DWM 窗口边界按显示器裁剪后换算为逻辑坐标；winit 窗口承载透明遮罩与贴图。无 macOS 屏幕授权面板，权限查询默认允许。

### 4.2 非破坏性文档模型（`SchimDocument`）—— 截图编辑 & 贴图编辑
截屏编辑态与贴图窗口共享一致的 `SchimDocument` 内存文档模型：
- `BaseFrameStore` 保存当前底图：活跃态为 `Active(Arc<RgbaFrame>)` CPU 内存帧，静置时仅将 CPU 端 `RgbaFrame` 替换为 `QOI + LZ4` 压缩字节以释放系统内存，GPU 渲染层保持保留；
- `crop_rect` 保存裁剪框；`AnnotationNode` 保留矩形/椭圆/箭头/画笔/荧光笔/序号/马赛克/模糊/文字等图元的控制点与属性；
- `HistoryStack` 维护无限撤销/重做，`ocr_cache` 缓存识别结果。
- 贴图静置压缩仅替换 CPU 端帧数据、释放系统内存，重新进入编辑时仅在 CPU 端按需解压，无需重新上传 GPU 纹理；GPU 渲染层（含滤镜）保持保留。文字在贴图缩放时仍由 `vello` 按矢量重绘保持锐利。

### 4.3 快速复制与离屏高清合成导出
- 绕过窗口缩放状态，`schim-render` 在 `crop_rect` 原始物理分辨率创建离屏目标，依次采样底图、执行 WGSL 滤镜、以 `vello` 叠加矢量标注，再回读 RGBA 编码 PNG/QOI 写入系统剪贴板（`NSPasteboard` / Win32 `CF_DIBV5`、`CF_UNICODETEXT`、`CF_HDROP`）。
- 多模态复制包括放大镜取色直接复制 `HEX/RGB/HSL/OKLCH` 色值；贴图文件拖拽导出为后续规划项，尚未实现。

### 4.4 OCR 与“贴图实况选词”
- **macOS**：`Vision.framework` 的 `VNRecognizeTextRequest`（`RequestRevision3` + `.accurate` + 自动语种检测），返回带归一化旋转包围盒的文本行/词。
- **Windows**：WinRT OCR；优先系统用户语言，缺语言包时提示打开 Windows 语言设置并在安装后重试；调用方指定语言列表时按列表顺序尝试。
- **交互**：一键静默提取或贴图实况选词（由 `OcrDocument` 的 `Quad` 热区驱动，拖拽框选局部文字复制）。

### 4.5 原生录屏与 GIF 导出
- **macOS**：`SCStream` / `SCRecordingOutput` 输出视频与系统内录音频，并通过 `SCStream` 麦克风输出采集麦克风（非 `AVAudioEngine` 混流），`VideoToolbox` 硬编 MP4；`SCContentFilter(excludingWindows:)` 将 Schim 自身浮层从采集流中排除。
- **Windows**：GDI 区域采集、Media Foundation MP4 编码、WASAPI 系统音/麦克风采集、暂停恢复、录制边框和完成 HUD，并支持排除自身浮层（失败时记录警告继续）。
- **GIF**：`schim-gif` 提供帧率抽帧、脏矩形差分与全局/局部调色板量化编码。

### 4.6 翻译模块与平台隔离（PR A/B 后现状）
- **平台边界**：macOS 系统离线翻译已从 `schim-app` 下沉到 `schim-pal`：
  - `crates/schim-pal/src/macos/Translation.swift`：使用 `#available(macOS 26, *)` 与 `Translation` 框架的 Swift 桥接（FFI 回调单次回收句柄）；
  - `crates/schim-pal/src/macos/translation.rs`：Rust FFI、35s 等待、60ms 取消轮询、单次回调与错误类型映射；
  - `crates/schim-pal/src/platform.rs`：统一导出 `platform::translate_local(...) -> Result<Vec<String>, LocalTranslationError>`，非 macOS/无 `apple_translate` 返回 `Unavailable`；
  - `crates/schim-pal/build.rs`：探测 macOS SDK 26+，编译 Swift 对象并 `xcrun ar rcs` 归档，产出 `apple_translate` cfg 与弱链接参数；`crates/schim-app/build.rs` 在依赖声明 `DEP_SCHIM_NATIVE_APPLE_TRANSLATE=1` 时补 `-Wl,-weak_framework,Translation` 与 `/usr/lib/swift` rpath，**严禁强链接**。
- **翻译和设置**由 `schim-core/src/translation/providers.rs` 声明厂商能力，`schim-app/src/translate.rs` 和 `translate/models.rs` 负责翻译与模型查询。设置草稿、确认和异步取消由 `settings_window/services.rs`、`settings_window/feedback.rs` 协调。`config/services.rs` 在配置原子替换后发布服务和安全存储引用，密钥和代理账号密码由 `schim-pal/src/credentials.rs` 管理。`translation_ui.rs` 保留原地翻译、剪贴板互斥及双语错误渲染。
- **网络出口**统一在 `schim_pal::platform::network`。`network/route.rs` 选择当前策略，`network/transfer.rs` 负责 curl 子进程、取消与诊断。系统快照读取和进程创建位于平台目录的 `transport.rs`。独立翻译代理只覆盖当前服务，回环翻译不经代理。`schim-core/src/privacy.rs` 和 `schim-app/src/logging.rs` 在日志写入前清除隐私字段。见[流程与验收](design/services-and-capture.md)。

- **未签名 Windows 更新策略**：`windows_update` 精确匹配 `-setup.exe` / `.zip` 与 `SHA256SUMS.txt` 并生成 `ManualDownload`；设置页仅提供打开发布页按钮与手动校验指引；`can_auto_install` 在 `main` 与 `run_install` 共用，阻断 Windows 自动覆盖；macOS 自动下载/校验/签名/重启链路保持不变。

### 4.7 核心 PAL Trait 契约
`crates/schim-pal/src/lib.rs` 定义跨平台 Trait（`ScreenCapturer`、`ClipboardProvider`、`OcrProvider`、`MediaRecorder`、`RegionCapturer` 等），`platform.rs` 按 `#[cfg(target_os)]` 分发。Trait 变更必须同步 macOS 与 Windows 两端实现；`stubs.rs` 仅用于其他未实现平台。

---

## 5. 关键技术风险与应对矩阵

| 风险点 | 具体表现与成因 | 工程应对策略 |
| :--- | :--- | :--- |
| **全屏遮罩层级与 IME 焦点冲突** | macOS 全屏 App 上非激活面板默认无法接收键盘与中文输入；Windows 无边框窗输入法表现不同 | macOS 仅在激活文字工具时临时成为 Key Window 并挂载 `NSTextView`；Windows 使用原生 Unicode EDIT 子窗口；退出编辑立即恢复画布渲染 |
| **多 4K/5K 显示器瞬时显存峰值** | 多屏高分辨率全屏快照同时驻留带来瞬时 GPU 纹理峰值 | 会话结束销毁未选中的整屏纹理；贴图静置自动用 `QOI + LZ4` 压缩替换 CPU 端帧以释放系统内存（GPU 渲染层保持保留） |
| **系统权限与平台差异** | macOS 严格管控屏幕录制/辅助功能/麦克风；Windows 无同款授权面板但存在 OCR 语言包与受保护内容差异 | macOS 启动/首次触发时检查权限并引导系统设置；Windows 缺 OCR 语言包时引导语言设置；双端 CI 与白名单门禁防平台调用越界 |
| **Windows 无签名分发风险** | 未签名安装包可能触发 SmartScreen，自动覆盖更新存在替换/回滚风险 | 无签名阶段仅手动下载 + `SHA256SUMS.txt` 校验指引，禁止应用内自动覆盖；保留 PAL 签名/替换/回滚与 `VERIFY` 校验，待代码签名后规划自动升级 |
| **翻译与更新跨层/语言冻结回归** | 后台线程提前格式化错误会冻结语言；多线程并发访问 `NSPasteboard` 会崩溃；Windows 旧裸 `.exe` 误走自动安装 | 类型化错误枚举 + 渲染时查 i18n；`NSPasteboard` 进程内互斥锁与 autoreleasepool；共用 `can_auto_install` 与精确资产匹配；静态门禁防止新增硬编码中文与平台越界 |

---

## 6. 分阶段里程碑路线图（Phase 0 ~ Phase 5，现状标注）

1. **Phase 0：高风险原型验证** — 完成 Cargo Workspace 骨架与 macOS 透明窗/GPU/vello/IME 验证。
2. **Phase 1：MVP 截屏、矢量编辑与快速复制** — macOS 与 Windows 双端均已实现截图、标注、复制、导出。
3. **Phase 2：无损贴图与二次编辑** — 双端共享 `SchimDocument`、`QOI + LZ4` 静置压缩与再编辑。
4. **Phase 3：原生 OCR 与贴图实况选词** — macOS `Vision` + Windows WinRT OCR 均已接入。
5. **Phase 4：硬件录屏与 GIF 导出** — macOS `ScreenCaptureKit` + `VideoToolbox`；Windows GDI/Media Foundation/WASAPI；GIF 由 `schim-gif` 承担。
6. **Phase 5：平台完善与 Linux 适配** — macOS/Windows 双 Tier 1 持续维护：翻译平台隔离与双语 UI、Windows 手动更新/校验指引、统一双语 Release Notes 与 CI 规范门禁已落地；Linux 后端与按需 OCR 插件仍为远期规划。代码签名后的 Windows 应用内自动升级、macOS 公证与 Windows 真机完整验收列在后续待办。

---

## 7. 跨平台代码抽取边界与多分支管理规范

### 7.1 共享核心 vs 平台层边界

| Crate / 模块 | 职责与平台无关性 | 允许依赖 OS 原生 API？ |
| :--- | :--- | :--- |
| `crates/schim-core` | 几何坐标系、`SchimDocument`、交互图元、`QOI+LZ4` 压缩、OCR/翻译数据模型、快捷键、i18n、更新模型与 SHA-256 | ❌ 100% 纯 Rust 无 OS 依赖 |
| `crates/schim-render` | 单例 `wgpu` + `vello` + `parley` + WGSL 滤镜、设置/更新/What's New UI、离屏导出 | ❌ 仅通过 `raw-window-handle` 与 GPU API 渲染 |
| `crates/schim-gif` | 流式调色板量化 GIF 编码器 | ❌ 100% 纯 Rust |
| `crates/schim-app` | 应用状态机、捕获/贴图/录屏/快捷键设置、翻译协调与更新协调 | ⚠️ **仅通过 `schim_pal::platform` 与 `schim_pal::paths`** 调用系统能力；禁止直接引用 `schim_pal::macos` / `schim_pal::windows`（包括 `schim_pal::{windows}` 等分组导入）、`/usr/bin/pbpaste`、`osascript`、`powershell`、`extern "C"` 原生 FFI 及新增 `libc` / `std::os` / `winit::platform` 跨层调用；存量调用按精确文件/模式/次数上限白名单由 `scripts/check-standards.sh` 严格限制 |
| `crates/schim-pal` | 统一 Trait + `platform` 门面 + `paths` 标准路径 + 共享网络/代理策略；按 `#[cfg(target_os)]` 分发至 `macos/`、`windows/` | ✅ **唯一允许调用 OS 原生 API 的位置**；`stubs.rs` **仅用于其他尚未实现的平台（如未来 Linux）**，不再用于 macOS/Windows；`schim-app` 原生源文件（`.swift`/`.m`/`.mm`）禁止存在 |

### 7.2 多系统 Git 分支与发版规范
分支命名、平台隔离、公共改动同步、修复、完整 SemVer `tag == v$VERSION` 同步提交、七类预发布白名单与发版流程统一见 [BRANCHING.md](BRANCHING.md)。`scripts/check-standards.sh` 及其单元测试作为只读门禁运行于 CI `standards` job，不修改分支保护或仓库权限。
