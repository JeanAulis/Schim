# Schim 初版系统架构与技术设计方案（纯血 Rust 原生 GPU 路线）

> **文档状态**: v0.1 初版草案  
> **技术路线**: 路线 1 —— 100% 纯血 Rust + 薄封装原生窗口 PAL + 全局单例 `wgpu` + `vello` / `parley` + 原生透明输入框（IME）+ 系统原生 OCR 与硬件编码录屏

---

## 1. 项目定位与核心性能指标（SLO）

### 1.1 产品定位
**Schim** 是一款面向桌面效率用户的超轻量级开源/跨平台屏幕工具集，整合以下核心工作流：
- **瞬时截屏与窗口自动识别吸附**
- **非破坏性矢量二次编辑**（标注、马赛克、高斯模糊、递增序号、文字等）
- **无损贴图（Pin）与贴图原地二次编辑**
- **多模态快速复制**（高清图像、色值、原生文件拖拽）
- **零体积膨胀的离线 OCR 与“贴图实况选词”**
- **零 FFmpeg 捆绑的原生硬件加速录屏与 GIF 导出**

### 1.2 核心性能基线（SLO）
彻底摒弃 WebView（如 Electron / Tauri WebView）与重型第三方媒体/推理捆绑库，追求原生 C++/Qt 标杆级甚至更高的响应与资源控制：

| 指标项 | 目标基线 (SLO) | 核心实现保障 |
| :--- | :--- | :--- |
| **安装包体积** | **`< 8 MB`** | 零 WebView 运行时、零捆绑 FFmpeg、零内置大模型 |
| **静默常驻内存** | **`10 ~ 18 MB`**，待机 **`0% CPU / 0% GPU`** | 无后台浏览器进程，纯事件驱动休眠 |
| **快捷键到画面冻结延迟** | **`< 12 ms`**（120Hz 屏幕 1 帧内响应） | GPU 共享显存句柄零拷贝导入，无 CPU-GPU 往返拷贝 |
| **贴图窗口弹出延迟** | **`< 5 ms`**（选区原地零闪烁无缝浮起） | 共享全局 `wgpu::Device`，原生无边框窗直接挂载已有纹理 |
| **多贴图内存占用** | 同时贴 **20 张**常规参考图总增量 **`< 50 MB`** | 全局单例 GPU 上下文 + 静置贴图原图 `QOI/LZ4` 内存压缩 |

### 1.3 平台支持策略
- **Tier 1（首发核心平台）**：
  - **macOS**：12.3+ / 13.0+（完整支持 `ScreenCaptureKit` 截屏/录屏与系统内录、`Vision` OCR、`VideoToolbox` 硬编）。
  - **Windows**：Windows 10 (1903+) / Windows 11（完整支持 `DXGI` / `Windows.Graphics.Capture`、`Windows.Media.Ocr`、`Media Foundation` 硬编与 `WASAPI` 内录）。
- **Tier 2（架构预留，Phase 5 接入）**：
  - **Linux**：Wayland（优先）与 X11，通过 `schim-pal` Trait 隔离，后续接入 `XDG Desktop Portal` + `PipeWire` + 按需下载的 `RapidOCR` 插件。

---

## 2. 整体技术栈选型清单

| 层级 | 选型方案 | 选型理由与职责边界 |
| :--- | :--- | :--- |
| **语言与工程管理** | **Rust (Edition 2024)** / Cargo Workspace | 零 GC 停顿、内存安全、单二进制高集成度，Workspace 分离核心逻辑与平台实现 |
| **原生窗口与系统 PAL** | **自研薄封装 `schim-pal`**（暴露 `raw-window-handle`） | 不依赖通用 GUI 黑盒窗口，精准控制跨全屏遮罩层级、混杂 DPI、鼠标穿透与录屏隐身 |
| **macOS 绑定** | `objc2` 生态（`AppKit` / `ScreenCaptureKit` / `Vision` / `VideoToolbox` / `IOSurface`） | 现代化安全 Rust Objective-C 绑定，直接操纵 `NSPanel` 与系统原生框架 |
| **Windows 绑定** | `windows-rs`（`Win32` / `WGC` / `DXGI` / `Windows.Media.Ocr` / `Media Foundation` / `WASAPI`） | 微软官方 Rust WinRT/Win32 绑定，精准控制 Per-Monitor DPI v2 与硬件管线 |
| **Linux 预留绑定** | `ashpd` (`XDG Desktop Portal`) + `pipewire` + `wayland-client` / `x11rb` | 适配现代 Wayland 安全沙箱截屏/录屏协议，兼容传统 X11 |
| **GPU 抽象层** | **全局单例 `wgpu`**（Metal / DX12 / Vulkan） | 全应用共享唯一 `Instance + Device + Queue`，支持多窗口低开销 `Surface` 渲染与离屏合成 |
| **2D 矢量与 UI 绘制** | **`vello`** | 基于 GPU Compute Shader 的高性能 2D 矢量渲染引擎，负责选区、悬浮工具栏、各类标注图元 |
| **文本排版引擎** | **`parley`**（底层 `swash` / `fontique`） | 高质量中英日韩 Emoji Font Fallback 与多行富文本几何排版 |
| **自研像素滤镜** | **WGSL Compute / Fragment Shaders** | 实时局部像素马赛克（Pixelate）、双通道 Kawase 高斯模糊（Gaussian Blur）、像素级放大镜（Loupe） |
| **CJK 输入法（IME）** | **静态 `parley+vello` + 编辑态原生透明输入挂件** | 编辑文字时在对应坐标临时挂载 `NSTextView`（macOS）或透明 Win32 RichEdit/Edit，彻底根除候选框错位与输入法兼容死穴 |
| **GIF 量化编码** | `schim-gif`（基于 `gif` / `color_quant` 或 `gifski`） | 针对小区域演示提供高画质调色板量化 GIF 导出 |

### CJK 中文输入法（IME）破局设计细节
纯 Rust 自绘 GUI 最大的痛点是在无边框置顶窗下输入法候选框位置错乱、中英混排光标选区不完善。Schim 采用 **“展示与输入分离”** 的策略：
1. **非编辑态**：所有文字标注作为 `AnnotationNode::Text` 存在，由 `parley` 完成多语言字体回退排版并交由 `vello` 渲染为高锐度矢量图元（跟随贴图无损缩放）。
2. **激活打字 / 双击已有文本重编辑态**：
   - 隐藏该节点在画布上的静态文字渲染；
   - 在该文本框对应的屏幕逻辑坐标处，临时挂载一个**操作系统原生的无边框透明输入控件**（macOS 挂载配置好透明背景与字体颜色的 `NSTextView`，Windows 挂载无边框透明编辑控件），同时在必要时临时将遮罩/贴图面板激活为 `Key Window`；
   - 用户输入期间 **100% 享受系统原生的拼音/五笔候选窗精准跟随、Emoji 面板、系统级词组联想与快捷键选词**；
   - 失焦或按下确认快捷键后，提取最终字符串、光标/选区属性写回 `AnnotationNode::Text`，立即销毁原生透明控件并恢复 `parley + vello` 渲染。

---

## 3. 系统分层架构与 Cargo Workspace 目录设计

### 3.1 系统分层架构图

```mermaid
flowchart TB
    App["schim-app (进程生命周期 / 托盘 / 全局热键 / 事件调度)"]

    subgraph CoreRender["核心业务与渲染层 (平台无关)"]
        Core["schim-core (SchimDocument 状态机 / Undo 栈 / 混合 DPI 坐标 / QOI 压缩缓存)"]
        Render["schim-render (全局单例 wgpu / vello 矢量 / parley 排版 / WGSL 马赛克模糊 / 离屏合成)"]
        Gif["schim-gif (帧采样 / 调色板量化编码)"]
    end

    subgraph PAL["schim-pal (平台抽象层 Traits + 原生实现)"]
        Traits["核心契约 (ScreenCapturer / PlatformWindowHost / OcrProvider / MediaRecorder)"]
        Mac["macos (NSPanel / ScreenCaptureKit / Vision / VideoToolbox / NSTextView)"]
        Win["windows (HWND / WGC & DXGI / Win.Media.Ocr / MediaFoundation & WASAPI)"]
        Linux["linux 预留 (XDG Portal / PipeWire / Wayland & X11 / RapidOCR 插件)"]
    end

    App --> Core
    App --> Render
    Core <--> Render
    Core --> Traits
    Render --> Traits
    App --> Gif
    Traits --> Mac
    Traits --> Win
    Traits -.-> Linux
```

### 3.2 Cargo Workspace 目录规划

```text
Schim/
├── Cargo.toml                  # Workspace 根配置 (Edition 2024, 统一依赖版本与 LTO Release 优化)
├── docs/
│   └── ARCHITECTURE.md         # 系统架构与技术设计文档
└── crates/
    ├── schim-app/              # 二进制入口：托盘菜单、全局快捷键注册、多窗口协调、配置持久化
    ├── schim-core/             # 纯核心逻辑：SchimDocument、矢量图元 Schema、HistoryStack、DPI 变换、OCR 选区计算
    ├── schim-render/           # 全局单例 wgpu 上下文、vello 场景构建、parley 排版、WGSL Shaders、离屏导出器
    │   └── shaders/            # mosaic.wgsl, kawase_blur.wgsl, loupe.wgsl
    ├── schim-pal/              # 平台抽象层定义与各 OS 原生实现
    │   └── src/
    │       ├── lib.rs          # Trait 定义与跨平台通用数据结构
    │       ├── macos/          # macOS 实现：capture, window, ime_overlay, ocr, recorder, clipboard
    │       ├── windows/        # Windows 实现：capture, window, ime_overlay, ocr, recorder, clipboard
    │       └── linux/          # [Phase 5 预留] Linux 桩模块与条件编译入口
    └── schim-gif/              # 轻量级 GIF 抽帧、去重与调色板量化编码器
```

---

## 4. 核心数据模型与六大业务模块详细方案

### 4.1 零拷贝瞬时截屏与混合 DPI 坐标体系

#### 瞬时截屏管线
1. **无预热原生冻结**：收到全局截图热键后，立即并发执行两项任务：
   - **全屏纹理快照**：优先请求 GPU 共享表面句柄——macOS 通过 `ScreenCaptureKit` / `CGDisplayStream` 获取 `IOSurfaceRef` 直接映射为 Metal 纹理；Windows 通过 `DXGI Desktop Duplication` / `WGC` 获取 `ID3D11Texture2D` 共享句柄桥接至 `wgpu` DX12 纹理，**全程零 CPU 像素拷贝**。
   - **Z-Order 窗口边界树采集**：同步拉取当前桌面所有可见窗口的标题、进程名及外接矩形（按 Z 轴从前到后排序），供鼠标悬停时毫秒级自动吸附高亮。
2. **原生透明遮罩窗覆盖**：在每个显示器上创建一个与该屏完全对齐的无边框透明原生面板（macOS 使用高于菜单栏与全屏应用的 `NSPanel` Level；Windows 使用 `WS_EX_TOPMOST | WS_EX_TOOLWINDOW` 的 Per-Monitor DPI 感知 `HWND`），首帧即直接将已捕获的显存纹理作为背景画在屏幕上方，实现 `< 12 ms` 的无感瞬间定格。

#### 混合 DPI 双坐标系
针对笔记本 `200%` 缩放 + 外接显示器 `100%/125%` 混用场景，严格区分两套坐标：
- **`LogicalPoint` / `LogicalRect`（全局虚拟桌面逻辑坐标）**：用于跨屏鼠标轨迹计算、跨屏框选矩形、贴图在桌面上的物理位置定位。
- **`PhysicalPixel` / `PhysicalRect`（单屏物理显存像素坐标）**：绑定特定 `DisplayId` 与其精确 `scale_factor`，用于 GPU 纹理采样、放大镜像素取色与 1:1 高清导出。
- 每次跨屏移动或拖拽贴图跨越显示器边界时，核心层通过每个 `MonitorTopology` 的仿射矩阵将逻辑坐标重新投影到目标显示器的物理缩放倍率，确保贴图在任何屏幕上均以点对点物理分辨率锐利渲染。

---

### 4.2 非破坏性文档模型（`SchimDocument`）—— 截图二次编辑 & 贴图二次编辑

传统截图软件在点击“贴图”时会直接将图层栅格化为死图，导致无法二次修改。Schim 规定：**截屏编辑态与贴图窗口共享完全一致的非破坏性内存文档模型 `SchimDocument`**。

#### 核心 Rust 数据结构草案

```rust
use std::sync::Arc;

pub type DocId = u64;
pub type NodeId = u64;

/// 桌面截图/贴图统一非破坏性文档
pub struct SchimDocument {
    pub id: DocId,
    /// 原始底图存储（支持 GPU 纹理态与内存压缩休眠态无损切换）
    pub base_frame: BaseFrameStore,
    /// 当前裁剪框（相对于原始底图物理像素坐标；贴图再编辑时仍可微调扩边）
    pub crop_rect: PhysicalRect,
    /// 矢量标注与滤镜节点树（按渲染 Z 序排列）
    pub annotations: Vec<AnnotationNode>,
    /// 增量命令式 Undo/Redo 历史栈
    pub history: HistoryStack,
    /// 关联的 OCR 识别结果缓存（可选，随底图持久化）
    pub ocr_cache: Option<Arc<OcrDocument>>,
}

/// 底图内存与显存双态存储
pub enum BaseFrameStore {
    /// 活跃编辑态：直接持有 GPU 零拷贝只读纹理，120Hz 实时滤镜与重绘
    ActiveGpu {
        texture: Arc<wgpu::Texture>,
        width: u32,
        height: u32,
        scale_factor: f32,
    },
    /// 贴图静置省内存态：释放大图 GPU 显存，原图按 QOI+LZ4 无损压缩（节省 ~70% 内存）
    /// 二次编辑时 < 2ms 解压并重新上传为 GPU 纹理
    CompressedCpu {
        qoi_lz4_bytes: Vec<u8>,
        width: u32,
        height: u32,
        scale_factor: f32,
    },
}

/// 矢量标注图元（所有图元均保留控制点与属性，支持任意二次编辑）
pub enum AnnotationNode {
    Rect { id: NodeId, bounds: RectF, style: StrokeFillStyle, radius: f32 },
    Ellipse { id: NodeId, bounds: RectF, style: StrokeFillStyle },
    Arrow { id: NodeId, start: PointF, end: PointF, ctrl: Option<PointF>, style: ArrowStyle },
    Pen { id: NodeId, points: Vec<StrokePoint>, width: f32, color: ColorRgba },
    Highlighter { id: NodeId, points: Vec<PointF>, width: f32, color: ColorRgba },
    StepCounter { id: NodeId, center: PointF, index: u32, radius: f32, color: ColorRgba },
    Mosaic { id: NodeId, region: FilterRegion, block_size: u32 },
    Blur { id: NodeId, region: FilterRegion, sigma: f32 },
    Text { id: NodeId, origin: PointF, content: String, font: TextStyle, box_width: Option<f32> },
}
```

#### 贴图生命周期与原地二次编辑状态机

```mermaid
stateDiagram-v2
    [*] --> Capturing: "按下截图热键 (<12ms 冻结)"
    Capturing --> CaptureEditing: "确认选区 / 自动吸附窗口"
    CaptureEditing --> [*]: "快速复制或保存后关闭"
    CaptureEditing --> PinViewing: "点击贴图 (SchimDocument 移交无边框窗)"

    state PinViewing {
        [*] --> ActivePreview: "显示最新合成画面"
        ActivePreview --> IdleSleep: "无交互 >3s (释放冗余显存, QOI 压缩原图)"
        IdleSleep --> ActivePreview: "鼠标滚轮无损缩放 / 调透明度 / 鼠标穿透开关"
    }

    PinViewing --> PinEditing: "按下 E / Space / 双击编辑钮 (<2ms 解压底图)"
    PinEditing --> PinViewing: "ESC / 完成编辑 (重新挂载矢量控制柄写回)"
    PinViewing --> [*]: "ESC / 中键关闭贴图"
```

- **矢量级无损滚轮缩放**：在 `PinViewing` 下滚轮放大贴图至 `200%` 或 `400%` 时，底层**并非简单拉伸一张旧位图**，而是将底图纹理配合所有 `AnnotationNode` 通过 `vello` 在新窗口尺寸下实时重绘——**放大后之前写的文字、画的箭头边缘依然保持绝对矢量锐利**。
- **零功耗休眠**：贴图静止展示后不触发任何渲染循环，仅在缩放、重进编辑或窗口遮挡恢复时按需刷新，保证 20 张贴图待机 `0% CPU / 0% GPU`。

---

### 4.3 快速复制与离屏高清合成导出

1. **离屏高清合成管线（Offscreen Export Compositor）**：
   - 无论贴图当前被用户滚轮缩放到了 `50%` 还是 `200%`，当触发复制（`Cmd/Ctrl+C`、`Enter`、双击选区）或保存文件时，`schim-render` 会创建与 `crop_rect` 原始物理分辨率完全一致的离屏渲染目标（`wgpu::Texture`）：
     1. 采样原始底图；
     2. 在指定 `Mosaic` / `Blur` 区域执行 WGSL 滤镜 Pass；
     3. 由 `vello` 按 1:1 物理坐标系叠加所有矢量标注节点；
     4. 回读 RGBA 像素或编码为 PNG，直接写入系统剪贴板（保留 Alpha 透明通道与圆角/阴影可选项）。
2. **多模态快捷复制**：
   - **放大镜取色直出**：选区或移动鼠标时，实时显示 `11x11` 像素放大镜；按 `C` 直接复制当前像素色值并退出，按 `Shift` 在 `HEX / RGB / HSL / OKLCH` 格式间循环切换。
   - **贴图原生文件拖拽（Native File Drag-out）**：在贴图上按住特定修饰键拖拽，自动在临时目录异步导出高清 PNG 并触发系统原生文件拖放会话，可直接拖入微信、飞书、Slack、IDE 或网页上传框。

---

### 4.4 零体积膨胀 OCR 与“贴图实况选词”方案

为了不引入几十 MB 的推理框架与模型，Schim 默认调用操作系统内置的离线神经网络 OCR 能力：

- **主力原生引擎（0 MB 额外体积）**：
  - **macOS**：调用 `Vision.framework` 的 `VNRecognizeTextRequest`（启用 `RequestRevision3` + `.accurate` + 自动语种检测），原生支持中/英/日/韩混排与竖排文字，返回每个文本行和单词的精确归一化旋转包围盒（Normalized Bounding Quad）。
  - **Windows**：调用 `Windows.Media.Ocr.OcrEngine`（依据用户系统语言包自动加载，支持本地全离线极速识别）。
- **兜底与 Tier 2 插件（按需下载）**：
  - 预留 `RapidOCR (PP-OCRv4 ONNX)` 动态插件接口（约 12 MB），供精简版 Windows（精简掉内置 OCR 语言包）或 Linux 平台在设置中按需下载启用。
- **两种交互形态**：
  1. **一键静默提取**：点击工具栏 `OCR` 按钮或使用专用快捷键框选区域，后台线程池识别后自动依据行高与横纵间距智能重排段落、去除多余折行，直接写入剪贴板并弹出轻提示。
  2. **仿 Live Text“贴图实况选词”**：在截屏编辑态或任意贴图上开启 `T`（文字识别层），根据 `OcrDocument` 返回的 `Quad` 坐标在画面上叠加不可见的文本命中热区。光标移入文字区域自动变为 `I-Beam`，支持**拖拽划选贴图中的任意几个词、单行或多行文本，并实时高亮半透明选区底色，按 `Cmd/Ctrl+C` 局部复制**。

---

### 4.5 零 FFmpeg 捆绑的原生硬件录屏方案

放弃捆绑 `60~90 MB` 的静态 `ffmpeg`，全程利用操作系统原生音视频采集与显卡硬件编码管线（预期录屏 CPU 占用 `< 5%`）：

1. **自身辅助 UI 隐身机制**：
   - 录屏过程中，Schim 的虚线选区边框、时间悬浮控制条（Rec HUD）、甚至屏幕演示标注工具栏需要**对用户可见，但不能出现在录制的视频画面里**：
   - **macOS**：通过 `SCContentFilter(excludingWindows: ...)` 将 Schim 自身的所有辅助窗口直接从 `ScreenCaptureKit` 采集流中排除。
   - **Windows**：对录屏选区框与控制条窗口调用 `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`，由 DWM 合成器在采集阶段自动剔除。
2. **音视频采集与硬编管线**：
   - **macOS**：`SCStream` 同时输出视频帧（`CMSampleBuffer`）与系统内录音频（macOS 13+ 免虚拟声卡）+ `AVAudioEngine` 麦克风混流 -> 直通 `AVAssetWriter`（底层调用 `VideoToolbox` 进行 H.264 / HEVC 硬件编码输出 `.mp4` / `.mov`）。
   - **Windows**：`Windows.Graphics.Capture` 采集视频帧 + `WASAPI Loopback` 采集系统内录与麦克风混音 -> 送入 `Media Foundation SinkWriter` 调用 NVENC / Intel QSV / AMD AMF 硬件编码输出 `.mp4`。
3. **轻量 GIF 动图导出（`schim-gif`）**：
   - 针对 UI 演示、Bug 复现等小区域短录屏，支持帧率抽帧（如 10/15/24 fps）、脏矩形差分裁剪与全局/局部调色板量化编码导出高压缩比 GIF。

---

### 4.6 核心 PAL Trait 接口定义草案

以下 Trait 定义置于 `crates/schim-pal/src/lib.rs`，是确保 macOS / Windows 能力对齐与 Linux 后续平滑接入的核心契约：

```rust
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// 1. 屏幕捕获与窗口树识别接口
pub trait ScreenCapturer: Send + Sync {
    /// 获取当前所有显示器拓扑信息（逻辑坐标、物理尺寸、DPI 缩放比）
    fn displays(&self) -> Result<Vec<DisplayInfo>, PalError>;

    /// 瞬时捕获所有显示器的当前屏幕帧（优先返回 GPU 共享纹理句柄）
    fn capture_all_displays(&self) -> Result<Vec<CapturedFrame>, PalError>;

    /// 获取桌面可见窗口 Z-Order 边界列表，用于鼠标悬停自动吸附
    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError>;
}

/// 2. 原生窗口与输入法透明挂件宿主接口
pub trait PlatformWindowHost {
    type Window: HasWindowHandle + HasDisplayHandle;

    /// 创建截屏全屏遮罩面板或无边框贴图窗口
    fn create_panel(&self, desc: PanelDescriptor) -> Result<Self::Window, PalError>;

    /// 在指定窗口的逻辑区域临时挂载/移除系统原生透明文本输入框（解决 CJK IME）
    fn attach_ime_input(
        &self,
        window: &Self::Window,
        rect: LogicalRect,
        initial_text: &str,
        style: &TextStyle,
    ) -> Result<ImeSessionId, PalError>;

    fn detach_ime_input(&self, session: ImeSessionId) -> Result<String, PalError>;
}

/// 3. 跨平台 OCR 引擎契约
pub trait OcrProvider: Send + Sync {
    /// 对指定 RGBA 位图区域执行异步离线识别，返回带旋转包围盒的结构化文本
    fn recognize(
        &self,
        image: ImageSlice<'_>,
        hints: OcrHints,
    ) -> Result<OcrDocument, PalError>;
}

/// 4. 原生硬件录屏契约
pub trait MediaRecorder: Send {
    /// 启动选区/窗口/全屏录屏，自动排除 Schim 自身悬浮控制窗口
    fn start(&mut self, config: RecordingConfig) -> Result<(), PalError>;
    fn pause(&mut self) -> Result<(), PalError>;
    fn resume(&mut self) -> Result<(), PalError>;
    /// 停止录制并完成容器封装写入目标路径
    fn stop(self: Box<Self>) -> Result<RecordingSummary, PalError>;
}
```

---

## 5. 关键技术风险与应对矩阵（Risk & Mitigation）

| 风险点 | 具体表现与成因 | 工程应对策略 |
| :--- | :--- | :--- |
| **全屏遮罩层级与 IME 焦点冲突** | macOS 上若要覆盖全屏 App（Spaces），窗口需设 `NonActivatingPanel`，但非激活窗口默认无法接收键盘与中文输入法输入 | 平时保持 `NonActivatingPanel` 以免打断底层 App 状态；仅当用户激活文字工具并调用 `attach_ime_input` 时，瞬间通过原生 API 使其成为 `Key Window` 并聚焦 `NSTextView`，输入完成立即恢复 |
| **多 4K/5K 显示器瞬时显存峰值** | 同时接 3 台 4K/5K 屏时，全屏快照会占用较高显存；多个贴图长期开启也会积累显存 | 截屏会话结束或退回后台后**立即销毁未选中的整屏快照纹理**；贴图闲置 `> 3s` 自动触发 `BaseFrameStore::ActiveGpu -> CompressedCpu` 释放原图显存 |
| **系统权限授权引导** | macOS 严格管控屏幕录制（Screen Recording）、辅助功能（全局热键/窗口识别）、麦克风权限；缺失权限时静默失败 | 启动及首次触发时通过系统 API 预检权限状态，缺失时弹出友好引导卡片并支持一键直达系统设置对应子面板 |
| **Windows 跨屏异构 DPI 模糊** | 窗口拖过 200% 与 100% 屏幕交界时系统自动拉伸导致模糊或坐标跳变 | 强制声明 `PerMonitorV2` DPI Awareness，拦截 `WM_DPICHANGED`，使用系统建议矩形重设 `HWND` 尺寸并重建对应逻辑大小的 `wgpu::Surface` |

---

## 6. 分阶段里程碑路线图（Phase 0 ~ Phase 5）

1. **Phase 0：高风险原型验证（Technical Spike）**
   - 搭建 Cargo Workspace 骨架。
   - 在 macOS 与 Windows 上分别跑通：**薄封装原生无边框透明窗 + 全局单例 `wgpu` & `vello` 绘制 + 原生透明输入框挂件输入中文拼音**。确认零闪烁与输入法候选框位置精准无误。
2. **Phase 1：MVP 截屏与矢量二次编辑、快速复制**
   - 实现双端瞬时零拷贝截屏与窗口自动识别吸附。
   - 实现核心矢量画布（矩形、椭圆、箭头、画笔、荧光笔、序号球、文字）+ WGSL 局部马赛克/高斯模糊 + Undo/Redo。
   - 实现放大镜取色复制与 1:1 离屏高清合成剪贴板写入。
3. **Phase 2：无损贴图与贴图原地二次编辑**
   - 实现多贴图窗口管理（滚轮矢量无损缩放、透明度调节、鼠标穿透锁定、阴影切换、原生文件拖拽）。
   - 打通 `SchimDocument` 跨窗口移交、`QOI+LZ4` 静置压缩与贴图原地重入编辑态。
4. **Phase 3：原生 OCR 与贴图实况选词**
   - 接入 macOS `Vision` 与 Windows `Windows.Media.Ocr`。
   - 实现一键提取复制与基于 `Quad` 热区的贴图悬浮划词复制。
5. **Phase 4：原生硬件加速录屏与 GIF 导出**
   - 接入 `ScreenCaptureKit` + `VideoToolbox`（macOS）与 `WGC` + `WASAPI` + `Media Foundation`（Windows），实现自身控制条隐身录屏与系统内录。
   - 接入 `schim-gif` 调色板量化导出。
6. **Phase 5：Linux 平台适配与插件化增强**
   - 实现 `crates/schim-pal/src/linux`（`XDG Desktop Portal` + `PipeWire` + Wayland/X11）。
   - 提供按需下载的 `RapidOCR` 离线插件，补齐 Linux 与精简版 Windows 的 OCR 能力。

---

## 7. 跨平台代码抽取边界与多分支管理规范

### 7.1 共享核心 vs 平台层边界

| Crate / 模块 | 职责与平台无关性 | 允许依赖 OS 原生 API？ |
| :--- | :--- | :--- |
| `crates/schim-core` | 几何坐标系、非破坏性矢量文档 `SchimDocument`、交互图元构造/拖拽、`QOI+LZ4` 帧压缩、`OcrDocument`、快捷键模型 | ❌ 100% 纯 Rust 无 OS 依赖 |
| `crates/schim-render` | 单例 `wgpu` + `vello` + `parley` + WGSL 滤镜管线、设置面板与离屏 1:1 导出 | ❌ 通过 `raw-window-handle` 渲染 |
| `crates/schim-gif` | 流式调色板量化 GIF 编码器 | ❌ 100% 纯 Rust |
| `crates/schim-app` | 应用状态机、捕获/贴图/录屏/快捷键设置交互控制器 | ⚠️ 仅通过 `schim_pal::platform` 与 `schim_pal::paths` 调用系统能力，禁止直接引入 `schim_pal::macos` / `windows` |
| `crates/schim-pal` | 统一 Trait + `platform` 门面 + `paths` 标准路径，按 `#[cfg(target_os)]` 分发至 `macos/`、`windows/`、`stubs.rs` | ✅ **唯一允许调用 OS 原生 API 的位置** |

### 7.2 多系统 Git 分支流转规范

- **`main`（公共基线干线）**：托管跨平台公共核心（`schim-core`、`schim-render`、`schim-gif`、`schim-app`、`schim-pal` 公共 Trait/Facade）及已验收合入的稳定平台实现。
- **`feat/macOS`（macOS 专项开发线）**：负责 `crates/schim-pal/src/macos/*` 及 macOS 打包/上架能力（详见 `docs/MACOS_ROADMAP.md`）。
- **`feat/Windows`（Windows 专项开发线）**：负责 `crates/schim-pal/src/windows/*`（`WGC` / `DXGI` / `Windows.Media.Ocr` / `Media Foundation` / `WASAPI` / `RegisterHotKey` / `Shell_NotifyIconW` / `ImmSetCompositionWindow` 等，详见 `docs/WINDOWS_ROADMAP.md`）。
- **日常同步规则**：公用逻辑优先合入 `main`；各平台分支通过 `git rebase main` 或 `git merge main` 获取最新核心能力，再通过 PR 合回 `main`。
